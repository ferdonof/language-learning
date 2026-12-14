mod app;
mod assessment;
mod audio;
mod audio_cmd;
mod config;
mod doctor;
mod exercises;
mod input;
mod learn_cmd;
mod maintenance;
mod memory;
mod memory_cmd;
mod ollama;
mod progress;
mod prompts;
mod stats;
mod store;
mod tutor;
mod ui;
mod vault;
mod voice;

use anyhow::{Context, Result};
use app::{App, Command};
use clap::{Parser, Subcommand};
use config::Config;
use domain::{ChatMessage, CorrectionMode, LlmProvider, Role, TutorMode};
use ollama::OllamaClient;
use ratatui::crossterm::event::{
    self, Event, KeyEventKind, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::execute;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;
use std::sync::Arc;
use store::Store;
use tutor::TutorTurn;

#[derive(Parser)]
#[command(version, about = "Local English tutor in your terminal")]
struct Cli {
    /// Path to the configuration file (default: $XDG_CONFIG_HOME/english-agent/config.toml)
    #[arg(long, global = true, env = "ENGLISH_AGENT_CONFIG")]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Check configuration and the Ollama connection without starting the TUI
    Doctor,
    /// List the models installed in Ollama
    Models,
    /// Browse saved sessions
    Session {
        #[command(subcommand)]
        action: SessionCmd,
    },
    /// Snapshot the database and prune old backups and logs (see the `[backup]` config)
    Backup,
    /// Practice queue generated from your recurring errors
    Exercises {
        #[command(subcommand)]
        action: ExercisesCmd,
    },
    /// Error and progress reports computed from your sessions
    Progress {
        #[command(subcommand)]
        action: ProgressCmd,
    },
    /// Comparable writing assessments
    Assessment {
        #[command(subcommand)]
        action: AssessmentCmd,
    },
    /// Voice input and output (transcription and speech)
    Audio {
        #[command(subcommand)]
        action: AudioCmd,
    },
    /// Long-term memory in an Obsidian vault
    Memory {
        #[command(subcommand)]
        action: MemoryCmd,
    },
    /// Manage the configuration file
    Config {
        #[command(subcommand)]
        action: ConfigCmd,
    },
}

#[derive(Subcommand)]
enum AudioCmd {
    /// List microphones and outputs known to the sound server
    Devices,
    /// Create the speech environment and download the models (about 1 GB)
    Install,
    /// Transcribe a WAV file, or record from the microphone until Enter is pressed
    Transcribe {
        /// Audio file to transcribe instead of recording
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Speak a text with the configured voice
    Say {
        text: String,
        /// Write a WAV file instead of playing the audio
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum ExercisesCmd {
    /// Create exercises from error notes in the vault (existing ones are kept)
    Generate {
        /// Minimum occurrences of an error to practise it
        #[arg(long, default_value_t = 2)]
        min: u64,
    },
    /// List the queue with its schedule
    List,
    /// Answer the exercises that are due (spaced repetition)
    Practice {
        #[arg(long, default_value_t = 10)]
        limit: i64,
    },
    /// Export all exercises as an Anki text file
    ExportAnki {
        /// Output file; prints to stdout when omitted
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum ProgressCmd {
    /// Recurring errors with their occurrence counts
    Errors {
        #[arg(long, default_value_t = 2)]
        min: u64,
    },
    /// Report for the last 7 days (or 30 with --monthly) compared with the period before
    Report {
        #[arg(long)]
        monthly: bool,
        /// Also write the report into the vault (05-Progress)
        #[arg(long)]
        save: bool,
    },
}

#[derive(Subcommand)]
enum AssessmentCmd {
    /// Take a fixed writing task, reviewed in strict mode without memory
    Run {
        #[arg(long)]
        task: Option<String>,
    },
    /// Show results per task over time
    History,
}

#[derive(Subcommand)]
enum MemoryCmd {
    /// Create the vault structure in a new or empty folder (`memory.vault_path`)
    Init {
        /// Also run `git init` and make the first commit inside the vault
        #[arg(long)]
        git: bool,
    },
    /// Validate YAML, ids and links of every note (non-zero exit on problems)
    Check,
    /// Text search across notes; a line matches when it has every word
    Search { query: Vec<String> },
    /// Show the vault changes a saved session would make (writes nothing)
    Propose { session_id: i64 },
    /// Apply a session's memory changes after approval
    Apply {
        session_id: i64,
        /// Skip the interactive confirmation
        #[arg(long)]
        yes: bool,
        /// Commit the result in the vault's Git repository
        #[arg(long)]
        commit: bool,
    },
}

#[derive(Subcommand)]
enum SessionCmd {
    /// List saved sessions, newest first
    List,
    /// Print a saved session
    Show { id: i64 },
}

#[derive(Subcommand)]
enum ConfigCmd {
    /// Write the default configuration file (never overwrites)
    Init,
}

enum AppEvent {
    Terminal(Event),
    Audio(voice::AudioEvent),
    /// Redraws the recording timer.
    Tick,
    Reply {
        request_id: u64,
        result: Result<TutorTurn, String>,
    },
}

fn main() -> ExitCode {
    match run_cli() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run_cli() -> Result<ExitCode> {
    let cli = Cli::parse();
    if let Some(Cmd::Config {
        action: ConfigCmd::Init,
    }) = &cli.command
    {
        let path = cli
            .config
            .clone()
            .unwrap_or_else(config::default_config_path);
        config::init(&path)?;
        println!("Created {}", path.display());
        return Ok(ExitCode::SUCCESS);
    }

    let (cfg, cfg_path) = Config::load(cli.config.as_deref())?;
    let runtime = tokio::runtime::Runtime::new().context("cannot start async runtime")?;

    match cli.command {
        Some(Cmd::Doctor) => {
            let ok = runtime.block_on(doctor::run(&cfg, cfg_path.as_deref()));
            Ok(if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        Some(Cmd::Models) => {
            let client = OllamaClient::new(&cfg.llm)?;
            for m in runtime.block_on(client.list_models())? {
                println!("{m}");
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Cmd::Backup) => learn_cmd::backup(&cfg).map(|_| ExitCode::SUCCESS),
        Some(Cmd::Exercises { action }) => match action {
            ExercisesCmd::Generate { min } => learn_cmd::exercises_generate(&cfg, min),
            ExercisesCmd::List => learn_cmd::exercises_list(&cfg),
            ExercisesCmd::Practice { limit } => learn_cmd::exercises_practice(&cfg, limit),
            ExercisesCmd::ExportAnki { out } => learn_cmd::exercises_export(&cfg, out.as_deref()),
        }
        .map(|_| ExitCode::SUCCESS),
        Some(Cmd::Progress { action }) => match action {
            ProgressCmd::Errors { min } => learn_cmd::progress_errors(&cfg, min),
            ProgressCmd::Report { monthly, save } => {
                learn_cmd::progress_report(&cfg, monthly, save)
            }
        }
        .map(|_| ExitCode::SUCCESS),
        Some(Cmd::Assessment { action }) => match action {
            AssessmentCmd::Run { task } => {
                learn_cmd::assessment_run(&cfg, &runtime, task.as_deref())
            }
            AssessmentCmd::History => learn_cmd::assessment_history(&cfg),
        }
        .map(|_| ExitCode::SUCCESS),
        Some(Cmd::Audio { action }) => match action {
            AudioCmd::Devices => audio_cmd::devices(&cfg),
            AudioCmd::Install => audio_cmd::install(&cfg),
            AudioCmd::Transcribe { file } => audio_cmd::transcribe(&cfg, file),
            AudioCmd::Say { text, out } => audio_cmd::say(&cfg, &text, out.as_deref()),
        }
        .map(|_| ExitCode::SUCCESS),
        Some(Cmd::Memory { action }) => match action {
            MemoryCmd::Init { git } => memory_cmd::init(&cfg, git).map(|_| ExitCode::SUCCESS),
            MemoryCmd::Check => memory_cmd::check(&cfg).map(|ok| {
                if ok {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }),
            MemoryCmd::Search { query } => {
                memory_cmd::search(&cfg, &query.join(" ")).map(|_| ExitCode::SUCCESS)
            }
            MemoryCmd::Propose { session_id } => {
                memory_cmd::propose(&cfg, session_id).map(|_| ExitCode::SUCCESS)
            }
            MemoryCmd::Apply {
                session_id,
                yes,
                commit,
            } => memory_cmd::apply(&cfg, session_id, yes, commit).map(|_| ExitCode::SUCCESS),
        },
        Some(Cmd::Session { action }) => {
            let store = Store::open(&cfg.database_path())?;
            match action {
                SessionCmd::List => {
                    for s in store.list_sessions()? {
                        println!(
                            "#{}  {}  {}  {} messages",
                            s.id,
                            store::format_utc(s.started_at),
                            s.tutor,
                            s.message_count
                        );
                    }
                }
                SessionCmd::Show { id } => {
                    let Some(messages) = store.session_messages(id)? else {
                        anyhow::bail!("session #{id} not found (see `english-agent session list`)");
                    };
                    for m in messages {
                        let who = if m.role == Role::User { "You" } else { "Tutor" };
                        let body = m
                            .structured
                            .as_deref()
                            .and_then(|j| serde_json::from_str::<TutorTurn>(j).ok())
                            .map(|t| t.to_plain_text())
                            .unwrap_or(m.content);
                        let spoken = match m.transcript.as_deref() {
                            Some(t) if t != body => {
                                format!("\n  (spoken, as transcribed: \"{t}\")")
                            }
                            Some(_) => "\n  (spoken)".to_string(),
                            None => String::new(),
                        };
                        println!(
                            "[{}] {who} ({})\n{body}{spoken}\n",
                            store::format_utc(m.created_at),
                            m.tutor
                        );
                    }
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Cmd::Config { .. }) => unreachable!("handled above"),
        None => {
            let _log_guard = init_tracing(cfg.backup.log_days);
            let client: Arc<dyn LlmProvider> = Arc::new(OllamaClient::new(&cfg.llm)?);
            let store = match Store::open(&cfg.database_path()) {
                Ok(s) => Some(s),
                Err(e) => {
                    tracing::error!(error = %format!("{e:#}"), "session persistence disabled");
                    eprintln!("warning: sessions will not be saved: {e:#}");
                    None
                }
            };
            let memory = cfg.vault_path().and_then(|p| match vault::Vault::open(&p) {
                Ok(v) => v.learner_context(2000),
                Err(e) => {
                    tracing::info!(error = %format!("{e:#}"), "memory disabled");
                    None
                }
            });
            let saved = run_tui(
                runtime.handle(),
                TuiContext {
                    client,
                    store,
                    correction: cfg.correction_mode(),
                    memory,
                    audio: cfg.audio.enabled.then(|| cfg.audio.clone()),
                },
            )?;
            if let (Some(id), Some(_)) = (saved, cfg.vault_path()) {
                println!("Session #{id} saved. Review memory changes with: english-agent memory propose {id}");
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// Logs go to a file under the XDG state dir so they never corrupt the TUI.
fn init_tracing(log_days: i64) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    let dir = config::state_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!(
            "warning: logging disabled, cannot create {}: {e}",
            dir.display()
        );
        return None;
    }
    maintenance::prune_logs(&dir, log_days, store::now_unix());
    let (writer, guard) =
        tracing_appender::non_blocking(tracing_appender::rolling::daily(dir, "english-agent.log"));
    tracing_subscriber::fmt()
        .with_writer(writer)
        .with_ansi(false)
        .init();
    Some(guard)
}

/// Everything the TUI event loop needs besides the terminal and the channels.
struct TuiContext {
    client: Arc<dyn LlmProvider>,
    store: Option<Store>,
    correction: CorrectionMode,
    /// Compact learner context read from the vault at startup.
    memory: Option<String>,
    /// Voice settings when `audio.enabled`.
    audio: Option<config::AudioConfig>,
}

/// Runs the TUI and returns the id of the session saved during it, if any.
fn run_tui(rt: &tokio::runtime::Handle, ctx: TuiContext) -> Result<Option<i64>> {
    // `ratatui::init` enables raw mode + alternate screen and installs a
    // panic hook that restores the terminal.
    let mut terminal = ratatui::init();
    // Key releases make the push-to-talk key work; without the kitty protocol the keys only toggle.
    // The keyboard mode is only touched when voice is on.
    let ptt = ctx.audio.as_ref().map(|a| a.push_to_talk_key);
    let release_events = ptt.is_some_and(|key| {
        let mut flags = KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
            | KeyboardEnhancementFlags::REPORT_EVENT_TYPES;
        if key == config::PushToTalkKey::RightCtrl {
            // Modifier keys on their own are only reported in this mode.
            flags |= KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES;
        }
        ratatui::crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false)
            && execute!(std::io::stdout(), PushKeyboardEnhancementFlags(flags)).is_ok()
    });
    let (tx, rx) = mpsc::channel::<AppEvent>();
    let term_tx = tx.clone();
    // Blocking terminal reads live on their own thread so replies can wake the UI.
    std::thread::spawn(move || {
        while let Ok(ev) = event::read() {
            if term_tx.send(AppEvent::Terminal(ev)).is_err() {
                break;
            }
        }
    });

    let tick_tx = tx.clone();
    std::thread::spawn(move || {
        while tick_tx.send(AppEvent::Tick).is_ok() {
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    });

    let result = event_loop(&mut terminal, rt, ctx, release_events, tx, rx);
    if release_events {
        let _ = execute!(std::io::stdout(), PopKeyboardEnhancementFlags);
    }
    ratatui::restore();
    result
}

fn event_loop(
    terminal: &mut ratatui::DefaultTerminal,
    rt: &tokio::runtime::Handle,
    ctx: TuiContext,
    release_events: bool,
    tx: mpsc::Sender<AppEvent>,
    rx: mpsc::Receiver<AppEvent>,
) -> Result<Option<i64>> {
    let TuiContext {
        client,
        mut store,
        correction,
        memory,
        audio,
    } = ctx;
    // Start on the first menu option, unless the terminal is too narrow to show the menu.
    let menu_visible = ratatui::crossterm::terminal::size().is_ok_and(|(w, _)| w >= 70);
    let mut app = App {
        focus: if menu_visible {
            app::Focus::Modes
        } else {
            app::Focus::Input
        },
        release_events,
        voice_mode: audio.as_ref().map(|a| a.voice_mode).unwrap_or_default(),
        push_to_talk_key: audio
            .as_ref()
            .map(|a| a.push_to_talk_key)
            .unwrap_or_default(),
        ..App::default()
    };
    let speak_replies = audio.as_ref().is_some_and(|a| a.speak_replies);
    let mut voice = audio.map(|cfg| {
        let events = tx.clone();
        voice::VoiceRuntime::new(
            cfg,
            Arc::new(move |e| {
                let _ = events.send(AppEvent::Audio(e));
            }),
        )
    });
    match &voice {
        Some(v) if v.engines_installed() => app.audio_enabled = true,
        Some(_) => {
            app.notice = Some(
                "Voice is enabled but the engines are missing. Run `english-agent audio install`."
                    .into(),
            )
        }
        None => {}
    }
    let mut in_flight: Option<tokio::task::JoinHandle<()>> = None;
    let mut session_id: Option<i64> = None;
    let mut sent: Option<(u64, TutorMode, ChatMessage, Option<String>)> = None;
    while !app.should_quit {
        terminal.draw(|f| ui::render(f, &app))?;
        let Ok(ev) = rx.recv() else { break };
        let command = match ev {
            AppEvent::Terminal(Event::Key(key)) if key.kind == KeyEventKind::Press => {
                app.on_key(key)
            }
            AppEvent::Terminal(Event::Key(key)) if key.kind == KeyEventKind::Release => {
                app.on_key_release(key)
            }
            AppEvent::Terminal(_) => None, // resize and others: redraw on next iteration
            AppEvent::Tick => None,
            AppEvent::Audio(ev) => match ev {
                voice::AudioEvent::Transcribed { id, result } => app.on_transcript(id, result),
                voice::AudioEvent::RecordingLimit { id } => app.on_recording_limit(id),
                voice::AudioEvent::RecordingFailed { id, message } => {
                    app.on_recording_failed(id, &message);
                    None
                }
                voice::AudioEvent::SpeechFinished { id, result } => {
                    app.on_speech_finished(id, result);
                    None
                }
            },
            AppEvent::Reply { request_id, result } => {
                let turn = result.as_ref().ok().cloned();
                let was_pending = app.pending;
                let reply_ok = turn.is_some() && was_pending;
                app.on_reply(request_id, result);
                if let (Some(turn), true, Some((id, mode, user_msg, transcript))) =
                    (turn, was_pending, sent.take())
                {
                    if id == request_id {
                        if let Some(store) = store.as_mut() {
                            if let Err(e) = persist(
                                store,
                                &mut session_id,
                                mode,
                                &user_msg,
                                transcript.as_deref(),
                                &turn,
                            ) {
                                tracing::error!(error = %format!("{e:#}"), "cannot save session");
                                app.notice = Some(format!("Could not save session: {e:#}"));
                            }
                        }
                    }
                }
                if reply_ok && (speak_replies || app.voice_mode == config::VoiceMode::Speech) {
                    app.speak_last()
                } else {
                    None
                }
            }
        };
        match command {
            Some(Command::SendMessage {
                request_id,
                mode,
                history,
                transcript,
            }) => {
                tracing::info!(
                    request_id,
                    ?mode,
                    messages = history.len(),
                    "sending chat request"
                );
                sent = history
                    .last()
                    .cloned()
                    .map(|m| (request_id, mode, m, transcript));
                let (client, tx, memory) = (client.clone(), tx.clone(), memory.clone());
                in_flight = Some(rt.spawn(async move {
                    let result = tutor::run_turn(
                        client.as_ref(),
                        &history,
                        mode,
                        correction,
                        memory.as_deref(),
                    )
                    .await;
                    if let Err(e) = &result {
                        tracing::warn!(request_id, error = %e, "chat request failed");
                    }
                    let _ = tx.send(AppEvent::Reply { request_id, result });
                }));
            }
            Some(Command::CancelRequest) => {
                if let Some(h) = in_flight.take() {
                    h.abort();
                }
            }
            Some(Command::StartRecording { id }) => {
                if let Some(v) = voice.as_mut() {
                    v.start_recording(id);
                }
            }
            Some(Command::StopRecording { id }) => {
                if let Some(v) = voice.as_mut() {
                    v.stop_recording(id);
                }
            }
            Some(Command::CancelRecording) => {
                if let Some(v) = voice.as_mut() {
                    v.cancel_recording();
                }
            }
            Some(Command::Speak { id, text }) => {
                if let Some(v) = voice.as_mut() {
                    v.speak(id, text);
                }
            }
            Some(Command::StopSpeaking) => {
                if let Some(v) = voice.as_mut() {
                    v.stop_speaking();
                }
            }
            Some(Command::LoadExercises) => match store.as_ref() {
                Some(store) => match store.due_exercises(store::now_unix(), 20) {
                    Ok(list) => app.on_exercises_loaded(list),
                    Err(e) => {
                        tracing::error!(error = %format!("{e:#}"), "cannot read exercises");
                        app.notice = Some(format!("Could not read exercises: {e:#}"));
                    }
                },
                None => app.notice = Some("Exercises need the local database.".into()),
            },
            Some(Command::LoadStats) => match store.as_ref() {
                Some(store) => {
                    match stats::load(store, store::now_unix(), stats::local_utc_offset()) {
                        Ok(view) => app.on_stats_loaded(view),
                        Err(e) => {
                            tracing::error!(error = %format!("{e:#}"), "cannot compute statistics");
                            app.notice = Some(format!("Could not read statistics: {e:#}"));
                        }
                    }
                }
                None => app.notice = Some("Statistics need the local database.".into()),
            },
            Some(Command::RecordExercise { id, box_, correct }) => {
                if let Some(store) = store.as_ref() {
                    let now = store::now_unix();
                    let (next_box, due_at) = exercises::next_schedule(box_, correct, now);
                    if let Err(e) = store.record_exercise_result(id, correct, next_box, due_at, now)
                    {
                        tracing::error!(error = %format!("{e:#}"), "cannot save exercise result");
                        app.notice = Some(format!("Could not save the result: {e:#}"));
                    }
                }
            }
            None => {}
        }
    }
    if let Some(v) = voice.as_mut() {
        v.shutdown();
    }
    Ok(session_id)
}

fn persist(
    store: &mut Store,
    session_id: &mut Option<i64>,
    mode: TutorMode,
    user: &ChatMessage,
    transcript: Option<&str>,
    turn: &TutorTurn,
) -> Result<()> {
    let now = store::now_unix();
    let id = match *session_id {
        Some(id) => id,
        None => {
            let id = store.create_session(mode, now)?;
            *session_id = Some(id);
            id
        }
    };
    let structured = turn
        .structured
        .then(|| serde_json::to_string(turn))
        .transpose()?;
    let assistant = ChatMessage::new(Role::Assistant, turn.context_text());
    let exchange = store::Exchange {
        user,
        user_transcript: transcript,
        assistant: &assistant,
        structured: structured.as_deref(),
    };
    store.add_exchange(id, mode, &exchange, now)
}
