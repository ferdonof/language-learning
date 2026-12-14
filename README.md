# English Learning Agent

Local, terminal-first English tutor (Rust + Ratatui, Ollama, Obsidian memory).
Full specification: [docs/spec-v2.md](docs/spec-v2.md).

## Documentation

[Installation (local and offline)](docs/setup-linux.md) · [Voice](docs/audio.md) · [Troubleshooting](docs/troubleshooting.md) · [Performance](docs/performance.md) · [Architecture](docs/architecture.md) · [Specification](docs/spec-v2.md) · [Third-party licenses](THIRD-PARTY-LICENSES.md)

## Development

Toolchain is managed with [mise](https://mise.jdx.dev): `mise install`.

```sh
cargo build
cargo test
cargo fmt --check && cargo clippy --all-targets
scripts/package.sh          # release archive in dist/
python3 scripts/licenses.py # license audit (regenerates THIRD-PARTY-LICENSES.md)
```

`cargo test` includes end-to-end tests of the binary against a mock Ollama (`crates/english-agent/tests/cli.rs`).

## Usage

```sh
english-agent config init   # write ~/.config/english-agent/config.toml
english-agent models        # list installed Ollama models, then set llm.model
english-agent doctor        # check config and Ollama (non-zero exit on failure)
english-agent session list  # saved sessions (SQLite), newest first
english-agent session show 1
english-agent               # start the TUI
```

`--config <path>` or `ENGLISH_AGENT_CONFIG` overrides the config path. Logs go to
`$XDG_STATE_HOME/english-agent/` (default `~/.local/state/english-agent/`).
In the input, `Enter` sends and `Ctrl+J` / `Shift+Enter` / `Alt+Enter` add a new line.
`Ctrl+C` cancels a running request (the draft is restored); otherwise it quits.

## Statistics

The **Statistics** mode (last in the menu) shows your study streak (current and longest), a GitHub-style grid of the
last weeks of activity, totals for your classes, corrections per 100 words, exercise accuracy and assessments taken.
A day counts when you sent a message, took an assessment or practised an exercise. Days follow your local time zone.
The app starts with the menu focused on its first option; `Up`/`Down` choose a mode and `Enter` moves into it.

## Voice (optional)

Dictate with `F5` (hold `Right Ctrl` to talk and release to transcribe in terminals with the kitty keyboard protocol, otherwise press again to transcribe; the text lands in the input for you to edit) and hear the last reply
with `F6`. `F7` switches between speak-to-text (you review and send) and speak-to-speech (sent at once, reply read aloud). Everything runs locally: faster-whisper for transcription, Kokoro for the voice. Set up once with
`english-agent audio install` (about 1 GB), then `audio.enabled = true`. Details, limits and licenses: [docs/audio.md](docs/audio.md).

## Corrections

The tutor answers with validated JSON (reply, corrections, follow-up question). Set `app.correction_mode`:
`fluency` (max 1 correction), `coaching` (max 3, default), `strict` (max 8) or `exam` (none). Corrections that
do not quote your text, change nothing or switch "I" to "you" are discarded. Invalid JSON is retried once, then
shown as plain text. Sessions keep the structured reply, visible with `english-agent session show <id>`.

## Memory (Obsidian vault)

Long-term memory is a plain Markdown vault, by default `~/Documents/Obsidian/English-Learning` (`memory.vault_path`).

```sh
english-agent memory init [--git]      # new or empty folder only; never touches existing content
english-agent memory check             # YAML, duplicate ids, broken [[links]]
english-agent memory search work on    # lines containing every word
english-agent memory propose 3         # what session #3 would write (writes nothing)
english-agent memory apply 3 [--yes] [--commit]   # asks for approval; backs up to .english-agent-backups/
```

At startup the tutor receives a compact context from the vault (profile, recurring errors, last summary), fenced as
untrusted data. After a session, `memory apply` writes the transcript, a summary and one note per distinct correction.
Ids, dates and counters come from the stored corrections, never from the model. All paths are confined to the vault
(no `..`, no symlink escapes) and writes are atomic. Existing notes are only appended to: counters and evidence are
updated, your own text is preserved.

## Learning loop

```sh
english-agent exercises generate         # from error notes seen at least twice (--min N)
english-agent exercises practice         # answer what is due; spaced repetition (1, 3, 7, 14, 30 days)
                                         # same review in the TUI: select the Exercises mode (type the answer, Enter checks, Enter again moves on)
english-agent exercises list
english-agent exercises export-anki --out cards.tsv   # Anki "Import File", re-import updates cards
english-agent progress errors            # recurring errors with counts
english-agent progress report [--monthly] [--save]    # counts and trend vs the previous period
english-agent assessment run [--task ID] # fixed writing task, strict review, no memory
english-agent assessment history         # same task over time; model changes are flagged
```

Exercises are built deterministically from the `## Original` / `## Improved` sections of the error notes, so
**edit a note before running `exercises generate`** if the tutor's correction is not what you want to learn.
The queue lives in SQLite (single source of truth for state). Reports and assessments show correction counts
produced by the tutor model: indicative only, never a CEFR level.

## Status

Sprint 1 done: TUI, multiline input, TOML config, tracing, Ollama chat. Phases 0-5 and 8 done (TUI, Ollama chat, SQLite sessions, structured corrections, Obsidian memory, exercises, progress, assessments). Phase 9 done (integration and recovery tests, backups and retention, packaging, license audit, measurements). Phases 6-7 done in a first version: dictation with an editable transcript and read-aloud, with explicit start/stop. Not implemented: voice activity detection, streaming playback, pronunciation feedback.
