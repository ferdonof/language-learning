# Architecture

Single Rust process, two crates. Hexagonal in spirit: the domain knows nothing about HTTP, terminals or SQLite.

```
crates/domain          tutor and correction modes, chat types, the LlmProvider port
crates/english-agent
  main.rs              CLI (clap), TUI event loop, wiring
  app.rs  ui.rs  input.rs      TUI state, rendering (Ratatui) and the multiline buffer
  tutor.rs             structured reply: parse, validate, sanitize, retry, fallback
  prompts.rs           prompt assembly from prompts/ (embedded in the binary)
  ollama.rs            LlmProvider implementation over Ollama's HTTP API
  config.rs            TOML configuration, XDG paths
  store.rs + migrations/   SQLite: sessions, messages, exercises, assessments
  vault.rs memory.rs   Obsidian vault: safe paths, atomic writes, proposals, approved apply
  exercises.rs progress.rs assessment.rs   learning loop (deterministic)
  maintenance.rs       backups and retention
  audio.rs voice.rs audio_cmd.rs   PipeWire recording/playback, speech worker client, TUI voice runtime, CLI
  doctor.rs learn_cmd.rs memory_cmd.rs     CLI command handlers
```

Decisions that are easy to miss:

- **Authority of data**: SQLite owns transactional state (sessions, exercise queue, assessments); the vault owns
  learning knowledge (error notes, summaries, reports). Exercises read the vault but live in SQLite.
- **The model never changes counters**: ids, dates and occurrence counts in notes come from stored evidence.
  Model output is filtered in `tutor::sanitize` (must quote the learner's text, no no-ops, no person switch,
  severity policy, per-mode cap).
- **Vault safety**: every path is resolved inside the vault root (no `..`, no symlink escape), writes go through a
  temporary file plus rename, existing notes are backed up before changes and only appended to.
- **Schema field order matters**: constrained decoding writes fields in schema order, so `serde_json` keeps the
  order of `prompts/tasks/response-schema.json` (`original` before `corrected`). See ADR 0001.
- **Speech lives in a separate Python process** (`audio/worker.py`, JSON lines over stdio); the Rust binary links
  no speech library and works without it. See ADR 0002.
- Decisions are recorded in `docs/decisions/`.
