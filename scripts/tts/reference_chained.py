# SPDX-License-Identifier: MIT
# SPDX-FileCopyrightText: 2026 Elwynn18 and ChatonLM contributors
#
# Follows pocket-tts 4.0.2 (https://github.com/kyutai-labs/pocket-tts, MIT,
# Copyright (c) Kyutai): TTSModel.generate_audio_stream, _generate,
# _autoregressive_generation and _decode_audio_worker, replayed over our ONNX
# export; the package itself is the reference the loop is compared to.
"""Boucle de référence de Pocket TTS 4.0.2 sur les graphes ONNX, avec ou sans
enchaînement des morceaux (`teacher_force_previous_chunk`).

Enchaînement, sans entrée ni sortie de plus dans les graphes :

- découpage à 25 jetons (50 sans enchaînement) ;
- morceau enchaîné (tout morceau après le premier, si le précédent a donné au
  moins une trame) : texte = « précédent + espace + courant », préparé de
  nouveau ; `frames_after_eos` vient du morceau courant seul ; le plafond de
  trames vient des jetons du texte double ;
- un seul appel de flow_lm_step fait le préremplissage et le premier pas :
  inputs_embeds = [text_embeds ; bos_embeds ; next_embeds gardés des n trames
  du morceau précédent], past_kv = voix. Le graphe ne rend que la dernière
  ligne : les sorties du préremplissage (EOS compris) n'existent pas ;
- puis un pas par trame comme d'habitude (fin ignorée avant le 6e pas nouveau) ;
- Mimi repart de zéro ; morceau enchaîné : il décode d'abord les 12 dernières
  trames forcées (son jeté, `offset` avancé), sans fondu ; morceau non
  enchaîné : fondu d'entrée linéaire de 120 échantillons (5 ms).

reference <voix> <sortie> [<export>] : fichiers de référence à bruit imposé
    pour le portage Rust (chained-<langue>.json, unchained-<langue>.json,
    unchained50-<langue>.json ; graphes livrés, FlowLM int8, 1 fil). Avec
    <export> (dossier des exports, un sous-dossier par langue) : FlowLM fp32
    (<export>/<langue>/flow_lm_step.onnx). Les nombres du graphe int8
    dépendent du processeur (produit u8 x s8 exact avec VNNI, saturé sans) et
    de la version d'ONNX Runtime : une référence int8 ne vaut que pour la
    machine et la version qui l'ont produite (champs `onnxruntime` et
    `int8_kernel` du fichier) ; la référence fp32 est portable.
parity <voix> <export> <langue> [texte...] : compare la boucle (FlowLM fp32 de
    <export>/flow_lm_step.onnx) au paquet Python 4.0.2, même bruit, avec et
    sans enchaînement : trames par morceau, écart des latents et du son.

<voix> : dossier des voix assemblées (assemble.py).
"""

import json
import math
import sys
from pathlib import Path

import numpy as np

from fixtures import compact, int8_kernel

LANGS = {"fr": ("french", "estelle"), "en": ("english", "alba"), "es": ("spanish", "lola")}

TEMPERATURE = 0.3
EOS_THRESHOLD = -4.0
MIN_FRAMES_BEFORE_EOS = 6  # TTSModel._MIN_FRAMES_BEFORE_EOS
MAX_TOKENS = 50  # MAX_TOKEN_PER_CHUNK
MAX_TOKENS_CHAINED = 25  # MAX_TOKEN_PER_CHUNK_TEACHER_FORCED
WARMUP_FRAMES = 12  # TTSModel._DECODER_WARMUP_FRAMES
FADE_SAMPLES = 24000 // 200  # fondu d'entrée de 5 ms
SAMPLES_PER_FRAME = 1920
MIMI_STEPS_PER_FRAME = 16

# Textes des références (deux à trois morceaux à 25 jetons).
REFERENCE_TEXT = {
    "fr": "Bonjour, je lis ce texte pour vérifier le moteur. La deuxième phrase doit suivre "
    "la première sans coupure. Enfin, la troisième termine la lecture.",
    "en": "Hello, I am reading this text to check the engine. The second sentence must follow "
    "the first one without a break. Finally, the third one ends the reading.",
    "es": "Hola, leo este texto para comprobar el motor. La segunda frase debe seguir a la "
    "primera sin corte. Por último, la tercera termina la lectura.",
}
REFERENCE_STEPS = 10
REFERENCE_BLOCKS = 4
NOISE_SEED = 1234


