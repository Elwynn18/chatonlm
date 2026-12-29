# SPDX-License-Identifier: MIT
# SPDX-FileCopyrightText: 2026 Elwynn18 and ChatonLM contributors
#
# Uses pocket-tts 4.0.2 (https://github.com/kyutai-labs/pocket-tts, MIT,
# Copyright (c) Kyutai) as the reference the Rust port is compared to.
"""Fixtures des essais Rust du moteur de lecture (src-tauri/src/tts/fixtures/).

unit <voix> <sortie> : pour chaque langue, jetons du tokenizer Python
    (`tokenizers`, comme pocket_tts) sur un petit corpus, décodages,
    `prepare_text_prompt` et `split_into_best_sentences` du paquet (morceaux
    de 50 jetons dans `chunks`, de 25 dans `chunks_25`, et dans `chained_25`
    les mêmes tels que le modèle les reçoit quand ils s'enchaînent : texte
    « précédent + espace + courant », `own_tokens` jetons pour le morceau
    seul), avec
    le sous-ensemble du vocabulaire qu'il touche (le Viterbi ne voit que les
    pièces présentes dans le texte : le résultat est le même qu'avec les
    4 000) -> prompt-<langue>.json. `eos_tokens` et `fallback_tokens` sont
    les jetons de coupe du paquet (`_marker_tokens` depuis la 4.0 : la marque
    seule ou soudée à un fermant, comme « ." » en anglais).
reference <voix> <sortie> [<export>] : boucle de référence (numpy + ONNX
    Runtime, 1 fil, graphes finaux) avec un bruit imposé : conditionneur,
    premiers pas de FlowLM, premiers blocs de Mimi, fin de la phrase ->
    reference-<langue>.json. Avec <export> (dossier des exports, un
    sous-dossier par langue) : FlowLM fp32 au lieu de l'int8 livré. Les
    nombres de l'int8 dépendent du processeur (VNNI ou non) et de la version
    d'ONNX Runtime : régénérer la référence int8 sur la machine des essais,
    avec la version d'ONNX Runtime de l'app (packaging/onnxruntime.env). Le
    fichier dit d'où il vient (`onnxruntime`, `int8_kernel`) : le contrat
    Rust ne compare les nombres de l'int8 de près que s'il tourne dans les
    mêmes conditions.

<voix> : dossier des voix assemblées (assemble.py), un sous-dossier
pocket-tts-<langue> par langue.
"""

import json
import math
import sys
from pathlib import Path

LANGS = {"fr": ("french", "estelle"), "en": ("english", "alba"), "es": ("spanish", "lola")}

