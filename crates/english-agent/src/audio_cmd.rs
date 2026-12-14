//! `english-agent audio ...` commands and the audio section of `doctor`.

use crate::audio::{self, AudioPaths, Recorder, Worker};
use crate::config::{AudioConfig, Config};
use anyhow::{bail, Context, Result};
use serde_json::json;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

pub fn devices(cfg: &Config) -> Result<()> {
    let (inputs, outputs) = audio::list_devices()?;
    let mark = |name: &str, chosen: &str| {
        if name == chosen {
            " (configured)"
        } else {
            ""
        }
    };
    println!("Inputs (audio.input_device):");
    for n in &inputs {
        println!("  {n}{}", mark(n, &cfg.audio.input_device));
    }
    println!("Outputs (audio.output_device):");
    for n in &outputs {
        println!("  {n}{}", mark(n, &cfg.audio.output_device));
    }
    println!("An empty value in the config uses the system default.");
    Ok(())
}

fn on_path(tool: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(tool).is_file()))
}

/// Creates the speech environment and downloads the models (about 1 GB). Safe to run again.
pub fn install(cfg: &Config) -> Result<()> {
    let paths = AudioPaths::new();
    if !on_path("uv") {
        bail!("`uv` is required to create the Python 3.13 environment. Install it (https://docs.astral.sh/uv/) and run this again.");
    }
    println!(
        "Installing the speech engines in {}\n  faster-whisper (transcription) and Kokoro (voice), pinned in audio/requirements.txt.\n  Downloads about 1 GB: Python packages, Kokoro model (Apache-2.0) and Whisper {}.\n",
        paths.root.display(),
        cfg.audio.stt_model
    );
    std::fs::create_dir_all(&paths.root)?;
    let python = paths.python(&AudioConfig::default());
    if !python.exists() {
        run(Command::new("uv")
            .args(["venv", "--python", "3.13"])
            .arg(paths.venv()))?;
    }
    let reqs = paths.root.join("requirements.txt");
    std::fs::write(&reqs, audio::REQUIREMENTS)?;
    run(Command::new("uv")
        .args(["pip", "install", "--python"])
        .arg(&python)
        .arg("-r")
        .arg(&reqs))?;
    audio::write_worker_script(&paths)?;
    run(Command::new(&python)
        .arg("-I")
        .arg(paths.worker_script())
        .arg("fetch-models")
        .arg("--models")
        .arg(paths.models())
        .args(["--stt-model", &cfg.audio.stt_model]))?;
    println!("\nDone. Set `enabled = true` under [audio] in your config, then run `english-agent doctor`.");
    Ok(())
}

fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd
        .status()
        .with_context(|| format!("cannot run {:?}", cmd.get_program()))?;
    if !status.success() {
        bail!("{:?} failed ({status})", cmd.get_program());
    }
    Ok(())
}

/// Transcribes `file`, or records from the microphone until Enter is pressed. Prints the literal text.
pub fn transcribe(cfg: &Config, file: Option<PathBuf>) -> Result<()> {
    let paths = AudioPaths::new();
    paths.prune_tmp(Duration::from_secs(86_400));
    let (wav, temporary) = match file {
        Some(f) => (f, false),
        None => (record_until_enter(cfg, &paths)?, true),
    };
    let mut worker = Worker::start(&cfg.audio, &paths)?;
    let result = worker.transcribe(&wav);
    if temporary {
        let _ = std::fs::remove_file(&wav);
    }
    println!("{}", result?.text);
    Ok(())
}

fn record_until_enter(cfg: &Config, paths: &AudioPaths) -> Result<PathBuf> {
    let recorder = Recorder::start(&cfg.audio, paths.tmp_file("cli")?)?;
    eprintln!(
        "Recording... press Enter to stop (it stops by itself after {} s).",
        cfg.audio.max_record_seconds
    );
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(std::io::stdin().lock().lines().next());
    });
    let _ = rx.recv_timeout(Duration::from_secs(cfg.audio.max_record_seconds));
    let recording = recorder.stop()?;
    eprintln!("Captured {:.1} s.", recording.seconds);
    Ok(recording.path)
}

/// Speaks `text`, or writes the WAV to `out` without playing it.
pub fn say(cfg: &Config, text: &str, out: Option<&Path>) -> Result<()> {
    let paths = AudioPaths::new();
    paths.prune_tmp(Duration::from_secs(86_400));
    let target = match out {
        Some(p) => p.to_path_buf(),
        None => paths.tmp_file("say")?,
    };
    let mut worker = Worker::start(&cfg.audio, &paths)?;
    let spoken = worker.synthesize(&cfg.audio, text, &target);
    drop(worker);
    let result = spoken.and_then(|_| match out {
        Some(p) => {
            println!("Wrote {}", p.display());
            Ok(())
        }
        None => audio::Player::play(&cfg.audio, &target).map(|p| p.wait()),
    });
    if out.is_none() {
        let _ = std::fs::remove_file(&target);
    }
    result
}

/// Lines for `doctor`: `Some(pass)` is a check, `None` is informational.
pub fn doctor_checks(cfg: &Config) -> Vec<(Option<bool>, String)> {
    let a = &cfg.audio;
    if !a.enabled {
        return vec![(
            None,
            "audio disabled (audio.enabled = false; see `english-agent audio install`)".into(),
        )];
    }
    let paths = AudioPaths::new();
    let mut out = Vec::new();
    for tool in ["pw-record", "pw-play", "pactl"] {
        out.push((Some(on_path(tool)), format!("audio tool: {tool}")));
    }
    let python = paths.python(a);
    out.push((
        Some(python.exists()),
        format!("speech python: {}", python.display()),
    ));
    let models = paths.models();
    let have = models.join("kokoro-v1.0.onnx").exists() && models.join("whisper").exists();
    out.push((
        Some(have),
        format!(
            "speech models: {}{}",
            models.display(),
            if have {
                ""
            } else {
                " (run `english-agent audio install`)"
            }
        ),
    ));
    match audio::list_devices() {
        Ok((ins, outs)) => {
            for (kind, wanted, known) in [
                ("input", &a.input_device, &ins),
                ("output", &a.output_device, &outs),
            ] {
                if wanted.is_empty() {
                    out.push((
                        Some(!known.is_empty()),
                        format!("{kind} device: system default ({} available)", known.len()),
                    ));
                } else {
                    out.push((
                        Some(known.contains(wanted)),
                        format!("{kind} device: {wanted}"),
                    ));
                }
            }
        }
        Err(e) => out.push((Some(false), format!("audio devices: {e:#}"))),
    }
    if python.exists() && have {
        let ping = Worker::start(a, &paths).and_then(|mut w| w.request(&json!({"op": "ping"})));
        out.push((
            Some(ping.is_ok()),
            match ping {
                Ok(_) => format!(
                    "speech worker answers (whisper {}, voice {})",
                    a.stt_model, a.tts_voice
                ),
                Err(e) => format!("speech worker: {e:#}"),
            },
        ));
    }
    out
}