class Tok:
    """Tokenizer du dossier de la voix, avec l'interface attendue par pocket_tts."""

    def __init__(self, path):
        import tokenizers

        tok = tokenizers.Tokenizer.from_file(str(path))
        # tokenizers >= 1.0 : encode et decode sont sur le tokenizer compilé.
        compile_ = getattr(tok, "compile", None)
        self.tok = compile_() if compile_ is not None else tok

    def encode(self, text):
        return self.tok.encode(text).ids

    def decode(self, ids):
        return self.tok.decode(ids)

    def __call__(self, text):
        import torch

        return torch.tensor(self.encode(text))[None, :]


def options(lang):
    """Options de préparation du texte de la langue (config/<langue>.yaml du paquet)."""
    from pocket_tts.utils.config import CONFIGS_DIR, load_config

    cfg = load_config(CONFIGS_DIR / f"{LANGS[lang][0]}.yaml")
    return (
        cfg.pad_with_spaces_for_short_inputs,
        cfg.remove_semicolons,
        cfg.append_terminal_punctuation,
        cfg.capitalize_first_letter,
        cfg.replace_characters,
    )


def max_gen_len(tokens: int) -> int:
    return math.ceil((tokens / 3.0 + 2.0) * 12.5)


def plan(tok, text, opts, chained: bool, max_tokens: int | None = None):
    """Morceaux à générer, comme `generate_audio_stream` : tout se déduit du texte.

    `chained` d'un morceau : il sera enchaîné si le précédent donne au moins une trame.
    """
    from pocket_tts.models.text_chunking import prepare_text_prompt, split_into_best_sentences

    if max_tokens is None:
        max_tokens = MAX_TOKENS_CHAINED if chained else MAX_TOKENS
    items = []
    previous = None
    for chunk in split_into_best_sentences(tok, text, max_tokens, *opts):
        fed = f"{previous} {chunk}" if chained and previous is not None else chunk
        prepared, _ = prepare_text_prompt(fed, *opts)
        _, guess = prepare_text_prompt(chunk, *opts)
        tokens = tok.encode(prepared)
        items.append(
            {
                "chunk": chunk,
                "text": prepared,
                "tokens": tokens,
                "frames_after_eos": guess + 2,
                "max_gen_len": max_gen_len(len(tokens)),
                "chained": chained and previous is not None,
            }
        )
        previous = chunk
    return items


def chunk_noise(seed: int, index: int, steps: int):
    """Bruit imposé du morceau `index` : une ligne par pas, écart-type √température."""
    rng = np.random.default_rng(seed + index)
    return (rng.standard_normal((steps, 32)) * math.sqrt(TEMPERATURE)).astype(np.float32)


class Graphs:
    """Sessions ONNX Runtime d'une voix assemblée (`flow` : autre FlowLM, ex. fp32)."""

    def __init__(self, directory: Path, voice: str, flow: Path | None = None, threads: int = 1):
        import onnxruntime as ort
        from safetensors.numpy import load_file

        so = ort.SessionOptions()
        so.intra_op_num_threads = threads
        so.inter_op_num_threads = 1
        so.execution_mode = ort.ExecutionMode.ORT_SEQUENTIAL
        so.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL
        one = ort.SessionOptions()
        one.intra_op_num_threads = 1
        one.inter_op_num_threads = 1
        one.execution_mode = ort.ExecutionMode.ORT_SEQUENTIAL
        one.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL
        providers = ["CPUExecutionProvider"]
        self.tc = ort.InferenceSession(str(directory / "text_conditioner.onnx"), one, providers=providers)
        self.fl = ort.InferenceSession(
            str(flow or directory / "flow_lm_step.int8.onnx"), so, providers=providers
        )
        self.mi = ort.InferenceSession(str(directory / "mimi_decoder.onnx"), one, providers=providers)
        st = load_file(str(directory / f"{voice}.safetensors"))
        caches = [st[f"transformer.layers.{i}.self_attn/cache"][:, 0] for i in range(6)]
        self.p0 = int(st["transformer.layers.0.self_attn/offset"][0])
        # [P, couche, k/v, tête, dim]
        self.voice_kv = np.ascontiguousarray(
            np.stack(caches, 0)[:, :, : self.p0].transpose(2, 0, 1, 3, 4)
        )