CORPUS = {
    "fr": [
        "Bonjour ! Comment ça va ?",
        "Oui.",
        "  Il fait beau aujourd'hui  ",
        "l’été dernier, nous sommes allés à la mer",
        "Elle a dit : « Je reviens dans cinq minutes. »",
        "Version 3.5 du logiciel ; elle corrige deux défauts (mineurs).",
        "Attendez… Je réfléchis encore,",
        "Les élèves étudient l'histoire, la géographie, les mathématiques, la physique, "
        "la chimie, la biologie, la musique, le dessin, la philosophie, l'économie, "
        "le droit, l'informatique et les langues anciennes au lycée.",
        "Première phrase. Deuxième phrase ! Troisième phrase ? Quatrième phrase. "
        "Cinquième phrase, un peu plus longue que les autres. Sixième. Septième phrase "
        "pour finir le paragraphe, avec quelques mots de plus.",
        "Le café 🙂 et le thé 東京 sont prêts.\nOn y va ?",
        "“Pourquoi ?”, demanda-t-il.",
        "Il est quatorze heures trente.",
        "Il a dit « oui »",
        "A P I REST et G P U.",
        # Cas dont le résultat a changé entre pocket-tts 3.3.0 et 4.0.2.
        "Le prix – élevé – est de 822,95 €, taxes comprises, et il augmente encore cette année.",
        "Il arrive entre 10 h – 12 h.",
        "«bonjour», dit-elle.",
        "\"salut\" les amis",
        "(voir la note) c'est important",
        "Il a dit « Stop. » Puis il est parti.",
        "Rendez-vous à 5 p.m., et pas plus tard.",
        "Voir www.kyutai.org pour la suite. Merci.",
        "Le Dr. Martin arrive. Il est en retard.",
        "Pi vaut 3.14. Et e vaut 2.71. C'est tout.",
        "Le total est de 3,14, puis 2,71, enfin 1,41, et rien d'autre à signaler dans ce long rapport annuel de la société, vraiment rien du tout.",
        "Il a crié « Attention ! », puis il a couru.",
        "Elle demande : « Tu viens ? » Il répond : « Oui. »",
        "Fin de phrase.. ; suite",
        "Une liste : un, deux ; trois –",
        "Attendez (un instant.) Voilà.",
    ],
    "en": [
        "Hello! How are you?",
        "Yes.",
        "  It is a sunny day  ",
        "She said: \"I'll be back in five minutes.\"",
        "Version 3.5 fixes two bugs; it's (mostly) stable.",
        "Wait… I'm still thinking,",
        "The students learn history, geography, mathematics, physics, chemistry, "
        "biology, music, drawing, philosophy, economics, law, computer science and "
        "ancient languages at school every single day of the week.",
        "First sentence. Second sentence! Third sentence? Fourth sentence. Fifth "
        "sentence, a little longer than the others. Sixth. Seventh sentence to end "
        "the paragraph, with a few more words.",
        "Coffee 🙂 and tea 東京 are ready.\nShall we go?",
        "“Why?”, he asked.",
        "The A P I and the G P U.",
        # Cas dont le résultat a changé entre pocket-tts 3.3.0 et 4.0.2.
        "“hello,” she said.",
        "\"hello,\" she said",
        "She said “Stop.” Then she left.",
        "He whispered (quietly.) Nobody heard.",
        "Meet me at 5 p.m., and bring Dr. Miller. Thanks.",
        "The fee is $822.95, which is a lot, and it keeps going up every single year without any explanation from the company at all.",
        "Visit www.kyutai.org today. It is free.",
        "I counted to 3. 14 people were there.",
        "Pi is 3.14. That is all.",
        "It’s ‘fine’, really.",
        "Use e.g. this one. Or that one.",
        "“Really?”, and then he left. She stayed.",
        "Wait –",
    ],
    "es": [
        "¡Hola! ¿Cómo estás?",
        "Sí.",
        "  Hace buen tiempo hoy  ",
        "Ella dijo: «Vuelvo en cinco minutos».",
        "La versión 3.5 corrige dos errores; es (casi) estable.",
        "Espera… Todavía estoy pensando,",
        "Los alumnos estudian historia, geografía, matemáticas, física, química, "
        "biología, música, dibujo, filosofía, economía, derecho, informática y lenguas "
        "antiguas en el instituto todos los días.",
        "Primera frase. ¡Segunda frase! ¿Tercera frase? Cuarta frase. Quinta frase, un "
        "poco más larga que las otras. Sexta. Séptima frase para terminar el párrafo, "
        "con algunas palabras más.",
        "El café 🙂 y el té 東京 están listos.\n¿Vamos?",
        "La A P I REST y la G P U de Nvidia.",
        # Cas dont le résultat a changé entre pocket-tts 3.3.0 et 4.0.2.
        "El precio – alto – es de 822,95 €, impuestos incluidos, y sigue subiendo cada año sin ninguna explicación de la empresa.",
        "«hola», dijo ella.",
        "Dijo «Alto.» Luego se fue.",
        "(véase la nota) es importante",
        "Quedamos a las 5 p.m., y no más tarde.",
        "Pi vale 3.14. Eso es todo.",
        "¿vienes? ¡claro que sí!",
    ],
}

# Phrases de la référence de la boucle (une par langue, un seul morceau).
REFERENCE_TEXT = {
    "fr": "Bonjour, je lis cette phrase pour vérifier le moteur.",
    "en": "Hello, I am reading this sentence to check the engine.",
    "es": "Hola, leo esta frase para comprobar el motor.",
}
REFERENCE_STEPS = 10
REFERENCE_BLOCKS = 4
NOISE_SEED = 1234


