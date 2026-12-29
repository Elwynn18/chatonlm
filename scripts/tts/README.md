# Read-aloud voices: ONNX export of Pocket TTS

ChatonLM reads answers aloud with [Pocket TTS](https://github.com/kyutai-labs/pocket-tts)
(Kyutai, MIT code, CC BY 4.0 weights), run by ONNX Runtime from Rust
(`src-tauri/src/tts/`). These scripts turn a pinned revision of the official
weights into the files the app downloads. The code is inspired by
pocket-tts (MIT, Copyright (c) Kyutai).

| Script                 | Role                                                                                                                                                                 |
| ---------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `export_onnx.py`       | Exports `text_conditioner.onnx`, `flow_lm_step.onnx` (one per language) and `mimi_decoder.onnx` (shared), with explicit state, plus `manifest.json`.                 |
| `quantize.py`          | Dynamic int8 quantization of `flow_lm_step.onnx`, per channel, transformer only (flow network kept in fp32).                                                         |
| `assemble.py`          | Builds `pocket-tts-<fr\|en\|es>/` with the app's file names, downloads `tokenizer.json` and the voice from Kyutai, prints sizes and SHA-256.                         |
| `fixtures.py`          | Writes the Rust test fixtures (`src-tauri/src/tts/fixtures/`): tokenizer and text preparation of the Python package, step-by-step reference of the loop.             |
| `reference_chained.py` | Reference loop over the ONNX graphs with or without chunk chaining (`teacher_force_previous_chunk`): multi-chunk reference files, parity against the Python package. |
| `requirements.txt`     | Pinned Python environment.                                                                                                                                           |

## Re-exporting a revision

1. In a Python 3.12 virtual environment kept under `.tools/`:
   `pip install -r scripts/tts/requirements.txt`. To move to newer weights,
   bump `pocket-tts`: its `config/<language>.yaml` pins the weight and
   tokenizer revisions, `utils.get_predefined_voice` the voice revision (a
   voice only works with the weights it was computed from). Keep
   `onnxruntime` at the version the app ships: the int8 graph does not give
   the same numbers from one ONNX Runtime version to the next, and it is
   also the quantizer.
2. For each language (`french`, `english`, `spanish`):
   `python export_onnx.py french out/fr`, then
   `python quantize.py out/fr/flow_lm_step.onnx out/fr/flow_lm_step.int8.onnx`.
   The Mimi decoder is identical for all languages (`assemble.py` checks it).
   Its weights did not change between pocket-tts 3.3.0 and 4.0.2: pass the
   published file with `--mimi` to keep its SHA-256.
3. Check the export against the Python package, same noise, with and
   without chaining:
   `python reference_chained.py parity <voices> out/fr fr "<text>"…`.
   Generation is autoregressive and chaotic: only the step-by-step figures
   (inputs imposed from the package) are expected to be tiny (about 1e-5).
4. Listen before shipping (int8 changes durations and pauses if done per
   tensor; see `.tools/research/57-tts-engine.md`).
5. Update the revisions in `assemble.py`, then
   `python assemble.py .tools/voice-models --export fr=out/fr --export en=out/en --export es=out/es --release out/release`.
   `out/release/` holds the GitHub release assets (`mimi_decoder.onnx`,
   `<lang>-flow_lm_step.int8.onnx`, `<lang>-text_conditioner.onnx`).
6. Copy the printed sizes and SHA-256 into `CATALOG`
   (`src-tauri/src/tts/models.rs`), bump the release tag, regenerate the
   fixtures into a scratch folder and copy `prompt-*.json`,
   `reference-*.json` and `chained-*.json` to `src-tauri/src/tts/fixtures/`
   (`python fixtures.py unit .tools/voice-models <out>`,
   `python fixtures.py reference .tools/voice-models <out>` and
   `python reference_chained.py reference .tools/voice-models <out>` for the
   chained chunks), then run the contracts:
   `CHATONLM_VOICE_MODELS_DIR=$PWD/.tools/voice-models cargo test --manifest-path src-tauri/Cargo.toml --lib tts_contract -- --ignored`.

## int8 references depend on the machine

The shipped FlowLM graph is quantized to int8. Its numbers depend on the
processor (the u8 × s8 product is exact with VNNI and saturates without) and
on the ONNX Runtime version, so an int8 reference is only valid where it was
produced. Each reference file records this (`int8_kernel`, `onnxruntime`).
The Rust contracts always check what does not depend on int8 (chunking,
tokens, text conditioner, shape of the calls, Mimi replayed on the reference
latents, warm-up, fade-in) and compare the FlowLM numbers closely only under
the recorded conditions; elsewhere they fall back to a structural comparison
(coarse first step, nearby frame counts, end found) and say so. Regenerate
the references on the machine that runs the contracts, with the ONNX Runtime
version of `packaging/onnxruntime.env`, to get the close comparison back.
`CHATONLM_TTS_INT8_REFERENCE=numbers` or `structure` forces either mode.