def run_chunk(g: Graphs, item, noise, previous=None, on_latent=None, should_stop=None, imposed=None):
    """FlowLM d'un morceau. `previous` : résultat du morceau précédent (enchaînement).
    `imposed` (mesure de parité) : entrées des pas suivants imposées, [pas, 1024], à la place
    des `next_embeds` du graphe.

    Rend latents (normalisés), mimi_latents, next_embeds (un par trame gardée), eos_logits
    (un par appel, pas d'arrêt compris), eos_step, frames, prefill_rows, détail des premiers pas.
    """
    te, bos = g.tc.run(None, {"token_ids": np.asarray(item["tokens"], np.int64)[None]})
    rows = [te, bos]
    forced = 0
    if previous is not None and previous["frames"] > 0:
        # Préremplissage : les trames du morceau précédent, déjà plongées (next_embeds).
        rows.append(previous["next_embeds"][None])
        forced = previous["frames"]
    x = np.concatenate(rows, axis=1)
    limit = item["max_gen_len"]
    buf = np.empty((g.p0 + x.shape[1] + limit + 1,) + g.voice_kv.shape[1:], np.float32)
    buf[: g.p0] = g.voice_kv
    positions = g.p0
    out = {
        "forced": forced,
        "prefill_rows": int(x.shape[1]),
        "latents": [],
        "mimi_latents": [],
        "next_embeds": [],
        "eos_logits": [],
        "eos_step": None,
        "steps": [],
        "conditioner": (te, bos),
    }
    for step in range(limit):
        if should_stop is not None and should_stop():
            break
        latent, ml, el, nx, nk = g.fl.run(
            None, {"inputs_embeds": x, "past_kv": buf[:positions], "noise": noise[step][None]}
        )
        buf[positions : positions + nk.shape[0]] = nk
        positions += nk.shape[0]
        out["eos_logits"].append(float(el[0, 0]))
        if step < REFERENCE_STEPS:
            out["steps"].append(
                {
                    "latent": latent[0].tolist(),
                    "mimi_latent": ml[0].tolist(),
                    "eos_logit": float(el[0, 0]),
                    "new_kv_rows": int(nk.shape[0]),
                    "new_kv_head": nk[-1].reshape(-1)[:16].tolist(),
                    "next_embeds_head": nx.reshape(-1)[:16].tolist(),
                }
            )
        if el[0, 0] > EOS_THRESHOLD and out["eos_step"] is None and step >= MIN_FRAMES_BEFORE_EOS:
            out["eos_step"] = step
        if out["eos_step"] is not None and step >= out["eos_step"] + item["frames_after_eos"]:
            break
        x = nx if imposed is None or step >= len(imposed) else imposed[step][None, None]
        out["latents"].append(latent[0])
        out["mimi_latents"].append(ml[0])
        out["next_embeds"].append(nx[0, 0])
        if on_latent is not None:
            on_latent(ml[0])
    out["frames"] = len(out["latents"])
    for key, width in (("latents", 32), ("mimi_latents", 32), ("next_embeds", 1024)):
        out[key] = np.asarray(out[key], np.float32).reshape(-1, width)
    return out


