//! End-to-end tests of the compiled binary against a mock Ollama server and temporary
//! XDG/HOME directories. Nothing here touches the real user data.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const REVIEW: &str = r#"{"reply":"Good start.","corrections":[{"original":"I am agree","corrected":"I agree","category":"grammar","explanation":"No 'am' with agree.","severity":"high"}],"vocabulary":[],"follow_up_question":"Why?","memory_candidates":[]}"#;

/// Minimal Ollama: /api/version, /api/tags and /api/chat (structured when `format` is present).
fn mock_ollama() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { break };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = s.read(&mut chunk).unwrap_or(0);
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(i) = text.find("\r\n\r\n") {
                    let len = text[..i]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if buf.len() >= i + 4 + len {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            let req = String::from_utf8_lossy(&buf).to_string();
            let body = if req.starts_with("GET /api/version") {
                r#"{"version":"0.0.0-test"}"#.to_string()
            } else if req.starts_with("GET /api/tags") {
                r#"{"models":[{"name":"test-model:1"}]}"#.to_string()
            } else {
                let content = if req.contains("\"format\"") {
                    REVIEW.to_string()
                } else {
                    "plain".to_string()
                };
                serde_json::json!({ "message": { "role": "assistant", "content": content } })
                    .to_string()
            };
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    url
}

struct Env {
    dir: tempfile::TempDir,
    config: PathBuf,
}

impl Env {
    fn new(base_url: &str, model: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.toml");
        std::fs::write(
            &config,
            format!(
                "[llm]\nbase_url = \"{base_url}\"\nmodel = \"{model}\"\nrequest_timeout_seconds = 10\n[memory]\nvault_path = \"{}\"\n",
                dir.path().join("vault").display()
            ),
        )
        .unwrap();
        Env { dir, config }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn db(&self) -> PathBuf {
        self.path("data/english-agent/english-agent.sqlite3")
    }

    fn run(&self, args: &[&str], stdin: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_english-agent"))
            .args(["--config", self.config.to_str().unwrap()])
            .args(args)
            .env_clear()
            .env("HOME", self.dir.path())
            .env("XDG_DATA_HOME", self.path("data"))
            .env("XDG_STATE_HOME", self.path("state"))
            .env("XDG_CONFIG_HOME", self.path("cfg"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    fn ok(&self, args: &[&str], stdin: &str) -> String {
        let out = self.run(args, stdin);
        assert!(
            out.status.success(),
            "{args:?} failed: {}{}",
            text(&out.stdout),
            text(&out.stderr)
        );
        text(&out.stdout)
    }

    fn fails(&self, args: &[&str], stdin: &str) -> String {
        let out = self.run(args, stdin);
        let all = format!("{}{}", text(&out.stdout), text(&out.stderr));
        assert!(!out.status.success(), "{args:?} should have failed: {all}");
        assert!(
            !all.contains("panicked"),
            "must fail cleanly, not panic: {all}"
        );
        all
    }

    /// Inserts a session with one structured exchange (what the TUI would have saved).
    fn seed_session(&self, started_at: i64) -> i64 {
        self.ok(&["session", "list"], ""); // creates the database and applies migrations
        let conn = rusqlite::Connection::open(self.db()).unwrap();
        conn.execute(
            "INSERT INTO sessions (started_at, tutor) VALUES (?1, 'writing')",
            [started_at],
        )
        .unwrap();
        let id = conn.last_insert_rowid();
        let turn = serde_json::json!({
            "reply": "Good start.", "follow_up": "Why?", "vocabulary": [], "structured": true,
            "corrections": [{"original": "I am agree", "corrected": "I agree", "category": "grammar", "explanation": "No 'am' with agree.", "severity": "high"}]
        })
        .to_string();
        conn.execute("INSERT INTO messages (session_id, role, content, tutor, created_at) VALUES (?1, 'user', 'I am agree with the plan', 'writing', ?2)", rusqlite::params![id, started_at]).unwrap();
        conn.execute(
            "INSERT INTO messages (session_id, role, content, tutor, created_at, structured) VALUES (?1, 'assistant', 'Good start. Why?', 'writing', ?2, ?3)",
            rusqlite::params![id, started_at + 1, turn],
        )
        .unwrap();
        id
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).to_string()
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn dir_has(dir: &Path, prefix: &str) -> bool {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .any(|e| e.file_name().to_string_lossy().starts_with(prefix))
        })
        .unwrap_or(false)
}

#[test]
fn doctor_and_models_work_against_a_healthy_server() {
    let env = Env::new(&mock_ollama(), "test-model:1");
    let out = env.ok(&["doctor"], "");
    assert!(
        out.contains("Ollama reachable") && out.contains("model available: test-model:1"),
        "{out}"
    );
    assert!(out.contains("database ok"), "{out}");
    assert_eq!(env.ok(&["models"], "").trim(), "test-model:1");
}

#[test]
fn doctor_fails_with_actionable_messages_when_ollama_is_down_or_model_missing() {
    let closed = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", l.local_addr().unwrap())
    };
    let down = Env::new(&closed, "test-model:1").fails(&["doctor"], "");
    assert!(
        down.contains("[FAIL]") && down.contains("Is Ollama running?"),
        "{down}"
    );

    let missing = Env::new(&mock_ollama(), "other:9").fails(&["doctor"], "");
    assert!(
        missing.contains("not installed") && missing.contains("test-model:1"),
        "{missing}"
    );
}

#[test]
fn invalid_config_and_missing_config_file_fail_cleanly() {
    let env = Env::new("http://127.0.0.1:1", "m");
    std::fs::write(&env.config, "[llm]\ntemperature = 9.0\n").unwrap();
    assert!(env.fails(&["doctor"], "").contains("llm.temperature"));
    let out = Command::new(env!("CARGO_BIN_EXE_english-agent"))
        .args(["--config", "/definitely/missing.toml", "doctor"])
        .output()
        .unwrap();
    assert!(!out.status.success() && text(&out.stderr).contains("config file not found"));
}

#[test]
fn config_init_never_overwrites_an_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("fresh/config.toml");
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_english-agent"))
            .args(["--config", target.to_str().unwrap(), "config", "init"])
            .output()
            .unwrap()
    };
    let first = run();
    assert!(first.status.success() && text(&first.stdout).contains("Created") && target.exists());
    std::fs::write(&target, "# mine\n").unwrap();
    let second = run();
    assert!(!second.status.success() && text(&second.stderr).contains("refusing to overwrite"));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "# mine\n");
}

