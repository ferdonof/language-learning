use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub const DEFAULT_CONFIG: &str = include_str!("../../../config/default.toml");

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub app: AppConfig,
    pub llm: LlmConfig,
    pub memory: MemoryConfig,
    pub backup: BackupConfig,
    pub audio: AudioConfig,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub language: String,
    pub default_tutor: String,
    pub correction_mode: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct LlmConfig {
    pub provider: String,
    pub base_url: String,
    /// Exact Ollama tag. Empty means "not configured".
    pub model: String,
    pub request_timeout_seconds: u64,
    pub temperature: f32,
    /// Reasoning mode of thinking models. Off by default: much lower latency (see ADR 0001).
    pub think: bool,
    /// Context window requested from Ollama.
    pub num_ctx: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct MemoryConfig {
    /// Empty means `$XDG_DATA_HOME/english-agent/english-agent.sqlite3`. A leading `~` is expanded.
    pub database_path: String,
    /// Obsidian vault for long-term memory. Empty disables it. A leading `~` is expanded.
    pub vault_path: String,
}

/// Retention settings for `english-agent backup` and log rotation.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct BackupConfig {
    /// Database snapshots to keep.
    pub keep_db: usize,
    /// Backup folders to keep inside the vault (`.english-agent-backups`).
    pub keep_vault: usize,
    /// Days to keep rotated log files.
    pub log_days: i64,
}

/// What happens after you dictate a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VoiceMode {
    /// Speak to text: the transcript goes to the input to review and send yourself.
    #[default]
    Text,
    /// Speak to speech: the transcript is sent at once and the tutor's reply is read aloud.
    Speech,
}

/// Key that records while held (push-to-talk). Both need a terminal that reports key releases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PushToTalkKey {
    /// Right Ctrl on its own. Needs the full kitty keyboard protocol mode.
    #[default]
    RightCtrl,
    /// F5. Lighter protocol mode; use it if typing accents misbehaves with `right_ctrl`.
    F5,
}

/// Voice input and output. Off by default: it needs the engines from `english-agent audio install`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub enabled: bool,
    /// Python of the speech environment. Empty uses the one created by `audio install`.
    pub python: String,
    /// faster-whisper model used for transcription.
    pub stt_model: String,
    /// Kokoro voice used by the tutor.
    pub tts_voice: String,
    pub tts_speed: f32,
    /// PipeWire/PulseAudio source name (see `english-agent audio devices`). Empty is the system default.
    pub input_device: String,
    /// Sink name. Empty is the system default.
    pub output_device: String,
    /// A recording stops by itself after this many seconds.
    pub max_record_seconds: u64,
    /// Read every tutor reply aloud.
    pub speak_replies: bool,
    /// Starting voice mode; switch it in the TUI with F7.
    pub voice_mode: VoiceMode,
    /// Hold this key to record and release it to transcribe.
    pub push_to_talk_key: PushToTalkKey,
    /// Seconds to wait for transcription or synthesis.
    pub request_timeout_seconds: u64,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            python: String::new(),
            stt_model: "small.en".into(),
            tts_voice: "af_heart".into(),
            tts_speed: 1.0,
            input_device: String::new(),
            output_device: String::new(),
            max_record_seconds: 120,
            speak_replies: false,
            voice_mode: VoiceMode::default(),
            push_to_talk_key: PushToTalkKey::default(),
            request_timeout_seconds: 120,
        }
    }
}