class Mimi:
    """Décodeur Mimi en flux d'un morceau (état à zéro, réchauffement, fondu)."""

    def __init__(self, g: Graphs, warmup=None):
        self.g = g
        self.past = np.zeros((250, 2, 2, 8, 64), np.float32)
        self.conv = np.zeros(14720, np.float32)
        self.offset = 0
        self.fade = True
        self.warmup_audio = None
        if warmup is not None and len(warmup):
            # Suite du morceau précédent : ses dernières trames, son jeté, pas de fondu.
            self.warmup_audio = self.raw(warmup)
            self.fade = False

    def raw(self, latents):
        audio, self.past, self.conv = self.g.mi.run(
            None,
            {
                "latent": np.asarray(latents, np.float32)[None],
                "offset": np.array(self.offset, np.int64),
                "past_kv": self.past,
                "conv_state": self.conv,
            },
        )
        self.offset += MIMI_STEPS_PER_FRAME * len(latents)
        return audio[0, 0]

    def decode(self, latents):
        audio = self.raw(latents).copy()
        if self.fade:
            n = min(FADE_SAMPLES, audio.shape[0])
            audio[:n] *= np.linspace(0.0, 1.0, FADE_SAMPLES, dtype=np.float32)[:n]
            self.fade = False
        return audio


def warmup_of(previous):
    """Trames de réchauffement de Mimi tirées du morceau précédent (au plus 12)."""
    if previous is None or previous["frames"] == 0:
        return None
    return previous["mimi_latents"][-WARMUP_FRAMES:]


def synthesize(g: Graphs, items, seed=NOISE_SEED, blocks=0):
    """Tous les morceaux ; `blocks` premières trames décodées une à une, le reste d'un coup."""
    results = []
    previous = None
    for index, item in enumerate(items):
        noise = chunk_noise(seed, index, item["max_gen_len"])
        result = run_chunk(g, item, noise, previous if item["chained"] else None)
        result["noise"] = noise
        mimi = Mimi(g, warmup_of(previous) if item["chained"] else None)
        result["warmup_audio"] = mimi.warmup_audio
        result["faded"] = mimi.fade
        audio = []
        frames = result["frames"]
        head = min(blocks, frames)
        for i in range(head):
            audio.append(mimi.decode(result["mimi_latents"][i : i + 1]))
        result["blocks"] = list(audio)
        if frames > head:
            audio.append(mimi.decode(result["mimi_latents"][head:]))
        result["audio"] = np.concatenate(audio) if audio else np.zeros(0, np.float32)
        results.append(result)
        previous = result
    return results


def rms(x):
    return float(np.sqrt((np.asarray(x, np.float64) ** 2).mean())) if len(x) else 0.0