#[test]
fn memory_exercises_progress_and_backup_flow_end_to_end() {
    let env = Env::new(&mock_ollama(), "test-model:1");
    let t0 = now() - 3_600;
    let (s1, s2) = (env.seed_session(t0), env.seed_session(t0 + 60));

    env.ok(&["memory", "init"], "");
    let proposal = env.ok(&["memory", "propose", &s1.to_string()], "");
    assert!(
        proposal.contains("create 04-Errors/Grammar-Errors/err-grammar-i-agree.md"),
        "{proposal}"
    );
    assert!(
        !env.path("vault/04-Errors/Grammar-Errors/err-grammar-i-agree.md")
            .exists(),
        "propose must not write"
    );

    // Without --yes and without a terminal, approval is refused and nothing is written.
    assert!(env
        .fails(&["memory", "apply", &s1.to_string()], "")
        .contains("approval needed"));
    assert!(!env
        .path("vault/04-Errors/Grammar-Errors/err-grammar-i-agree.md")
        .exists());

    env.ok(&["memory", "apply", &s1.to_string(), "--yes"], "");
    env.ok(&["memory", "apply", &s2.to_string(), "--yes"], "");
    assert!(
        env.ok(&["memory", "apply", &s2.to_string(), "--yes"], "")
            .contains("Nothing to apply"),
        "apply must be idempotent"
    );
    let note =
        std::fs::read_to_string(env.path("vault/04-Errors/Grammar-Errors/err-grammar-i-agree.md"))
            .unwrap();
    assert!(note.contains("occurrences: 2"), "{note}");
    assert!(env.ok(&["memory", "check"], "").contains("Vault OK"));
    assert!(env
        .ok(&["memory", "search", "agree"], "")
        .contains("err-grammar-i-agree.md"));

    let gen = env.ok(&["exercises", "generate"], "");
    assert!(
        gen.contains("1 error note(s)") && gen.contains("1 new exercise(s)"),
        "{gen}"
    );
    assert!(env
        .ok(&["exercises", "generate"], "")
        .contains("0 new exercise(s)"));
    let practice = env.ok(&["exercises", "practice"], "I agree\n");
    assert!(
        practice.contains("Correct.") && practice.contains("1/1 correct."),
        "{practice}"
    );
    assert!(env
        .ok(&["exercises", "practice"], "")
        .contains("Nothing is due"));
    let anki = env.path("cards.tsv");
    env.ok(
        &["exercises", "export-anki", "--out", anki.to_str().unwrap()],
        "",
    );
    assert!(std::fs::read_to_string(anki)
        .unwrap()
        .starts_with("#separator:tab\n#html:true\n#guid column:1"));

    assert!(env
        .ok(&["progress", "errors"], "")
        .contains("2x  err-grammar-i-agree"));
    let report = env.ok(&["progress", "report", "--save"], "");
    assert!(
        report.contains("Corrections: 2") && report.contains("[[err-grammar-i-agree]]"),
        "{report}"
    );
    assert!(dir_has(&env.path("vault/05-Progress/Weekly-Reports"), "20"));
    assert!(
        env.ok(&["memory", "check"], "").contains("Vault OK"),
        "saved reports must pass validation"
    );

    env.ok(&["backup"], "");
    assert!(dir_has(
        &env.path("data/english-agent/backups"),
        "english-agent-"
    ));
}

