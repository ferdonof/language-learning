//! Domain models, ports and policies. No HTTP, terminal or SQLite dependencies.

use std::future::Future;
use std::pin::Pin;

/// Author of a chat message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
}

impl ChatMessage {
    pub fn new(role: Role, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
        }
    }
}

/// Failure of an LLM provider, with an actionable message for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmError {
    ModelNotConfigured,
    Unreachable(String),
    Timeout,
    Http(String),
    BadResponse(String),
}

impl std::fmt::Display for LlmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LlmError::ModelNotConfigured => write!(
                f,
                "No model configured. Run `english-agent models` and set `llm.model` in your config."
            ),
            LlmError::Unreachable(e) => write!(f, "Cannot reach the LLM server ({e}). Is Ollama running?"),
            LlmError::Timeout => write!(f, "The LLM request timed out. Raise `llm.request_timeout_seconds`."),
            LlmError::Http(e) => write!(f, "The LLM server returned an error: {e}"),
            LlmError::BadResponse(e) => write!(f, "Unexpected LLM response: {e}"),
        }
    }
}

impl std::error::Error for LlmError {}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Port implemented by LLM backends (Ollama today).
pub trait LlmProvider: Send + Sync {
    fn chat<'a>(&'a self, messages: &'a [ChatMessage]) -> BoxFuture<'a, Result<String, LlmError>>;

    /// Chat constrained to a JSON schema (given as JSON text). Returns the raw JSON text.
    fn chat_json<'a>(
        &'a self,
        messages: &'a [ChatMessage],
        schema: &'a str,
    ) -> BoxFuture<'a, Result<String, LlmError>>;
}

/// How aggressively the tutor corrects the learner (spec 3.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrectionMode {
    /// Do not interrupt: at most one correction, the most important.
    Fluency,
    /// A few important corrections after each turn.
    Coaching,
    /// Detailed review of every error.
    Strict,
    /// Simulated evaluation: no help or corrections during the answer.
    Exam,
}

impl CorrectionMode {
    pub fn key(self) -> &'static str {
        match self {
            CorrectionMode::Fluency => "fluency",
            CorrectionMode::Coaching => "coaching",
            CorrectionMode::Strict => "strict",
            CorrectionMode::Exam => "exam",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        [Self::Fluency, Self::Coaching, Self::Strict, Self::Exam]
            .into_iter()
            .find(|m| m.key() == key)
    }

    /// Maximum number of corrections shown per turn.
    pub fn max_corrections(self) -> usize {
        match self {
            CorrectionMode::Fluency => 1,
            CorrectionMode::Coaching => 3,
            CorrectionMode::Strict => 8,
            CorrectionMode::Exam => 0,
        }
    }
}

/// Tutor modes exposed by the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TutorMode {
    Conversation,
    Writing,
    Technical,
    Grammar,
    Exercises,
    Progress,
}

impl TutorMode {
    pub const ALL: [TutorMode; 6] = [
        TutorMode::Conversation,
        TutorMode::Writing,
        TutorMode::Technical,
        TutorMode::Grammar,
        TutorMode::Exercises,
        TutorMode::Progress,
    ];

    /// Stable identifier used in storage and configuration.
    pub fn key(self) -> &'static str {
        match self {
            TutorMode::Conversation => "conversation",
            TutorMode::Writing => "writing",
            TutorMode::Technical => "technical",
            TutorMode::Grammar => "grammar",
            TutorMode::Exercises => "exercises",
            TutorMode::Progress => "progress",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TutorMode::Conversation => "Conversation",
            TutorMode::Writing => "Writing",
            TutorMode::Technical => "Technical English",
            TutorMode::Grammar => "Grammar",
            TutorMode::Exercises => "Exercises",
            TutorMode::Progress => "Statistics",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correction_modes_round_trip_and_cap() {
        for m in [
            CorrectionMode::Fluency,
            CorrectionMode::Coaching,
            CorrectionMode::Strict,
            CorrectionMode::Exam,
        ] {
            assert_eq!(CorrectionMode::parse(m.key()), Some(m));
        }
        assert_eq!(CorrectionMode::parse("nope"), None);
        assert_eq!(CorrectionMode::Exam.max_corrections(), 0);
        assert!(
            CorrectionMode::Strict.max_corrections() > CorrectionMode::Coaching.max_corrections()
        );
    }

    #[test]
    fn mode_keys_are_unique() {
        let mut keys: Vec<_> = TutorMode::ALL.iter().map(|m| m.key()).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), TutorMode::ALL.len());
    }

    #[test]
    fn all_modes_have_labels() {
        assert_eq!(TutorMode::ALL.len(), 6);
        assert!(TutorMode::ALL.iter().all(|m| !m.label().is_empty()));
    }
}