def reference(voices: Path, out: Path, export: Path | None = None):
    """Fichiers de référence : mêmes champs par morceau que `fixtures.py reference`."""
    import onnxruntime

    out.mkdir(parents=True, exist_ok=True)
    for lang, (_, voice) in LANGS.items():
        d = voices / f"pocket-tts-{lang}"
        tok = Tok(d / "tokenizer.json")
        opts = options(lang)
        g = Graphs(d, voice, flow=export / lang / "flow_lm_step.onnx" if export else None)
        variants = (
            ("chained", True, MAX_TOKENS_CHAINED),
            ("unchained", False, MAX_TOKENS_CHAINED),
            ("unchained50", False, MAX_TOKENS),
        )
        for name, chained, max_tokens in variants:
            items = plan(tok, REFERENCE_TEXT[lang], opts, chained, max_tokens)
            results = synthesize(g, items, blocks=REFERENCE_BLOCKS)
            chunks = []
            for item, r in zip(items, results):
                te, bos = r["conditioner"]
                frames = r["frames"]
                chunks.append(
                    {
                        "chunk": item["chunk"],
                        "text": item["text"],
                        "tokens": item["tokens"],
                        "frames_after_eos": item["frames_after_eos"],
                        "max_gen_len": item["max_gen_len"],
                        "chained": item["chained"],
                        # Trames du morceau précédent passées au préremplissage, et lignes
                        # du premier appel (jetons + BOS + trames forcées).
                        "forced_frames": r["forced"],
                        "prefill_rows": r["prefill_rows"],
                        "noise": r["noise"][
                            : max(frames + item["frames_after_eos"] + 1, REFERENCE_STEPS)
                        ].tolist(),
                        "conditioner": {
                            "text_head": te[0, :, :8].tolist(),
                            "text_sums": te[0].sum(axis=1).tolist(),
                            "bos_head": bos.reshape(-1)[:32].tolist(),
                            "bos_sum": float(bos.sum()),
                        },
                        "steps": r["steps"],
                        "eos_step": r["eos_step"],
                        "frames": frames,
                        # Tous les pas (celui de l'arrêt compris) et toutes les trames gardées.
                        "eos_logits": r["eos_logits"],
                        "mimi_latents": r["mimi_latents"].tolist(),
                        "next_embeds_sums": r["next_embeds"].sum(axis=1).tolist(),
                        # Mimi : réchauffement (son jeté), puis les premières trames une à une.
                        "warmup_frames": 0 if r["warmup_audio"] is None else len(r["warmup_audio"]) // SAMPLES_PER_FRAME,
                        "warmup_audio_rms": None if r["warmup_audio"] is None else rms(r["warmup_audio"]),
                        "warmup_audio_tail": None if r["warmup_audio"] is None else r["warmup_audio"][-32:].tolist(),
                        "fade_in": bool(r["faded"]),
                        # Blocs tels qu'ils partent à la lecture (fondu appliqué au premier
                        # d'un morceau non enchaîné : `head` commence alors par 0).
                        "mimi_blocks": [
                            {"head": a[:32].tolist(), "at_120": a[120:152].tolist(), "rms": rms(a), "sum": float(a.sum())}
                            for a in r["blocks"]
                        ],
                        "audio_samples": int(r["audio"].shape[0]),
                        "audio_rms": rms(r["audio"]),
                    }
                )
            audio = np.concatenate([r["audio"] for r in results])
            fixture = {
                "language": lang,
                "voice": voice,
                "flow": "fp32" if export else "int8",
                "onnxruntime": onnxruntime.__version__,
                "int8_kernel": int8_kernel(),
                "input": REFERENCE_TEXT[lang],
                "teacher_force_previous_chunk": chained,
                "max_tokens": max_tokens,
                "voice_positions": g.p0,
                "noise_seed": NOISE_SEED,
                "warmup_frames_max": WARMUP_FRAMES,
                "fade_samples": FADE_SAMPLES,
                "chunks": chunks,
                "audio_samples": int(audio.shape[0]),
                "audio_rms": rms(audio),
            }
            target = out / f"{name}-{lang}.json"
            target.write_text(json.dumps(compact(fixture), ensure_ascii=False, separators=(",", ":")))
            print(
                target,
                target.stat().st_size,
                "bytes; frames",
                [c["frames"] for c in chunks],
                "eos",
                [c["eos_step"] for c in chunks],
                "tokens",
                [len(c["tokens"]) for c in chunks],
            )


def package_run(model, state, text, chained: bool, seed=NOISE_SEED, max_tokens=None):
    """Le paquet Python, bruit imposé : par morceau, latents gardés, logits EOS, son."""
    import torch

    record = []
    current = {}
    original_normal = torch.nn.init.normal_
    original_generate = model._generate
    original_short = model._generate_audio_stream_short_text

    def normal_(tensor, mean=0.0, std=1.0):
        # Un tirage par appel de FlowLM : le premier d'un morceau est le préremplissage
        # (sortie jetée par le paquet), puis un par pas.
        step = current["draws"]
        current["draws"] += 1
        if step == 0:
            return tensor.zero_()
        with torch.no_grad():
            tensor.copy_(torch.from_numpy(current["noise"][step - 1]).view_as(tensor))
        return tensor

    def generate(**kwargs):
        if kwargs.get("latents_out") is None:
            kwargs["latents_out"] = []
        current.clear()
        current.update(
            draws=0,
            noise=chunk_noise(seed, len(record), kwargs["max_gen_len"]),
            latents=kwargs["latents_out"],
            logits=[],
            max_gen_len=kwargs["max_gen_len"],
            frames_after_eos=kwargs["frames_after_eos"],
            tokens=kwargs["prepared"][0].tolist(),
            forced=0 if kwargs.get("forced_latents") is None else kwargs["forced_latents"].shape[1],
        )
        return original_generate(**kwargs)

    def short(**kwargs):
        parts = []
        for part in original_short(**kwargs):
            parts.append(part.numpy().copy())
            yield part
        entry = dict(current)
        entry["text"] = kwargs["text_to_generate"]
        entry["audio"] = np.concatenate(parts) if parts else np.zeros(0, np.float32)
        entry["latents"] = (
            torch.cat(entry["latents"], dim=1)[0].numpy().copy()
            if entry["latents"]
            else np.zeros((0, 32), np.float32)
        )
        record.append(entry)

    hook = model.flow_lm.out_eos.register_forward_hook(
        lambda _m, _i, output: current["logits"].append(float(output.reshape(-1)[0]))
    )
    torch.nn.init.normal_ = normal_
    model._generate = generate
    model._generate_audio_stream_short_text = short
    try:
        for _ in model.generate_audio_stream(
            state, text, max_tokens=max_tokens, teacher_force_previous_chunk=chained
        ):
            pass
    finally:
        torch.nn.init.normal_ = original_normal
        model._generate = original_generate
        model._generate_audio_stream_short_text = original_short
        hook.remove()
    return record