#[test]
fn assessment_round_trip_and_failure_without_ollama_stores_nothing() {
    let env = Env::new(&mock_ollama(), "test-model:1");
    let answer = "I am agree with the plan because it is simple.\n\n";
    let out = env.ok(
        &["assessment", "run", "--task", "architecture-opinion"],
        answer,
    );
    assert!(
        out.contains("Stored.") && out.contains("test-model:1") && out.contains("1 corrections"),
        "{out}"
    );
    assert!(env
        .ok(&["assessment", "history"], "")
        .contains("Architecture opinion"));
    assert!(env
        .fails(&["assessment", "run", "--task", "nope"], "x\n")
        .contains("unknown task"));

    let closed = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", l.local_addr().unwrap())
    };
    let down = Env::new(&closed, "test-model:1");
    assert!(down
        .fails(&["assessment", "run"], "Some answer here.\n\n")
        .contains("Is Ollama running?"));
    assert!(down
        .ok(&["assessment", "history"], "")
        .contains("No assessments yet"));
}

#[test]
fn corrupt_database_is_reported_without_panicking_or_damaging_other_data() {
    let env = Env::new(&mock_ollama(), "test-model:1");
    env.seed_session(now());
    env.ok(&["memory", "init"], "");
    std::fs::write(env.db(), b"this is not a sqlite database at all").unwrap();
    let msg = env.fails(&["session", "list"], "");
    assert!(msg.contains("error:"), "{msg}");
    assert!(
        env.ok(&["memory", "check"], "").contains("Vault OK"),
        "vault stays usable"
    );
    assert!(env.fails(&["doctor"], "").contains("database"));
}

#[test]
fn locked_database_times_out_with_an_error_instead_of_hanging() {
    let env = Env::new(&mock_ollama(), "test-model:1");
    env.seed_session(now());
    let conn = rusqlite::Connection::open(env.db()).unwrap();
    conn.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let started = std::time::Instant::now();
    let msg = env.fails(&["session", "list"], "");
    assert!(started.elapsed() < std::time::Duration::from_secs(30));
    assert!(msg.to_lowercase().contains("locked"), "{msg}");
    conn.execute_batch("ROLLBACK").unwrap();
    env.ok(&["session", "list"], "");
}

#[test]
fn vault_problems_are_actionable_and_init_never_touches_existing_content() {
    let env = Env::new(&mock_ollama(), "test-model:1");
    assert!(env.fails(&["memory", "check"], "").contains("memory init"));
    std::fs::create_dir_all(env.path("vault")).unwrap();
    std::fs::write(env.path("vault/precious.md"), "do not touch").unwrap();
    assert!(env.fails(&["memory", "init"], "").contains("not empty"));
    assert_eq!(
        std::fs::read_to_string(env.path("vault/precious.md")).unwrap(),
        "do not touch"
    );
    assert_eq!(std::fs::read_dir(env.path("vault")).unwrap().count(), 1);
}

