# Installation on Linux (local and offline)

English Learning Agent runs entirely on your machine: terminal UI, local LLM through Ollama, SQLite for state and an
Obsidian-compatible Markdown vault for memory. No browser, desktop session or cloud service is needed.

## Requirements

| Need | Notes |
|---|---|
| Linux, UTF-8 terminal | At least 40x10 characters; the side panel appears from 70 columns. Works over SSH. |
| [Ollama](https://ollama.com) | Listening on `127.0.0.1:11434`. Keep it bound to localhost. |
| PipeWire tools, `uv` | Only for voice (`pw-record`, `pw-play`, `pactl`; `uv` creates the Python 3.13 environment). See [audio](audio.md). |
| An Ollama model | Default `qwen3:8b` (see [ADR 0001](decisions/0001-model-benchmark.md)). About 6 GB of VRAM at `num_ctx = 8192`. |
| Rust stable and a C compiler | Only to build from source. SQLite is compiled in (`gcc` or `clang` required). |

## Build and install

```sh
mise install                                  # Rust toolchain from mise.toml (or use rustup)
cargo build --release --locked
install -Dm755 target/release/english-agent ~/.local/bin/english-agent
```

Or build the release archive (`dist/english-agent-<version>-<arch>-linux.tar.gz` plus a `.sha256`):

```sh
scripts/package.sh
```

The binary is self-contained: prompts, migrations and the default configuration are embedded.

## Install from the release archive (one directory)

On the target machine, with Ollama installed and running (and `uv` if you want voice):

```sh
tar xzf english-agent-<version>-<arch>-linux.tar.gz
cd english-agent-<version>-<arch>-linux
./install.sh --prefix ~/english-agent --with-audio --pull-model
```

Everything goes into that one directory: the launcher `bin/english-agent`, the binary, the config, the database,
logs, the speech engines and the Obsidian vault (`vault/`). The launcher points the app's config, data, state and
cache folders at it, so nothing is written elsewhere and deleting the directory removes the app and its data.
Options: `--with-audio` installs the speech engines (about 1 GB) and turns voice on; `--pull-model` runs
`ollama pull` for the configured model. Running the installer again upgrades the binary and keeps your config,
database and vault. It finishes with `english-agent doctor`.

To carry your history to the new machine, run `english-agent backup` on the old one and copy the database snapshot
to `<prefix>/data/english-agent/english-agent.sqlite3` and your vault folder to `<prefix>/vault` before first use.
If you move the directory later, update `memory.vault_path` in `<prefix>/config/english-agent/config.toml`.

## First run (building from source)

```sh
english-agent config init        # writes ~/.config/english-agent/config.toml (never overwrites)
english-agent models             # models installed in Ollama
$EDITOR ~/.config/english-agent/config.toml   # set llm.model if you do not use the default
english-agent memory init        # creates the vault (new or empty folder only)
english-agent doctor             # must end without [FAIL]
english-agent                    # start the TUI
```

Without a config file the built-in defaults apply (same values as `config/default.toml`).
Paths follow XDG: config `~/.config/english-agent/`, data `~/.local/share/english-agent/` (SQLite database and
`backups/`), logs `~/.local/state/english-agent/`. Override with `--config`, `ENGLISH_AGENT_CONFIG`, or the
`XDG_*` variables.

## Fully offline installation

Do the downloads once on a connected machine, then copy the files across.

1. **Ollama and the model**: install Ollama from your distribution or its release archive, run
   `ollama pull qwen3:8b`, and copy the model store (`~/.ollama/models`) to the offline machine.
2. **Rust dependencies**: on the connected machine, in the repository:

   ```sh
   cargo vendor --locked vendor > vendor-config.toml     # about 350 MB
   ```

   Copy the repository together with `vendor/`, then create `.cargo/config.toml` on the offline machine:

   ```toml
   [source.crates-io]
   replace-with = "vendored-sources"

   [source.vendored-sources]
   directory = "vendor"
   ```

   and build with `cargo build --release --locked --offline` (or `scripts/package.sh --offline`).
   This was verified: a clean build from the vendored sources succeeds.
3. **Toolchain**: copy the Rust toolchain too (`rustup toolchain` directory, or the standalone installer for your
   platform), or simply build on a connected machine of the same architecture and copy the binary.

## Privacy and backups

- Nothing leaves the machine: only the configured `llm.base_url` is contacted. Keep it on localhost.
- The vault is plain files. Do not sync it to a cloud folder unless you accept that.
- `english-agent backup` writes a consistent database snapshot to `~/.local/share/english-agent/backups/` and prunes
  old snapshots, vault backup folders and log files according to `[backup]` in the config
  (`keep_db`, `keep_vault`, `log_days`). Snapshots and the vault contain your writing and are **not encrypted**:
  encrypt them yourself (for example with `age` or `gpg`) before copying them elsewhere.
- `memory init --git` makes the vault a Git repository and `memory apply --commit` records each approved change.
- Voice is optional and off by default. When enabled, recordings are deleted right after transcription; see
  [audio](audio.md).
