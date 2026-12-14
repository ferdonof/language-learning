//! Voice input and output.
//!
//! Recording and playback use the PipeWire command line tools (`pw-record`, `pw-play`) so no audio
//! library is linked and a device can be released simply by ending the process. The speech engines
//! (faster-whisper, Kokoro) live in a Python worker that talks JSON lines over stdio; see
//! `audio/worker.py` and docs/decisions/0002-audio-architecture.md.

use crate::config::{data_dir, AudioConfig};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

pub const WORKER_PY: &str = include_str!("../../../audio/worker.py");
pub const REQUIREMENTS: &str = include_str!("../../../audio/requirements.txt");

/// 16 kHz, mono, 16-bit PCM: what Whisper expects.
const BYTES_PER_SECOND: f64 = 32_000.0;
const WAV_HEADER: u64 = 44;
pub const MIN_RECORDING_SECONDS: f64 = 0.3;

pub struct AudioPaths {
    pub root: PathBuf,
}

impl AudioPaths {
    pub fn new() -> Self {
        Self {
            root: data_dir().join("audio"),
        }
    }
    pub fn venv(&self) -> PathBuf {
        self.root.join("venv")
    }
    pub fn models(&self) -> PathBuf {
        self.root.join("models")
    }
    /// Controlled directory for recordings and synthesized speech.
    pub fn tmp(&self) -> PathBuf {
        self.root.join("tmp")
    }
    pub fn worker_script(&self) -> PathBuf {
        self.root.join("worker.py")
    }
    pub fn python(&self, cfg: &AudioConfig) -> PathBuf {
        if cfg.python.is_empty() {
            self.venv().join("bin/python")
        } else {
            PathBuf::from(&cfg.python)
        }
    }

    /// A fresh path inside the temporary directory.
    pub fn tmp_file(&self, stem: &str) -> Result<PathBuf> {
        let dir = self.tmp();
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("cannot create {}", dir.display()))?;
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        Ok(dir.join(format!("{stem}-{nanos}.wav")))
    }

    /// Removes temporary audio older than `max_age`. Recordings are never kept on disk by default.
    pub fn prune_tmp(&self, max_age: Duration) -> usize {
        let Ok(rd) = std::fs::read_dir(self.tmp()) else {
            return 0;
        };
        let mut removed = 0;
        for e in rd.filter_map(|e| e.ok()) {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > max_age);
            if old && std::fs::remove_file(e.path()).is_ok() {
                removed += 1;
            }
        }
        removed
    }
}