def int8_kernel():
    """Famille des noyaux int8 d'ONNX Runtime sur ce processeur : avec VNNI le
    produit u8 x s8 est exact, sans lui il sature (d'autres nombres)."""
    try:
        with open("/proc/cpuinfo") as cpuinfo:
            flags = next((line.split(":", 1)[1].split() for line in cpuinfo if line.startswith("flags")), [])
    except OSError:
        return "unknown"
    return "vnni" if {"avx512_vnni", "avx_vnni"} & set(flags) else "no-vnni"


def compact(value):
    """Flottants écrits au plus court : un float32 garde sa valeur exacte en
    9 chiffres au plus (fichiers deux fois plus petits)."""
    import numpy as np

    if isinstance(value, float):
        short = np.float32(value)
        return float(str(short)) if float(short) == value else value
    if isinstance(value, list):
        return [compact(item) for item in value]
    if isinstance(value, dict):
        return {key: compact(item) for key, item in value.items()}
    return value


def config(lang):
    from pocket_tts.utils.config import CONFIGS_DIR, load_config

    return load_config(CONFIGS_DIR / f"{LANGS[lang][0]}.yaml")


class Recorder:
    """Tokenizer de pocket_tts qui note chaque texte encodé (sous-vocabulaire)."""

    def __init__(self, path):
        import tokenizers

        tok = tokenizers.Tokenizer.from_file(str(path))
        # tokenizers >= 1.0 : encode et decode sont sur le tokenizer compilé.
        compile_ = getattr(tok, "compile", None)
        self.tok = compile_() if compile_ is not None else tok
        self.seen = set()

    def encode(self, text):
        self.seen.add(text)
        return self.tok.encode(text).ids

    def decode(self, ids):
        return self.tok.decode(ids)

    def __call__(self, text):
        import torch

        return torch.tensor(self.encode(text))[None, :]


def mini_vocab(path, seen):
    model = json.loads(Path(path).read_text())["model"]
    vocab = model["vocab"]
    haystack = ["▁" + s.replace(" ", "▁") for s in seen]
    keep = []
    for i, (piece, score) in enumerate(vocab):
        special = i < 4 or (piece.startswith("<0x") and len(piece) == 6)
        if special or any(piece in h for h in haystack):
            keep.append([i, piece, score])
    return {
        "unk_id": model["unk_id"],
        "size": len(vocab),
        "min_score": min(score for _, score in vocab),
        "vocab": keep,
    }


