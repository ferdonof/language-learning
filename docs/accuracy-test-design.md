# Accuracy test design: corrections and replies

Status: proposal, not implemented.

## Why

The existing `scripts/benchmark_models.py` (9 cases in `tests/prompts/benchmark_cases.json`) checks format and
rough error spotting. It is too weak to decide whether a model can be trusted to teach:

- One pass per case at temperature 0.3, so run-to-run variation is not measured.
- "Found the error" means the quoted text contains the expected fragment. It does not check that the proposed
  correction is right.
- Only two clean cases exist, so false positives (the most harmful failure for a learner) are barely measured.
- Nothing checks whether an explanation is correct.

## Principle

The reference ("gold") data must not come from a model. A person writes and reviews every case, and scoring is
deterministic: no model judges another model.

## 1. Gold set

`tests/accuracy/gold.json`, about 80 cases. Each case has:

- the input text;
- the errors with their spans;
- the set of acceptable corrections (several can be valid);
- the expected category;
- spans that must not be touched.

Suggested mix:

- Typical Spanish-speaker errors: "I am agree", false friends, "thinking to use".
- Technical English (architecture, incidents, code review).
- Several errors in one sentence.
- Correct texts (about 40%).
- Correct but unusual phrasing (like the existing `stiff-but-correct`).

## 2. Metrics

| Metric | What it catches |
|---|---|
| Detection precision | Invented corrections on correct text |
| Detection recall | Errors that slip through |
| F0.5 | One summary that weighs precision above recall |
| Valid fix | Applying the change gives a sentence from the acceptable set |
| Category accuracy | Wrong label (grammar, vocabulary, ...) |
| False positives on clean cases | Correcting what was already right |
| Ungrounded quotes | A correction quoting text that is not in the input |
| Stability | 5 runs per case: does it flag the same things every time? |

Also score what the user actually sees, after the app's own filters (it drops corrections that do not quote the
text), not only the raw model output.

## 3. Explanations

There is no deterministic check for a free-text explanation. Use a per-case list of rule keywords that a correct
explanation must mention (for example, "agree" is a verb, not an adjective).

Optional: a larger model as judge, calibrated first against about 20 cases scored by hand. It shares biases with
the models under test, so treat it as a signal, not a verdict.

## 4. Statistical care

With about 80 cases, differences under 8-10 points are noise. Reports include bootstrap confidence intervals, and
two models are compared on the same cases and seeds.

## 5. Where it lives

- `scripts/accuracy_eval.py`, run on demand: it needs Ollama and is not deterministic, so it is not part of
  `cargo test`.
- The scoring code has unit tests over recorded model outputs, so the scorer itself is tested.
- Results go to `docs/decisions/`, with acceptance thresholds per model.

## Limits

- Draft cases written by a model inherit that model's mistakes. A person fluent in English must validate every
  case before it counts as gold.
- Speech-to-text accuracy is out of scope here. It could be measured separately with word error rate on recorded
  sentences.