def parity(voices: Path, export: Path, lang: str, texts):
    """Boucle ONNX (FlowLM fp32) contre le paquet Python 4.0.2, même bruit."""
    from pocket_tts import TTSModel

    language, voice = LANGS[lang]
    d = voices / f"pocket-tts-{lang}"
    tok = Tok(d / "tokenizer.json")
    opts = options(lang)
    g = Graphs(d, voice, flow=export / "flow_lm_step.onnx")
    model = TTSModel.load_model(language=language)
    model.eval()
    state = model.get_state_for_audio_prompt(voice)
    worst = {"latent": 0.0, "audio": 0.0, "eos": 0.0}
    ok = True  # même découpage, mêmes trames à entrées imposées
    free_running_ok = True  # mêmes trames en roue libre
    for text in texts or [REFERENCE_TEXT[lang]]:
        for chained in (False, True):
            items = plan(tok, text, opts, chained)
            ours = synthesize(g, items)
            theirs = package_run(model, state, text, chained)
            line = {
                "lang": lang,
                "chained": chained,
                "chunks": len(items),
                "tokens": [len(i["tokens"]) for i in items],
                "frames_onnx": [r["frames"] for r in ours],
                "frames_package": [int(t["latents"].shape[0]) for t in theirs],
                "forced_onnx": [r["forced"] for r in ours],
                "forced_package": [t["forced"] for t in theirs],
            }
            same = (
                len(items) == len(theirs)
                and line["frames_onnx"] == line["frames_package"]
                and line["forced_onnx"] == line["forced_package"]
                and all(i["tokens"] == t["tokens"] for i, t in zip(items, theirs))
                and all(i["text"] == t["text"] for i, t in zip(items, theirs))
                and all(i["max_gen_len"] == t["max_gen_len"] for i, t in zip(items, theirs))
                and all(i["frames_after_eos"] == t["frames_after_eos"] for i, t in zip(items, theirs))
            )
            line["same_plan_and_frames"] = same
            free_running_ok &= same
            same_plan = len(items) == len(theirs) and all(
                i["tokens"] == t["tokens"] and i["text"] == t["text"] for i, t in zip(items, theirs)
            )
            ok &= same_plan
            if same:
                # Le premier logit du paquet est celui du préremplissage sans enchaînement
                # (texte seul, sortie jetée) ; avec, celui de la dernière ligne forcée.
                latent = [float(np.abs(r["latents"] - t["latents"]).max()) for r, t in zip(ours, theirs)]
                eos = [
                    float(np.abs(np.asarray(r["eos_logits"]) - np.asarray(t["logits"][1:])).max())
                    for r, t in zip(ours, theirs)
                ]
                audio = [float(np.abs(r["audio"] - t["audio"]).max()) for r, t in zip(ours, theirs)]
                line["latent_max_abs_diff"] = latent
                line["eos_logit_max_abs_diff"] = eos
                line["audio_max_abs_diff"] = audio
                line["audio_peak"] = [float(np.abs(t["audio"]).max()) for t in theirs]
                line["audio_rel_rms_error"] = [
                    rms(r["audio"] - t["audio"]) / max(rms(t["audio"]), 1e-9)
                    for r, t in zip(ours, theirs)
                ]
                line["latent_first_step_abs_diff"] = [
                    float(np.abs(r["latents"][0] - t["latents"][0]).max()) if r["frames"] else 0.0
                    for r, t in zip(ours, theirs)
                ]
                worst["latent"] = max(worst["latent"], *latent)
                worst["audio"] = max(worst["audio"], *audio)
                worst["eos"] = max(worst["eos"], *eos)
            else:
                # Trames différentes en roue libre : logits EOS des deux côtés, pour voir si
                # l'écart vient d'un franchissement du seuil à quelques millièmes près.
                line["eos_logits_onnx"] = [r["eos_logits"] for r in ours]
                line["eos_logits_package"] = [t["logits"][1:] for t in theirs]
            print(json.dumps(line, ensure_ascii=False), flush=True)
            if len(theirs) == len(items):
                # La génération est autorégressive et chaotique : un écart d'arrondi (1e-6 au
                # premier pas) grossit de pas en pas, puis de morceau en morceau. Mesure pas à
                # pas : chaque pas reçoit en entrée la trajectoire du PAQUET (ses latents,
                # plongés par son input_linear, les mêmes poids que `next_embeds`), pour le
                # préremplissage comme pour les pas ; seul reste l'écart propre à un appel.
                import torch

                std, mean = model.flow_lm.emb_std.numpy(), model.flow_lm.emb_mean.numpy()

                def embed(latents):
                    return model.flow_lm.input_linear(torch.from_numpy(latents)).detach().numpy()

                step_latent, step_eos, step_audio, step_frames = [], [], [], []
                for index, (item, t) in enumerate(zip(items, theirs)):
                    previous = None
                    if item["chained"]:
                        forced = theirs[index - 1]["latents"]
                        previous = {
                            "frames": int(forced.shape[0]),
                            "next_embeds": embed(forced),
                            "mimi_latents": forced * std + mean,
                        }
                    noise = chunk_noise(NOISE_SEED, index, item["max_gen_len"])
                    r = run_chunk(g, item, noise, previous, imposed=embed(t["latents"]))
                    step_frames.append(r["frames"])
                    if r["frames"] != t["latents"].shape[0]:
                        ok = False
                        continue
                    step_latent.append(float(np.abs(r["latents"] - t["latents"]).max()))
                    step_eos.append(
                        float(np.abs(np.asarray(r["eos_logits"]) - np.asarray(t["logits"][1:])).max())
                    )
                    # Mimi seul : les latents du paquet, décodés par le graphe.
                    mimi = Mimi(g, warmup_of(previous))
                    audio = mimi.decode(t["latents"] * std + mean)
                    step_audio.append(float(np.abs(audio - t["audio"]).max()))
                for key, values in (("step_latent", step_latent), ("step_eos", step_eos), ("mimi_audio", step_audio)):
                    worst[key] = max([worst.get(key, 0.0), *values])
                print(
                    json.dumps(
                        {
                            "lang": lang,
                            "chained": chained,
                            "stepwise": True,
                            "frames_onnx": step_frames,
                            "frames_package": [int(t["latents"].shape[0]) for t in theirs],
                            "latent_max_abs_diff": step_latent,
                            "eos_logit_max_abs_diff": step_eos,
                            "mimi_audio_max_abs_diff": step_audio,
                        }
                    ),
                    flush=True,
                )
    print(
        json.dumps(
            {
                "lang": lang,
                "stepwise_same_plan_and_frames": ok,
                "free_running_same_frames": free_running_ok,
                "worst": worst,
            }
        ),
        flush=True,
    )
    return ok


if __name__ == "__main__":
    mode = sys.argv[1]
    if mode == "reference":
        reference(Path(sys.argv[2]), Path(sys.argv[3]), Path(sys.argv[4]) if len(sys.argv) > 4 else None)
    elif mode == "parity":
        sys.exit(0 if parity(Path(sys.argv[2]), Path(sys.argv[3]), sys.argv[4], sys.argv[5:]) else 1)
    else:
        sys.exit(__doc__)