def unit(voices: Path, out: Path):
    from pocket_tts.models import text_chunking
    from pocket_tts.models.text_chunking import prepare_text_prompt, split_into_best_sentences

    def split(tok, text, max_tokens, options):
        items = []
        for chunk in split_into_best_sentences(tok, text, max_tokens, *options):
            prepared_chunk, guess = prepare_text_prompt(chunk, *options)
            ids = tok.encode(prepared_chunk)
            items.append(
                {
                    "text": prepared_chunk,
                    "tokens": ids,
                    "frames_after_eos": guess + 2,
                    "max_gen_len": math.ceil((len(ids) / 3.0 + 2.0) * 12.5),
                }
            )
        return items

    def chained(tok, text, options):
        """Morceaux de 25 jetons tels que le modèle les reçoit avec l'enchaînement
        (TTSModel.generate_audio_stream, teacher_force_previous_chunk)."""
        items = []
        previous = None
        for chunk in split_into_best_sentences(tok, text, 25, *options):
            fed = chunk if previous is None else f"{previous} {chunk}"
            prepared, _ = prepare_text_prompt(fed, *options)
            own, guess = prepare_text_prompt(chunk, *options)
            ids = tok.encode(prepared)
            items.append(
                {
                    "chunk": chunk,
                    "text": prepared,
                    "tokens": ids,
                    "frames_after_eos": guess + 2,
                    "max_gen_len": math.ceil((len(ids) / 3.0 + 2.0) * 12.5),
                    "own_tokens": len(tok.encode(own)),
                }
            )
            previous = chunk
        return items

    out.mkdir(parents=True, exist_ok=True)
    for lang in LANGS:
        cfg = config(lang)
        path = voices / f"pocket-tts-{lang}" / "tokenizer.json"
        tok = Recorder(path)
        options = (
            cfg.pad_with_spaces_for_short_inputs,
            cfg.remove_semicolons,
            cfg.append_terminal_punctuation,
            cfg.capitalize_first_letter,
            cfg.replace_characters,
        )
        encode, decode, prepare, chunks, chunks_25, chained_25 = [], [], [], [], [], []
        for text in CORPUS[lang]:
            ids = tok.encode(text)
            encode.append([text, ids])
            for part in (ids, ids[1:], ids[:3], ids[2:5]):
                decode.append([part, tok.decode(part)])
            prepared, guess = prepare_text_prompt(text, *options)
            prepare.append([text, prepared, guess])
            chunks.append([text, split(tok, text, 50, options)])
            chunks_25.append([text, split(tok, text, 25, options)])
            chained_25.append([text, chained(tok, text, options)])
        if hasattr(text_chunking, "_marker_tokens"):
            eos = text_chunking._marker_tokens(tok, (".", "!", "...", "?"))
            fallback = text_chunking._marker_tokens(tok, (",", ";", ":"))
        else:  # pocket-tts < 4
            _, *eos = tok.encode(".!...?")
            _, *fallback = tok.encode(",;:")
        fixture = {
            "language": lang,
            "tokenizer": mini_vocab(path, tok.seen),
            "eos_tokens": eos,
            "fallback_tokens": fallback,
            "encode": encode,
            "decode": decode,
            "prepare": prepare,
            "chunks": chunks,
            "chunks_25": chunks_25,
            "chained_25": chained_25,
        }
        target = out / f"prompt-{lang}.json"
        target.write_text(json.dumps(fixture, ensure_ascii=False, separators=(",", ":")))
        print(target, target.stat().st_size, "bytes,", len(fixture["tokenizer"]["vocab"]), "pieces")


