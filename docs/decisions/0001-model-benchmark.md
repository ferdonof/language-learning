# ADR 0001 — Default LLM: `qwen3:8b` with thinking disabled

**Status:** accepted (2026-12-04) · **Raw data:** [0001-benchmark-results.json](0001-benchmark-results.json)
**Reproduce:** `python3 scripts/benchmark_models.py qwen3:8b qwen3:14b` (cases in `tests/prompts/benchmark_cases.json`)

## Method

Same system prompts, same 9 cases and same JSON schema (spec 10.5) for every model, via Ollama structured
outputs. `temperature=0.3`, `num_ctx=8192`, one run per case after a warm-up call. Hardware: RTX 4060 Laptop
(8 GB VRAM), 64 GB RAM. Each model ran with `think=false` on all 9 cases and `think=true` on the first 3.
Cases: 5 with known errors, 1 clean text, 1 stiff-but-correct text, 1 over-saturated text, 1 plain conversation turn.

Only installed models were tested. `qwen3-coder:30b` (a coding model, 18 GB) and models not yet downloaded
(e.g. Gemma) were **not** benchmarked.

## Results (automated)

| Metric | qwen3:8b | qwen3:14b |
|---|---|---|
| Valid JSON / schema | 9/9 / 9/9 | 9/9 / 9/9 |
| Known errors found (recall) | 10/12 | 12/12 |
| Corrections quoting the learner's exact words | 12/12 | 16/16 |
| Policy checks (≤3 corrections, no invented error, short reply, question) | 6/6 | 5/6 |
| Median latency per turn | **4.0 s** | 19.0 s |
| Generation speed | 45.8 tok/s | 11.3 tok/s (partial CPU offload) |
| `think=true`: median latency / recall on 3 cases | 7.2 s / 5 of 6 | 52.3 s / 6 of 6 |

## Qualitative reading (author's judgement, small sample)

- **14b invented an error in the clean text** ("are stable" → "become stable", explanation wrong) and
  over-corrected the stiff-but-correct sentence with two edits. It also described the learner's text
  as "mostly correct, small improvement" while correcting nothing important. This violates the spec rule
  "detect real errors without inventing them".
- **8b was conservative**: left the clean text alone, produced one naturalness suggestion for the stiff
  sentence (severity low), and kept the saturation case under the cap. Its misses were `split it in` →
  `into` and `since three months`.
- Both models sometimes mislabel severity and write vague explanations; this needs prompt work in phase 4.
- Thinking mode added 2–6x latency for at most one extra detected error in 3 cases.

## Decision

Use `qwen3:8b` with `think = false` and `num_ctx = 8192`. For conversational turns, latency (4 s vs 19 s)
and a lower false-positive rate matter more than the 2 extra errors the 14b model caught. `qwen3:14b` stays
selectable through `llm.model`.

## Limits and revisit conditions

One run per case, 9 cases, temperature 0.3: differences of one case are not statistically meaningful.
Recall and "grounded" are substring checks; naturalness and explanation quality were judged by reading, not scored 1–5.
Revisit after phase 4 with a larger case set, after downloading other candidates, or if recall of real errors
proves too low in practice (then try 14b only for Writing/Strict mode, where latency matters less).

## Addendum — phase 4 prompts (same day)

The benchmark script now builds the prompt exactly as the app does (`prompts/tasks/correction*.md` + `response-schema.json`).
Re-run with `qwen3:8b`, `think=false`, coaching mode, 9 cases, one run each:

| | Old ad-hoc prompt | Shipped phase-4 prompt |
|---|---|---|
| Known errors found | 10/12 | 12/12 |
| Corrections quoting learner's words | 12/12 | 14/14 |
| Policy checks | 6/6 | 6/6 after the app-side severity cap (raw model output: 5/6) |
| Median latency | 4.0 s | ~4 s (up to 8 s on 3-correction answers) |

Known weaknesses of `qwen3:8b`, handled in the app instead of the prompt (`tutor::sanitize`):
- It labels merely unnatural wording `medium` severity → capped to `low`.
- It sometimes turns the learner's first person into the second ("Me and my team" → "You and your team") → such corrections are dropped.
- It may propose non-minimal fixes ("I am agree" → "I am in agreement" instead of "I agree") and repeat the corrected sentence in `reply`. Not mitigated; revisit with a larger case set or `qwen3:14b` for Strict mode.

## Addendum — schema field order matters (found in phase 8)

With constrained decoding the model writes JSON fields in the order of the schema. The app originally sent the
schema with keys sorted alphabetically (`category, corrected, explanation, original, severity`), so the model produced
`corrected` before quoting `original` and often returned corrections identical to the original text (dropped as no-ops).
`serde_json` now uses `preserve_order` and a test pins `original` before `corrected`. The benchmark script always
used the file order, so the results above are not affected, but any run through the app before this fix was.
