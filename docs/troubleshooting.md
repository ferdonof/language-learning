# Troubleshooting

Start with `english-agent doctor`: it checks the version, config file, log directory, database, vault and Ollama
(including whether the configured model is installed) and exits non-zero when something fails.

| Symptom | Cause and fix |
|---|---|
| `Cannot reach the LLM server ... Is Ollama running?` | Start Ollama (`ollama serve`) and check `llm.base_url`. |
| `No model configured` / `model "x" not installed` | Run `english-agent models` and set `llm.model` to an exact tag from that list. |
| `The LLM request timed out` | The first request loads the model. Raise `llm.request_timeout_seconds` or use a smaller model. |
| Answers are slow and `ollama ps` shows CPU offload | Keep `llm.num_ctx = 8192`; larger contexts push `qwen3:8b` off the GPU on 8 GB cards. |
| Answers appear as plain text without a CORRECTIONS block | The model did not return valid JSON twice; the app shows the raw text and flags it. Try again or use a stronger model. |
| `config file not found` | The path given with `--config` or `ENGLISH_AGENT_CONFIG` does not exist. `config init` creates it. |
| `llm.temperature must be ...` and similar | The message names the key to fix in the config file. |
| `database is locked` | Another process holds the database (a second instance or a backup tool). The app waits 5 seconds, then reports it. Close the other process. |
| `database schema version N is newer ...` | The database was written by a newer build. Upgrade the binary; never edit `user_version`. |
| Database corrupt (`file is not a database`) | Restore the latest snapshot from `~/.local/share/english-agent/backups/` over the database file. The vault is unaffected. |
| `<path> is not empty; memory init only works on a new or empty directory` | Choose a new folder in `memory.vault_path`. Existing vaults are never modified by `init`. |
| `memory check` reports `broken link` or YAML errors | Fix the named note by hand. The app never rewrites a note it cannot parse. |
| `approval needed: run interactively or pass --yes` | `memory apply` asks for confirmation on a terminal; pass `--yes` in scripts. |
| `The speech engines are not installed` | Run `english-agent audio install`, or set `audio.python` to an existing environment. |
| `recording could not start` | Wrong `audio.input_device` or no sound server. Pick a name from `english-agent audio devices` or leave it empty. |
| `No speech was detected.` | The microphone is muted or too quiet, or the recording was too short. Check the input level and speak closer. |
| `The speech worker did not answer within N s` | Raise `audio.request_timeout_seconds`. The worker restarts on the next use. |
| Voice keys say `Voice is off` | Set `audio.enabled = true` and make `english-agent doctor` pass. See [audio](audio.md). |
| Terminal too small | Enlarge it to at least 40x10. |
| Shift+Enter inserts no new line | Many terminals cannot report it. Use `Ctrl+J` or `Alt+Enter`. |
| Terminal looks broken after a crash | Run `reset`. A panic hook restores the terminal in normal cases. |

Logs: `~/.local/state/english-agent/english-agent.log.<date>`. They contain request ids and error messages, never
your messages. Old files are removed after `backup.log_days` days.