def reference(voices: Path, out: Path, export: Path | None = None):
    import numpy as np
    import onnxruntime as ort
    from safetensors.numpy import load_file

    from pocket_tts.models.text_chunking import prepare_text_prompt

    out.mkdir(parents=True, exist_ok=True)
    so = ort.SessionOptions()
    so.intra_op_num_threads = 1
    so.inter_op_num_threads = 1
    so.execution_mode = ort.ExecutionMode.ORT_SEQUENTIAL
    so.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL
    for lang, (_, voice) in LANGS.items():
        cfg = config(lang)
        d = voices / f"pocket-tts-{lang}"
        tok = Recorder(d / "tokenizer.json")
        text, guess = prepare_text_prompt(
            REFERENCE_TEXT[lang],
            cfg.pad_with_spaces_for_short_inputs,
            cfg.remove_semicolons,
            cfg.append_terminal_punctuation,
            cfg.capitalize_first_letter,
            cfg.replace_characters,
        )
        tokens = tok.encode(text)
        frames_after_eos = guess + 2
        max_gen_len = math.ceil((len(tokens) / 3.0 + 2.0) * 12.5)
        st = load_file(str(d / f"{voice}.safetensors"))
        caches = [st[f"transformer.layers.{i}.self_attn/cache"][:, 0] for i in range(6)]
        p0 = int(st["transformer.layers.0.self_attn/offset"][0])
        voice_kv = np.ascontiguousarray(
            np.stack(caches, 0)[:, :, :p0].transpose(2, 0, 1, 3, 4)
        )  # [P, L, 2, H, D]
        tc = ort.InferenceSession(str(d / "text_conditioner.onnx"), so)
        flow = export / lang / "flow_lm_step.onnx" if export else d / "flow_lm_step.int8.onnx"
        fl = ort.InferenceSession(str(flow), so)
        mi = ort.InferenceSession(str(d / "mimi_decoder.onnx"), so)
        rng = np.random.default_rng(NOISE_SEED)
        noise = (rng.standard_normal((max_gen_len, 32)) * math.sqrt(0.3)).astype(np.float32)
        te, bos = tc.run(None, {"token_ids": np.asarray(tokens, np.int64)[None]})
        x = np.concatenate([te, bos], axis=1)
        buf = np.empty((p0 + x.shape[1] + max_gen_len + 1,) + voice_kv.shape[1:], np.float32)
        buf[:p0] = voice_kv
        P = p0
        steps, latents, eos_step, frames = [], [], None, 0
        for g in range(max_gen_len):
            latent, ml, el, nx, nk = fl.run(
                None, {"inputs_embeds": x, "past_kv": buf[:P], "noise": noise[g][None]}
            )
            buf[P : P + nk.shape[0]] = nk
            P += nk.shape[0]
            if g < REFERENCE_STEPS:
                steps.append(
                    {
                        "latent": latent[0].tolist(),
                        "mimi_latent": ml[0].tolist(),
                        "eos_logit": float(el[0, 0]),
                        "new_kv_rows": int(nk.shape[0]),
                        "new_kv_head": nk[-1].reshape(-1)[:16].tolist(),
                        "next_embeds_head": nx.reshape(-1)[:16].tolist(),
                    }
                )
            if el[0, 0] > -4.0 and eos_step is None and g >= 6:
                eos_step = g
            if eos_step is not None and g >= eos_step + frames_after_eos:
                break
            x = nx
            latents.append(ml[0])
            frames += 1
        # Mimi : premiers latents un par un, puis le reste d'un coup.
        past = np.zeros((250, 2, 2, 8, 64), np.float32)
        conv = np.zeros(14720, np.float32)
        offset = 0
        blocks, audio = [], []
        for i in range(len(latents)):
            if i > REFERENCE_BLOCKS:
                break
            lat = np.stack(latents[i : i + 1] if i < REFERENCE_BLOCKS else latents[i:], 0)[None]
            a, past, conv = mi.run(
                None,
                {"latent": lat, "offset": np.array(offset, np.int64), "past_kv": past, "conv_state": conv},
            )
            offset += 16 * lat.shape[1]
            a = a[0, 0]
            audio.append(a)
            if i < REFERENCE_BLOCKS:
                blocks.append(
                    {
                        "head": a[:32].tolist(),
                        "rms": float(np.sqrt((a**2).mean())),
                        "sum": float(a.sum()),
                    }
                )
        audio = np.concatenate(audio)
        fixture = {
            "language": lang,
            "voice": voice,
            "flow": "fp32" if export else "int8",
            "onnxruntime": ort.__version__,
            "int8_kernel": int8_kernel(),
            "text": text,
            "tokens": tokens,
            "voice_positions": p0,
            "frames_after_eos": frames_after_eos,
            "max_gen_len": max_gen_len,
            "noise": noise[: max(frames + frames_after_eos + 1, REFERENCE_STEPS)].tolist(),
            "conditioner": {
                "text_head": te[0, :, :8].tolist(),
                "text_sums": te[0].sum(axis=1).tolist(),
                "bos_head": bos.reshape(-1)[:32].tolist(),
                "bos_sum": float(bos.sum()),
            },
            "steps": steps,
            "eos_step": eos_step,
            "frames": frames,
            "mimi_blocks": blocks,
            "audio_samples": int(audio.shape[0]),
            "audio_rms": float(np.sqrt((audio**2).mean())),
        }
        target = out / f"reference-{lang}.json"
        target.write_text(json.dumps(compact(fixture), ensure_ascii=False, separators=(",", ":")))
        print(target, target.stat().st_size, "bytes; frames", frames, "eos", eos_step)


if __name__ == "__main__":
    mode, voices, out = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3])
    if mode == "reference" and len(sys.argv) > 4:
        reference(voices, out, Path(sys.argv[4]))
    else:
        {"unit": unit, "reference": reference}[mode](voices, out)
