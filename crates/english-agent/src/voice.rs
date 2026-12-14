//! Runtime of the voice features inside the TUI: recording, transcription and read-aloud run on
//! their own threads and report back through `AudioEvent`, so the interface never blocks.

use crate::audio::{AudioPaths, Player, Recorder, ReplyError, Worker};
use crate::config::AudioConfig;
use anyhow::Result;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug)]
pub enum AudioEvent {
    Transcribed {
        id: u64,
        result: Result<String, String>,
    },
    /// The maximum recording duration elapsed.
    RecordingLimit {
        id: u64,
    },
    RecordingFailed {
        id: u64,
        message: String,
    },
    SpeechFinished {
        id: u64,
        result: Result<(), String>,
    },
}

type Notify = Arc<dyn Fn(AudioEvent) + Send + Sync>;
type SharedWorker = Arc<Mutex<Option<Worker>>>;

pub struct VoiceRuntime {
    cfg: AudioConfig,
    paths: AudioPaths,
    notify: Notify,
    worker: SharedWorker,
    recorder: Option<Recorder>,
    /// Id of the speech that may keep playing; 0 means none (any running speech stops itself).
    speech: Arc<AtomicU64>,
}

impl VoiceRuntime {
    pub fn new(cfg: AudioConfig, notify: Notify) -> Self {
        let paths = AudioPaths::new();
        paths.prune_tmp(Duration::from_secs(86_400));
        Self {
            cfg,
            paths,
            notify,
            worker: Arc::new(Mutex::new(None)),
            recorder: None,
            speech: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Whether the engines are installed; the TUI turns voice off otherwise.
    pub fn engines_installed(&self) -> bool {
        self.paths.python(&self.cfg).exists()
    }

    pub fn start_recording(&mut self, id: u64) {
        self.stop_speaking(); // the microphone must not hear the tutor
        match self
            .paths
            .tmp_file("rec")
            .and_then(|path| Recorder::start(&self.cfg, path))
        {
            Ok(recorder) => {
                self.recorder = Some(recorder);
                let (notify, limit) = (self.notify.clone(), self.cfg.max_record_seconds);
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(limit));
                    notify(AudioEvent::RecordingLimit { id });
                });
            }
            Err(e) => (self.notify)(AudioEvent::RecordingFailed {
                id,
                message: format!("{e:#}"),
            }),
        }
    }

    pub fn stop_recording(&mut self, id: u64) {
        let Some(recorder) = self.recorder.take() else {
            (self.notify)(AudioEvent::Transcribed {
                id,
                result: Err("There is no recording to transcribe.".into()),
            });
            return;
        };
        let recording = match recorder.stop() {
            Ok(r) => r,
            Err(e) => {
                (self.notify)(AudioEvent::Transcribed {
                    id,
                    result: Err(format!("{e:#}")),
                });
                return;
            }
        };
        let (worker, cfg, paths, notify) = (
            self.worker.clone(),
            self.cfg.clone(),
            AudioPaths::new(),
            self.notify.clone(),
        );
        std::thread::spawn(move || {
            let result = with_worker(&worker, &cfg, &paths, |w| w.transcribe(&recording.path))
                .map(|t| t.text)
                .map_err(|e| format!("{e:#}"));
            let _ = std::fs::remove_file(&recording.path);
            notify(AudioEvent::Transcribed { id, result });
        });
    }

    pub fn cancel_recording(&mut self) {
        if let Some(recorder) = self.recorder.take() {
            recorder.cancel();
        }
    }

    pub fn speak(&mut self, id: u64, text: String) {
        self.speech.store(id, Ordering::SeqCst);
        let (worker, cfg, paths, notify, speech) = (
            self.worker.clone(),
            self.cfg.clone(),
            AudioPaths::new(),
            self.notify.clone(),
            self.speech.clone(),
        );
        std::thread::spawn(move || {
            let alive = || speech.load(Ordering::SeqCst) == id;
            let run = || -> Result<()> {
                let out = paths.tmp_file("speech")?;
                let made = with_worker(&worker, &cfg, &paths, |w| w.synthesize(&cfg, &text, &out));
                let result = made.and_then(|_| {
                    if !alive() {
                        return Ok(());
                    }
                    let mut player = Player::play(&cfg, &out)?;
                    while !player.finished() {
                        if !alive() {
                            player.stop();
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Ok(())
                });
                let _ = std::fs::remove_file(&out);
                result
            };
            let result = run().map_err(|e| format!("{e:#}"));
            if alive() {
                notify(AudioEvent::SpeechFinished { id, result });
            }
        });
    }

    pub fn stop_speaking(&mut self) {
        self.speech.store(0, Ordering::SeqCst);
    }

    /// Releases the microphone and silences the speaker before the program exits.
    pub fn shutdown(&mut self) {
        self.cancel_recording();
        self.stop_speaking();
        std::thread::sleep(Duration::from_millis(150)); // lets the playback thread kill its player
    }
}

/// Runs `f` with the shared worker, starting it on first use. A transport failure (timeout, crash)
/// discards the worker so the next call starts a fresh one; an error reply keeps it.
fn with_worker<T>(
    shared: &SharedWorker,
    cfg: &AudioConfig,
    paths: &AudioPaths,
    f: impl FnOnce(&mut Worker) -> Result<T>,
) -> Result<T> {
    let mut guard = shared.lock().unwrap_or_else(|p| p.into_inner());
    if guard.is_none() {
        *guard = Some(Worker::start(cfg, paths)?);
    }
    let result = f(guard.as_mut().expect("worker was just started"));
    if let Err(e) = &result {
        if e.downcast_ref::<ReplyError>().is_none() {
            *guard = None;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Worker;
    use serde_json::json;
    use std::process::Command;

    fn shared(body: &str, timeout_ms: u64) -> SharedWorker {
        let mut c = Command::new("sh");
        c.arg("-c").arg(body);
        Arc::new(Mutex::new(Some(
            Worker::spawn(c, Duration::from_millis(timeout_ms)).unwrap(),
        )))
    }

    #[test]
    fn an_error_reply_keeps_the_worker_but_a_timeout_discards_it() {
        let cfg = AudioConfig::default();
        let paths = AudioPaths::new();
        let healthy = shared(
            r#"while read l; do echo '{"ok":false,"error":"no_speech","message":"No speech was detected."}'; done"#,
            3000,
        );
        let err = with_worker(&healthy, &cfg, &paths, |w| {
            w.request(&json!({"op": "ping"}))
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "No speech was detected.");
        assert!(healthy.lock().unwrap().is_some());

        let hung = shared("sleep 30", 200);
        assert!(with_worker(&hung, &cfg, &paths, |w| w.request(&json!({"op": "ping"}))).is_err());
        assert!(
            hung.lock().unwrap().is_none(),
            "a hung worker must be replaced"
        );
    }
}