impl Default for AudioPaths {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------- devices

/// Names from `pactl list short sources|sinks` (tab separated). Monitor sources are not microphones.
pub fn parse_device_names(output: &str, skip_monitors: bool) -> Vec<String> {
    output
        .lines()
        .filter_map(|l| l.split('\t').nth(1))
        .filter(|n| !(skip_monitors && n.ends_with(".monitor")))
        .map(str::to_string)
        .collect()
}

/// `(inputs, outputs)` known to the sound server.
pub fn list_devices() -> Result<(Vec<String>, Vec<String>)> {
    let run = |kind: &str| -> Result<String> {
        let out = Command::new("pactl")
            .args(["list", "short", kind])
            .output()
            .map_err(|e| tool_error("pactl", &e))?;
        if !out.status.success() {
            bail!(
                "pactl could not list {kind}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    };
    Ok((
        parse_device_names(&run("sources")?, true),
        parse_device_names(&run("sinks")?, false),
    ))
}

fn tool_error(tool: &str, e: &std::io::Error) -> anyhow::Error {
    if e.kind() == std::io::ErrorKind::NotFound {
        anyhow!("`{tool}` was not found. Install the PipeWire tools (pipewire, pipewire-pulse) and try again.")
    } else {
        anyhow!("cannot run `{tool}`: {e}")
    }
}

// -------------------------------------------------------------- recording

pub struct Recorder {
    child: Child,
    path: PathBuf,
}

#[derive(Debug)]
pub struct Recording {
    pub path: PathBuf,
    pub seconds: f64,
}

/// Duration of a 16 kHz mono 16-bit WAV from its size on disk (robust to an unfinalized header).
pub fn wav_seconds(path: &Path) -> f64 {
    std::fs::metadata(path).map_or(0.0, |m| {
        m.len().saturating_sub(WAV_HEADER) as f64 / BYTES_PER_SECOND
    })
}

impl Recorder {
    pub fn start(cfg: &AudioConfig, path: PathBuf) -> Result<Self> {
        let mut cmd = Command::new("pw-record");
        cmd.args(["--rate", "16000", "--channels", "1", "--format", "s16"]);
        if !cfg.input_device.is_empty() {
            cmd.args(["--target", &cfg.input_device]);
        }
        let mut child = cmd
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| tool_error("pw-record", &e))?;
        // A wrong device name or a missing sound server makes pw-record exit right away.
        std::thread::sleep(Duration::from_millis(250));
        if let Some(status) = child.try_wait()? {
            let mut msg = String::new();
            if let Some(mut e) = child.stderr.take() {
                let _ = e.read_to_string(&mut msg);
            }
            let _ = std::fs::remove_file(&path);
            bail!(
                "recording could not start ({status}): {}. Check `english-agent audio devices` and audio.input_device.",
                msg.trim()
            );
        }
        Ok(Self { child, path })
    }

    /// Ends the recording so the WAV header is finalized, then validates the file.
    pub fn stop(mut self) -> Result<Recording> {
        signal(&self.child, "INT");
        if !wait_for(&mut self.child, Duration::from_secs(3)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        let seconds = wav_seconds(&self.path);
        if seconds < MIN_RECORDING_SECONDS {
            let _ = std::fs::remove_file(&self.path);
            bail!("The recording is too short ({seconds:.1} s); nothing was captured.");
        }
        Ok(Recording {
            path: self.path.clone(),
            seconds,
        })
    }

    /// Throws the recording away.
    pub fn cancel(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn signal(child: &Child, sig: &str) {
    let _ = Command::new("kill")
        .arg(format!("-{sig}"))
        .arg(child.id().to_string())
        .status();
}

fn wait_for(child: &mut Child, limit: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

// --------------------------------------------------------------- playback

pub struct Player {
    child: Child,
}

impl Player {
    pub fn play(cfg: &AudioConfig, path: &Path) -> Result<Self> {
        let mut cmd = Command::new("pw-play");
        if !cfg.output_device.is_empty() {
            cmd.args(["--target", &cfg.output_device]);
        }
        let child = cmd
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| tool_error("pw-play", &e))?;
        Ok(Self { child })
    }

    /// True once playback ended on its own.
    pub fn finished(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }

    pub fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Blocks until playback ends.
    pub fn wait(mut self) {
        let _ = self.child.wait();
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

// ----------------------------------------------------------------- worker

/// The worker understood the request and answered with an error (the worker itself is healthy).
#[derive(Debug)]
pub struct ReplyError(pub String);

impl std::fmt::Display for ReplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ReplyError {}

pub struct Worker {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<std::io::Result<String>>,
    timeout: Duration,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transcript {
    pub text: String,
    pub seconds: f64,
}

impl Worker {
    pub fn spawn(mut cmd: Command, timeout: Duration) -> Result<Self> {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| anyhow!("cannot start the speech worker: {e}"))?;
        let stdin = child.stdin.take().context("worker stdin unavailable")?;
        let stdout = child.stdout.take().context("worker stdout unavailable")?;
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            stdin,
            lines,
            timeout,
        })
    }

    /// Starts the real worker, writing the embedded script next to the environment first.
    pub fn start(cfg: &AudioConfig, paths: &AudioPaths) -> Result<Self> {
        let python = paths.python(cfg);
        if !python.exists() {
            bail!(
                "The speech engines are not installed ({} is missing). Run `english-agent audio install`.",
                python.display()
            );
        }
        write_worker_script(paths)?;
        let mut cmd = Command::new(python);
        cmd.arg("-I")
            .arg(paths.worker_script())
            .args(["serve", "--models"])
            .arg(paths.models())
            .args(["--stt-model", &cfg.stt_model]);
        Self::spawn(cmd, Duration::from_secs(cfg.request_timeout_seconds))
    }

    /// One request, one reply. A timeout or a dead worker is an error and ends the worker.
    pub fn request(&mut self, req: &Value) -> Result<Value> {
        writeln!(self.stdin, "{req}")
            .and_then(|_| self.stdin.flush())
            .map_err(|_| anyhow!("the speech worker stopped unexpectedly"))?;
        let line = match self.lines.recv_timeout(self.timeout) {
            Ok(Ok(line)) => line,
            Ok(Err(e)) => bail!("cannot read the speech worker reply: {e}"),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let _ = self.child.kill();
                bail!(
                    "The speech worker did not answer within {} s (audio.request_timeout_seconds).",
                    self.timeout.as_secs()
                );
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                bail!("the speech worker stopped unexpectedly (is the engine installed? run `english-agent audio install`)")
            }
        };
        let reply: Value =
            serde_json::from_str(&line).context("the speech worker sent an invalid reply")?;
        if reply["ok"].as_bool() == Some(true) {
            Ok(reply)
        } else {
            Err(anyhow::Error::new(ReplyError(
                reply["message"]
                    .as_str()
                    .unwrap_or("the speech worker reported an error")
                    .to_string(),
            )))
        }
    }

    pub fn transcribe(&mut self, wav: &Path) -> Result<Transcript> {
        let reply = self.request(&json!({"op": "stt", "wav": wav, "language": "en"}))?;
        Ok(Transcript {
            text: reply["text"].as_str().unwrap_or_default().to_string(),
            seconds: reply["duration"].as_f64().unwrap_or(0.0),
        })
    }

    pub fn synthesize(&mut self, cfg: &AudioConfig, text: &str, out: &Path) -> Result<()> {
        self.request(&json!({
            "op": "tts", "text": text, "voice": cfg.tts_voice, "speed": cfg.tts_speed, "out": out
        }))
        .map(|_| ())
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Writes the embedded worker when missing or outdated, so upgrading the binary upgrades the worker.
pub fn write_worker_script(paths: &AudioPaths) -> Result<()> {
    let target = paths.worker_script();
    if std::fs::read_to_string(&target).is_ok_and(|s| s == WORKER_PY) {
        return Ok(());
    }
    std::fs::create_dir_all(&paths.root)?;
    std::fs::write(&target, WORKER_PY).with_context(|| format!("cannot write {}", target.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(body: &str) -> Command {
        let mut c = Command::new("sh");
        c.arg("-c").arg(body);
        c
    }

    const ECHO_OK: &str = r#"while read line; do echo '{"ok":true,"text":"hello world","duration":1.5,"path":"x"}'; done"#;

    #[test]
    fn parses_pactl_names_and_hides_monitors() {
        let out = "60\tspeaker.monitor\tPipeWire\ts16le 2ch 48000Hz\tSUSPENDED\n64\tmic1\tPipeWire\ts16le 2ch 48000Hz\tIDLE\n";
        assert_eq!(parse_device_names(out, true), vec!["mic1"]);
        assert_eq!(
            parse_device_names(out, false),
            vec!["speaker.monitor", "mic1"]
        );
        assert!(parse_device_names("", true).is_empty());
    }

    #[test]
    fn wav_duration_comes_from_file_size() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.wav");
        std::fs::write(&p, vec![0u8; 44 + 32_000]).unwrap();
        assert!((wav_seconds(&p) - 1.0).abs() < 1e-9);
        assert_eq!(wav_seconds(&dir.path().join("missing.wav")), 0.0);
    }

    #[test]
    fn worker_round_trip_returns_transcript() {
        let mut w = Worker::spawn(script(ECHO_OK), Duration::from_secs(5)).unwrap();
        let t = w.transcribe(Path::new("a.wav")).unwrap();
        assert_eq!(
            t,
            Transcript {
                text: "hello world".into(),
                seconds: 1.5
            }
        );
        assert!(w
            .synthesize(&AudioConfig::default(), "hi", Path::new("o.wav"))
            .is_ok());
    }

    #[test]
    fn worker_error_replies_surface_their_message() {
        let body = r#"while read line; do echo '{"ok":false,"error":"no_speech","message":"No speech was detected."}'; done"#;
        let mut w = Worker::spawn(script(body), Duration::from_secs(5)).unwrap();
        let err = w.transcribe(Path::new("a.wav")).unwrap_err();
        assert_eq!(err.to_string(), "No speech was detected.");
    }

    #[test]
    fn silent_worker_times_out_and_is_killed() {
        let mut w = Worker::spawn(script("sleep 30"), Duration::from_millis(300)).unwrap();
        let start = Instant::now();
        let err = w.request(&json!({"op": "ping"})).unwrap_err();
        assert!(err.to_string().contains("did not answer"), "{err}");
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn dead_worker_and_garbage_replies_are_errors_not_panics() {
        let mut dead = Worker::spawn(script("exit 0"), Duration::from_secs(5)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(dead.request(&json!({"op": "ping"})).is_err());
        let mut junk = Worker::spawn(
            script(r#"while read l; do echo garbage; done"#),
            Duration::from_secs(5),
        )
        .unwrap();
        assert!(junk
            .request(&json!({"op": "ping"}))
            .unwrap_err()
            .to_string()
            .contains("invalid reply"));
    }

    #[test]
    fn missing_engines_point_to_the_install_command() {
        let cfg = AudioConfig {
            python: "/definitely/missing/python".into(),
            ..AudioConfig::default()
        };
        let err = Worker::start(&cfg, &AudioPaths::new()).err().unwrap();
        assert!(err.to_string().contains("audio install"), "{err}");
    }

    #[test]
    fn prune_tmp_removes_only_old_files() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AudioPaths {
            root: dir.path().to_path_buf(),
        };
        let f = paths.tmp_file("rec").unwrap();
        std::fs::write(&f, b"x").unwrap();
        assert_eq!(paths.prune_tmp(Duration::from_secs(3600)), 0);
        assert!(f.exists());
        assert_eq!(paths.prune_tmp(Duration::ZERO), 1);
        assert!(!f.exists());
    }
}