#[test]
fn leftover_temp_files_from_an_interrupted_write_do_not_break_the_vault() {
    let env = Env::new(&mock_ollama(), "test-model:1");
    env.ok(&["memory", "init"], "");
    std::fs::write(
        env.path("vault/04-Errors/Grammar-Errors/.err-x.md.tmp-999"),
        "---\nid: [broken",
    )
    .unwrap();
    assert!(env.ok(&["memory", "check"], "").contains("Vault OK"));
}

#[test]
fn broken_notes_are_reported_by_check_with_a_failing_exit_code() {
    let env = Env::new(&mock_ollama(), "test-model:1");
    env.ok(&["memory", "init"], "");
    std::fs::write(
        env.path("vault/08-System/bad.md"),
        "---\nid: [oops\n---\nSee [[Nowhere]]",
    )
    .unwrap();
    let out = env.fails(&["memory", "check"], "");
    assert!(
        out.contains("bad.md") && out.contains("broken link [[Nowhere]]"),
        "{out}"
    );
}

/// A stand-in for the Python worker: answers every request line with a fixed reply.
fn fake_python(env: &Env, reply: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = env.path("fake-python");
    std::fs::write(
        &path,
        format!("#!/bin/sh\nwhile read line; do echo '{reply}'; done\n"),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn enable_audio(env: &Env, python: &Path) {
    let mut cfg = std::fs::read_to_string(&env.config).unwrap();
    cfg.push_str(&format!(
        "[audio]\nenabled = true\npython = \"{}\"\nrequest_timeout_seconds = 10\n",
        python.display()
    ));
    std::fs::write(&env.config, cfg).unwrap();
}

#[test]
fn audio_transcribe_prints_the_literal_transcript() {
    let env = Env::new(&mock_ollama(), "test-model:1");
    enable_audio(
        &env,
        &fake_python(
            &env,
            r#"{"ok":true,"text":"I am agree with you","duration":2.0}"#,
        ),
    );
    let wav = env.path("in.wav");
    std::fs::write(&wav, [0u8; 64]).unwrap();
    let out = env.ok(
        &["audio", "transcribe", "--file", wav.to_str().unwrap()],
        "",
    );
    assert_eq!(out.trim(), "I am agree with you");
    assert!(wav.exists(), "the user's own file is never deleted");
}

#[test]
fn audio_say_writes_a_wav_without_playing() {
    let env = Env::new(&mock_ollama(), "test-model:1");
    enable_audio(
        &env,
        &fake_python(&env, r#"{"ok":true,"path":"x","seconds":1.0}"#),
    );
    let target = env.path("out.wav");
    let out = env.ok(
        &[
            "audio",
            "say",
            "Hello there",
            "--out",
            target.to_str().unwrap(),
        ],
        "",
    );
    assert!(out.contains("Wrote"), "{out}");
}

#[test]
fn audio_worker_errors_reach_the_user_cleanly() {
    let env = Env::new(&mock_ollama(), "test-model:1");
    enable_audio(
        &env,
        &fake_python(
            &env,
            r#"{"ok":false,"error":"no_speech","message":"No speech was detected."}"#,
        ),
    );
    let wav = env.path("in.wav");
    std::fs::write(&wav, [0u8; 64]).unwrap();
    let msg = env.fails(
        &["audio", "transcribe", "--file", wav.to_str().unwrap()],
        "",
    );
    assert!(msg.contains("No speech was detected."), "{msg}");
}

#[test]
fn audio_without_installed_engines_points_to_install_and_doctor_fails() {
    let env = Env::new(&mock_ollama(), "test-model:1");
    enable_audio(&env, Path::new("/definitely/missing/python"));
    let msg = env.fails(
        &[
            "audio",
            "say",
            "hi",
            "--out",
            env.path("o.wav").to_str().unwrap(),
        ],
        "",
    );
    assert!(msg.contains("audio install"), "{msg}");
    let doctor = env.fails(&["doctor"], "");
    assert!(doctor.contains("[FAIL] speech python"), "{doctor}");
}

#[test]
fn doctor_skips_audio_when_it_is_disabled() {
    let env = Env::new(&mock_ollama(), "test-model:1");
    assert!(env.ok(&["doctor"], "").contains("[skip] audio disabled"));
}