impl Default for BackupConfig {
    fn default() -> Self {
        Self {
            keep_db: 10,
            keep_vault: 20,
            log_days: 14,
        }
    }
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            database_path: String::new(),
            vault_path: "~/Documents/Obsidian/English-Learning".into(),
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            language: "en".into(),
            default_tutor: "conversation".into(),
            correction_mode: "coaching".into(),
        }
    }
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            provider: "ollama".into(),
            base_url: "http://127.0.0.1:11434".into(),
            model: "qwen3:8b".into(),
            request_timeout_seconds: 180,
            temperature: 0.3,
            think: false,
            num_ctx: 8192,
        }
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Self> {
        let cfg: Config = toml::from_str(text).context("invalid TOML configuration")?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<()> {
        if domain::CorrectionMode::parse(&self.app.correction_mode).is_none() {
            bail!(
                "app.correction_mode \"{}\" is not valid; use fluency, coaching, strict or exam",
                self.app.correction_mode
            );
        }
        if self.llm.provider != "ollama" {
            bail!(
                "llm.provider \"{}\" is not supported; use \"ollama\"",
                self.llm.provider
            );
        }
        if !(self.llm.base_url.starts_with("http://") || self.llm.base_url.starts_with("https://"))
        {
            bail!(
                "llm.base_url must start with http:// or https:// (got \"{}\")",
                self.llm.base_url
            );
        }
        if self.backup.keep_db == 0 || self.backup.keep_vault == 0 || self.backup.log_days < 1 {
            bail!("backup.keep_db, backup.keep_vault and backup.log_days must be at least 1");
        }
        let a = &self.audio;
        if a.stt_model.trim().is_empty() || a.tts_voice.trim().is_empty() {
            bail!("audio.stt_model and audio.tts_voice must not be empty");
        }
        if !(0.5..=2.0).contains(&a.tts_speed) {
            bail!(
                "audio.tts_speed must be between 0.5 and 2.0 (got {})",
                a.tts_speed
            );
        }
        if !(5..=600).contains(&a.max_record_seconds) {
            bail!(
                "audio.max_record_seconds must be between 5 and 600 (got {})",
                a.max_record_seconds
            );
        }
        if a.request_timeout_seconds == 0 {
            bail!("audio.request_timeout_seconds must be greater than 0");
        }
        if self.llm.num_ctx < 512 {
            bail!(
                "llm.num_ctx must be at least 512 (got {})",
                self.llm.num_ctx
            );
        }
        if self.llm.request_timeout_seconds == 0 {
            bail!("llm.request_timeout_seconds must be greater than 0");
        }
        if !(0.0..=2.0).contains(&self.llm.temperature) {
            bail!(
                "llm.temperature must be between 0.0 and 2.0 (got {})",
                self.llm.temperature
            );
        }
        Ok(())
    }

    pub fn correction_mode(&self) -> domain::CorrectionMode {
        domain::CorrectionMode::parse(&self.app.correction_mode)
            .unwrap_or(domain::CorrectionMode::Coaching)
    }

    pub fn vault_path(&self) -> Option<PathBuf> {
        Some(self.memory.vault_path.as_str())
            .filter(|p| !p.is_empty())
            .map(expand_tilde)
    }

    pub fn database_path(&self) -> PathBuf {
        if self.memory.database_path.is_empty() {
            return data_dir().join("english-agent.sqlite3");
        }
        expand_tilde(&self.memory.database_path)
    }

    /// Loads configuration. An explicit path must exist; otherwise the XDG
    /// config file is used when present, falling back to defaults.
    pub fn load(explicit: Option<&Path>) -> Result<(Self, Option<PathBuf>)> {
        let path = match explicit {
            Some(p) => {
                if !p.exists() {
                    bail!(
                        "config file not found: {} (create one with `english-agent config init`)",
                        p.display()
                    );
                }
                Some(p.to_path_buf())
            }
            None => Some(default_config_path()).filter(|p| p.exists()),
        };
        match path {
            Some(p) => {
                let text = std::fs::read_to_string(&p)
                    .with_context(|| format!("cannot read {}", p.display()))?;
                let cfg = Self::parse(&text).with_context(|| format!("in {}", p.display()))?;
                Ok((cfg, Some(p)))
            }
            None => Ok((Self::default(), None)),
        }
    }
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    match std::env::var_os(var).filter(|v| !v.is_empty()) {
        Some(v) => PathBuf::from(v),
        None => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(fallback),
    }
}

pub fn default_config_path() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
        .join("english-agent")
        .join("config.toml")
}

pub fn data_dir() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join("english-agent")
}

fn expand_tilde(p: &str) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
        None => PathBuf::from(p),
    }
}

pub fn state_dir() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state").join("english-agent")
}

