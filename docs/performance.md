# Performance measurements

Measured on 2026-12-04 with `scripts/measure.py` (release build, thin LTO, stripped).
Machine: Intel Core i9-13950HX, 64 GB RAM, NVIDIA RTX 4060 Laptop (8 GB VRAM), Linux. Model `qwen3:8b`,
`think = false`, `num_ctx = 8192`, nine fixed tutor prompts (`tests/prompts/benchmark_cases.json`), one pass.

| Metric | Result |
|---|---|
| Binary size | 5.8 MiB |
| CLI start (`session list`), median of 5 | ~3 ms |
| CLI peak RSS | ~23 MiB |
| TUI time to first frame (through a pty) | ~5 ms |
| TUI idle RSS | ~12 MiB |
| TUI RSS after one chat turn | ~13 MiB |
| One tutor turn, request to full answer, median | 4.3 s (the answer is shown when complete) |
| Generation speed, median | 38 tok/s in this run (45 tok/s in the model benchmark) |
| Model residency | `ollama ps`: 6.2 GB, 100% GPU at context 8192 |
| GPU memory used (whole GPU, includes other applications) | ~6.0 GiB |

Notes and limits:

- Responses use constrained JSON output, so the first streamed token is just `{`; time to first token would be
  misleading. The user-visible latency is the full-answer time above.
- With Ollama's default 32768 context, the same model used 10 GB and ran 34% on CPU. Keeping `num_ctx = 8192`
  is what makes it fit entirely on the GPU.
- Not measured: speech-to-text and text-to-speech (audio is not implemented yet); runs over several hours;
  other machines. Numbers come from one pass and vary run to run (tokens per second varied by about 15%).

## Speech engines (CPU)

Measured with `python3 scripts/measure.py --audio` (3 requests per case; "warm" is the median of the last two).
Whisper `small.en` int8 and Kokoro run on the CPU, so the GPU memory in use did not change.

| Case | Cold (first request) | Warm |
|---|---|---|
| Voice, 6 words (2.0 s of audio) | 0.95 s | 0.47 s |
| Voice, 50 words (17.8 s of audio) | 2.8 s | 2.8 s |
| Transcription of 2.0 s of speech | 1.2 s | 0.67 s |
| Transcription of 17.8 s of speech | 1.4 s | 1.2 s |
| Worker memory with both models loaded | 2.2 GB RSS | |

- A tutor reply is synthesized completely before it plays, so the wait for audio is about 3 s for a 50-word reply
  on top of the LLM turn.
- Transcription is roughly 15x faster than real time for longer speech.
- Real microphone input was tested through the TUI (recording timer, transcription, "No speech was detected." for
  silence); dictation of actual speech was tested with a stand-in recorder that supplies a synthesized WAV.

Reproduce:

```sh
cargo build --release
python3 scripts/measure.py --model qwen3:8b    # add --no-llm to skip the model parts
```
