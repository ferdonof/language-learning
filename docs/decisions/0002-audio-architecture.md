# ADR 0002: Audio architecture

Date: 2026-12-04. Status: accepted for the first oral version.

## Decision

| Concern | Choice |
|---|---|
| Transcription (STT) | faster-whisper 1.2.1, model `small.en`, CPU, int8 |
| Voice (TTS) | Kokoro 82M through `kokoro-onnx` 0.6.1, voice `af_heart`, CPU |
| Engine host | One persistent Python 3.13 worker (`audio/worker.py`), JSON lines over stdio, started on demand |
| Recording / playback | `pw-record` and `pw-play` child processes (PipeWire), device names from `pactl` |
| Voice mode | `audio.voice_mode`, F7 in the TUI: speak-to-text (review, then send) or speak-to-speech (auto-send, reply read aloud) |
| Recording control | Explicit start/stop; holding Right Ctrl (or F5, configurable) is push-to-talk where the terminal reports key releases. VAD is not implemented |

## Why

- **CPU for speech, GPU for the tutor.** `qwen3:8b` at `num_ctx = 8192` uses about 6.2 GB of the 8 GB card
  (ADR 0001). Whisper and Kokoro on the CPU leave the LLM untouched. Measured on this machine: Kokoro makes 3.3 s of
  audio in 0.9 s and Whisper `small.en` transcribes it in 0.7 s.
- **Kokoro over Piper.** Kokoro's weights are Apache-2.0 and `kokoro-onnx` is MIT, with a single voice pack under
  one license. Piper's voices have mixed terms (some research-only or non-commercial). Both are interchangeable
  behind the worker protocol if that changes.
- **GPL in the phonemizer, for both engines.** Correction to the first draft of this decision: Kokoro is not free
  of GPL code. `kokoro-onnx` depends on `phonemizer` (GPLv3+) and on `espeakng-loader`, which bundles the espeak-ng
  library (GPL-3.0). Piper has the same espeak-ng dependency, so this did not separate the two. It has no effect on
  local use. It would matter only if this project distributed the speech environment, which it does not: the
  engines are installed by the user (`audio install`) and run in a separate process behind a JSON protocol.
- **A worker process instead of linked libraries.** Neither engine has a usable Rust binding, the ONNX and
  CTranslate2 runtimes are large, and a separate process isolates crashes and memory. It also keeps the Rust
  binary self-contained: audio is optional and off by default.
- **PipeWire tools instead of CPAL.** The spec asks to evaluate CPAL first. Process-based capture needs no ALSA
  headers or audio thread, stopping the process releases the device, and `pw-record --target` gives device
  selection. The cost is a dependency on PipeWire tools; `doctor` reports them. A native backend can replace
  `Recorder` and `Player` without touching the rest.
- **Python 3.13.** `kokoro-onnx` requires Python below 3.14 and this system ships 3.14. `audio install` asks `uv`
  for 3.13 and builds an isolated environment under `~/.local/share/english-agent/audio/venv`.
- **PyAV pinned below 16.** faster-whisper 1.2.1 passes `metadata_errors` to `av.open`, which PyAV 19 rejects.

## Data handling

- Recordings and synthesized speech live in `~/.local/share/english-agent/audio/tmp`, are deleted after use, and
  anything older than a day is pruned at the next audio command.
- The literal transcript is kept apart from the text the learner finally sends.
- The worker never touches the network at run time (`local_files_only`). Only `audio install` downloads, and the
  Kokoro files are verified against SHA-256 values embedded in the worker.
- Transcription gives text, not pronunciation. The tutor must not infer phonetic errors from it.

## Consequences

- About 1 GB of disk for the environment and models.
- First use of each engine in a session loads its model (about 1 s here).
- Model licenses are separate from code licenses; see `THIRD-PARTY-LICENSES.md`.