/// Writes the default configuration. Refuses to overwrite an existing file.
pub fn init(path: &Path) -> Result<()> {
    if path.exists() {
        bail!("{} already exists; refusing to overwrite", path.display());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    std::fs::write(path, DEFAULT_CONFIG).with_context(|| format!("cannot write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_default_file_equals_builtin_defaults() {
        assert_eq!(Config::parse(DEFAULT_CONFIG).unwrap(), Config::default());
    }

    #[test]
    fn partial_file_overrides_only_given_keys() {
        let cfg = Config::parse("[llm]\nmodel = \"m1\"\n").unwrap();
        assert_eq!(cfg.llm.model, "m1");
        assert_eq!(cfg.llm.base_url, LlmConfig::default().base_url);
        assert_eq!(cfg.app, AppConfig::default());
    }

    #[test]
    fn database_path_defaults_to_xdg_data_and_expands_tilde() {
        assert!(Config::default()
            .database_path()
            .ends_with("english-agent/english-agent.sqlite3"));
        let cfg = Config::parse("[memory]\ndatabase_path = \"/tmp/x.db\"\n").unwrap();
        assert_eq!(cfg.database_path(), PathBuf::from("/tmp/x.db"));
        assert!(!expand_tilde("~/a/b.db").starts_with("~"));
    }

    #[test]
    fn unknown_sections_are_ignored() {
        assert!(Config::parse("[audio]\nenabled = false\n").is_ok());
    }

    #[test]
    fn invalid_values_give_actionable_errors() {
        let e = Config::parse("[llm]\nbase_url = \"localhost\"\n")
            .unwrap_err()
            .to_string();
        assert!(e.contains("llm.base_url"));
        let e = Config::parse("[llm]\ntemperature = 5.0\n")
            .unwrap_err()
            .to_string();
        assert!(e.contains("llm.temperature"));
        let e = Config::parse("[llm]\nrequest_timeout_seconds = 0\n")
            .unwrap_err()
            .to_string();
        assert!(e.contains("request_timeout_seconds"));
        let e = Config::parse("[app]\ncorrection_mode = \"loud\"\n")
            .unwrap_err()
            .to_string();
        assert!(e.contains("app.correction_mode"));
        assert!(Config::parse("[backup]\nkeep_db = 0\n").is_err());
    }

    #[test]
    fn voice_mode_defaults_to_text_and_accepts_speech_only_besides() {
        assert_eq!(Config::parse("").unwrap().audio.voice_mode, VoiceMode::Text);
        let cfg = Config::parse("[audio]\nvoice_mode = \"speech\"").unwrap();
        assert_eq!(cfg.audio.voice_mode, VoiceMode::Speech);
        assert!(Config::parse("[audio]\nvoice_mode = \"both\"").is_err());
    }

    #[test]
    fn push_to_talk_key_defaults_to_right_ctrl_and_accepts_f5_only_besides() {
        let cfg = Config::parse("").unwrap();
        assert_eq!(cfg.audio.push_to_talk_key, PushToTalkKey::RightCtrl);
        let cfg = Config::parse("[audio]\npush_to_talk_key = \"f5\"").unwrap();
        assert_eq!(cfg.audio.push_to_talk_key, PushToTalkKey::F5);
        assert!(Config::parse("[audio]\npush_to_talk_key = \"space\"").is_err());
    }

    #[test]
    fn audio_defaults_are_off_and_values_are_validated() {
        let cfg = Config::parse("").unwrap();
        assert!(!cfg.audio.enabled);
        assert_eq!(cfg.audio.stt_model, "small.en");
        assert_eq!(cfg.audio.tts_voice, "af_heart");
        for bad in [
            "tts_speed = 3.0",
            "tts_speed = 0.1",
            "max_record_seconds = 1",
            "max_record_seconds = 9999",
            "request_timeout_seconds = 0",
            "stt_model = \"\"",
            "tts_voice = \" \"",
        ] {
            let err = Config::parse(&format!("[audio]\n{bad}\n")).unwrap_err();
            assert!(format!("{err:#}").contains("audio."), "{bad}: {err:#}");
        }
        let e = Config::parse("[llm]\nnum_ctx = 10\n")
            .unwrap_err()
            .to_string();
        assert!(e.contains("llm.num_ctx"));
        assert!(Config::parse("[llm\n").is_err());
    }

    #[test]
    fn explicit_missing_path_is_an_error_and_init_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("ea-config-test-{}", std::process::id()));
        let file = dir.join("nested").join("config.toml");
        assert!(Config::load(Some(&file)).is_err());
        init(&file).unwrap();
        assert_eq!(Config::load(Some(&file)).unwrap().0, Config::default());
        assert!(init(&file).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
