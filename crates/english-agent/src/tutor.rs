//! Structured tutor replies: parsing, validation, sanitising and the retry/fallback policy.

use crate::prompts::{structured_prompt, RESPONSE_SCHEMA};
use domain::{ChatMessage, CorrectionMode, LlmProvider, Role, TutorMode};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Grammar,
    Vocabulary,
    Collocation,
    Naturalness,
    Register,
    Spelling,
    Punctuation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Correction {
    pub original: String,
    pub corrected: String,
    pub category: Category,
    pub explanation: String,
    pub severity: Severity,
}

/// One tutor answer, ready to display, store and feed back as context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TutorTurn {
    pub reply: String,
    pub corrections: Vec<Correction>,
    pub follow_up: String,
    pub vocabulary: Vec<String>,
    /// False when the model did not return valid JSON and `reply` is its raw text.
    pub structured: bool,
}

impl TutorTurn {
    /// Plain text used as assistant context in later requests (never the JSON itself).
    pub fn context_text(&self) -> String {
        if self.follow_up.is_empty() {
            self.reply.clone()
        } else {
            format!("{} {}", self.reply, self.follow_up)
        }
    }

    /// Plain-text rendering for the CLI (`session show`).
    pub fn to_plain_text(&self) -> String {
        let mut out = self.reply.clone();
        for c in &self.corrections {
            out.push_str(&format!(
                "\n  - \"{}\" -> \"{}\" ({:?}/{:?}): {}",
                c.original, c.corrected, c.category, c.severity, c.explanation
            ));
        }
        if !self.follow_up.is_empty() {
            out.push_str(&format!("\n  ? {}", self.follow_up));
        }
        out
    }
}

#[derive(Deserialize)]
struct RawResponse {
    reply: String,
    #[serde(default)]
    corrections: Vec<serde_json::Value>,
    #[serde(default)]
    follow_up_question: String,
    #[serde(default)]
    vocabulary: Vec<String>,
}

fn strip_fences(raw: &str) -> &str {
    let t = raw.trim();
    let t = t
        .strip_prefix("```json")
        .or_else(|| t.strip_prefix("```"))
        .unwrap_or(t);
    t.strip_suffix("```").unwrap_or(t).trim()
}

/// Parses model output. Corrections with missing fields or unknown enum values are dropped
/// individually; an unusable overall shape is an error.
pub fn parse_response(raw: &str) -> Result<TutorTurn, String> {
    let parsed: RawResponse = serde_json::from_str(strip_fences(raw)).map_err(|e| e.to_string())?;
    if parsed.reply.trim().is_empty() {
        return Err("empty reply".into());
    }
    Ok(TutorTurn {
        reply: parsed.reply.trim().to_string(),
        corrections: parsed
            .corrections
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect(),
        follow_up: parsed.follow_up_question.trim().to_string(),
        vocabulary: parsed.vocabulary,
        structured: true,
    })
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn has_word(text: &str, words: &[&str]) -> bool {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .any(|w| words.contains(&w))
}

/// Small models sometimes "correct" the learner's first person into the second person.
fn shifts_person(original: &str, corrected: &str) -> bool {
    const FIRST: &[&str] = &["i", "me", "my", "we", "us", "our", "i'm", "i've", "i'd"];
    const SECOND: &[&str] = &["you", "your", "you're", "you've"];
    has_word(original, FIRST) && has_word(corrected, SECOND) && !has_word(original, SECOND)
}

/// Enforces the correction policy on a model answer. Returns the number of dropped corrections.
/// Drops: empty or no-op corrections, corrections that do not quote the learner's text, and
/// anything over the mode's cap (keeping the most severe first).
pub fn sanitize(turn: &mut TutorTurn, learner_text: &str, mode: CorrectionMode) -> usize {
    let before = turn.corrections.len();
    // Grounding ignores case and spacing; the no-op check keeps case ("i think" -> "I think" is a fix).
    let text = squash(learner_text).to_lowercase();
    turn.corrections.retain(|c| {
        let (o, n) = (squash(&c.original), squash(&c.corrected));
        !o.is_empty()
            && !n.is_empty()
            && o != n
            && text.contains(&o.to_lowercase())
            && !shifts_person(&o, &n)
    });
    // Policy, not model judgement: wording that is merely unnatural is never more than low severity.
    for c in &mut turn.corrections {
        if matches!(c.category, Category::Naturalness | Category::Register) {
            c.severity = Severity::Low;
        }
    }
    turn.corrections
        .sort_by_key(|c| std::cmp::Reverse(c.severity)); // stable: keeps model order within a severity
    turn.corrections.truncate(mode.max_corrections());
    before - turn.corrections.len()
}

const REPAIR_PROMPT: &str = "Your previous reply was not valid JSON for the required schema. Reply again with ONLY the JSON object.";

/// Runs one tutor turn: one structured request, one repair retry, then a plain-text fallback.
/// Transport errors are returned as user-facing text; the learner's message is never lost
/// because the caller keeps it as a draft on `Err`.
pub async fn run_turn(
    llm: &dyn LlmProvider,
    history: &[ChatMessage],
    tutor: TutorMode,
    correction: CorrectionMode,
    memory: Option<&str>,
) -> Result<TutorTurn, String> {
    let learner_text = history
        .iter()
        .rev()
        .find(|m| m.role == Role::User)
        .map(|m| m.content.clone())
        .unwrap_or_default();
    let mut messages = vec![ChatMessage::new(
        Role::System,
        structured_prompt(tutor, correction, memory),
    )];
    messages.extend_from_slice(history);

    let mut raw = llm
        .chat_json(&messages, RESPONSE_SCHEMA)
        .await
        .map_err(|e| e.to_string())?;
    let mut parsed = parse_response(&raw);
    if let Err(e) = &parsed {
        tracing::warn!(error = %e, "tutor reply was not valid, retrying once");
        messages.push(ChatMessage::new(Role::Assistant, raw.clone()));
        messages.push(ChatMessage::new(Role::User, REPAIR_PROMPT));
        raw = llm
            .chat_json(&messages, RESPONSE_SCHEMA)
            .await
            .map_err(|e| e.to_string())?;
        parsed = parse_response(&raw);
    }
    match parsed {
        Ok(mut turn) => {
            let dropped = sanitize(&mut turn, &learner_text, correction);
            if dropped > 0 {
                tracing::info!(dropped, "dropped invalid or surplus corrections");
            }
            Ok(turn)
        }
        Err(e) => {
            tracing::warn!(error = %e, "falling back to unstructured reply");
            let text = raw.trim();
            if text.is_empty() {
                return Err("The tutor returned an empty answer. Please try again.".into());
            }
            Ok(TutorTurn {
                reply: text.to_string(),
                corrections: vec![],
                follow_up: String::new(),
                vocabulary: vec![],
                structured: false,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::{BoxFuture, LlmError};
    use std::sync::Mutex;

    const GOOD: &str = r#"{"reply":"Nice!","corrections":[{"original":"I am agree","corrected":"I agree","category":"grammar","explanation":"No 'am' with agree.","severity":"high"}],"vocabulary":[],"follow_up_question":"Why?","memory_candidates":[]}"#;

    struct Fake {
        replies: Mutex<Vec<Result<String, LlmError>>>,
        seen: Mutex<Vec<Vec<ChatMessage>>>,
    }

    impl Fake {
        fn new(replies: Vec<Result<String, LlmError>>) -> Self {
            Self {
                replies: Mutex::new(replies.into_iter().rev().collect()),
                seen: Mutex::new(vec![]),
            }
        }
    }

    impl LlmProvider for Fake {
        fn chat<'a>(&'a self, _: &'a [ChatMessage]) -> BoxFuture<'a, Result<String, LlmError>> {
            unreachable!()
        }
        fn chat_json<'a>(
            &'a self,
            m: &'a [ChatMessage],
            schema: &'a str,
        ) -> BoxFuture<'a, Result<String, LlmError>> {
            assert!(schema.contains("corrections"));
            self.seen.lock().unwrap().push(m.to_vec());
            let r = self
                .replies
                .lock()
                .unwrap()
                .pop()
                .expect("unexpected extra request");
            Box::pin(async move { r })
        }
    }

    fn history(text: &str) -> Vec<ChatMessage> {
        vec![ChatMessage::new(Role::User, text)]
    }

    #[test]
    fn parses_valid_and_fenced_json() {
        let t = parse_response(GOOD).unwrap();
        assert_eq!(
            (t.reply.as_str(), t.corrections.len(), t.follow_up.as_str()),
            ("Nice!", 1, "Why?")
        );
        assert_eq!(t.corrections[0].severity, Severity::High);
        assert!(parse_response(&format!("```json\n{GOOD}\n```")).is_ok());
    }

    #[test]
    fn rejects_garbage_and_empty_reply_but_drops_bad_corrections_individually() {
        assert!(parse_response("not json").is_err());
        assert!(parse_response(r#"{"reply":"  "}"#).is_err());
        let raw = r#"{"reply":"ok","corrections":[{"original":"a"},{"original":"x","corrected":"y","category":"nonsense","explanation":"e","severity":"low"}],"follow_up_question":""}"#;
        assert!(parse_response(raw).unwrap().corrections.is_empty());
    }

    fn turn_with(corrections: Vec<(&str, &str, Severity)>) -> TutorTurn {
        TutorTurn {
            reply: "r".into(),
            corrections: corrections
                .into_iter()
                .map(|(o, c, s)| Correction {
                    original: o.into(),
                    corrected: c.into(),
                    category: Category::Grammar,
                    explanation: "e".into(),
                    severity: s,
                })
                .collect(),
            follow_up: String::new(),
            vocabulary: vec![],
            structured: true,
        }
    }

    #[test]
    fn sanitize_drops_ungrounded_noop_and_empty_corrections() {
        let mut t = turn_with(vec![
            ("I am agree", "I agree", Severity::High),
            ("invented words", "fixed", Severity::High),
            ("with you", "with you", Severity::Low),
            ("  ", "x", Severity::Low),
        ]);
        let dropped = sanitize(&mut t, "I  am AGREE with you", CorrectionMode::Strict);
        assert_eq!(dropped, 3);
        assert_eq!(t.corrections.len(), 1);
    }

    #[test]
    fn sanitize_caps_by_mode_keeping_most_severe_and_exam_shows_none() {
        let text = "a b c d e";
        let items = || {
            vec![
                ("a", "A", Severity::Low),
                ("b", "B", Severity::High),
                ("c", "C", Severity::Medium),
                ("d", "D", Severity::High),
            ]
        };
        let mut t = turn_with(items());
        sanitize(&mut t, text, CorrectionMode::Coaching);
        let got: Vec<_> = t.corrections.iter().map(|c| c.original.as_str()).collect();
        assert_eq!(got, ["b", "d", "c"]);
        let mut t = turn_with(items());
        sanitize(&mut t, text, CorrectionMode::Fluency);
        assert_eq!(t.corrections.len(), 1);
        let mut t = turn_with(items());
        sanitize(&mut t, text, CorrectionMode::Exam);
        assert!(t.corrections.is_empty());
    }

    #[test]
    fn sanitize_drops_corrections_that_switch_person() {
        let mut t = turn_with(vec![
            (
                "Me and my team is working",
                "You and your team have been working",
                Severity::High,
            ),
            ("my team is", "my team are", Severity::Low),
        ]);
        assert_eq!(
            sanitize(
                &mut t,
                "Me and my team is working here",
                CorrectionMode::Strict
            ),
            1
        );
        assert_eq!(t.corrections[0].corrected, "my team are");
    }

    #[test]
    fn sanitize_caps_naturalness_and_register_severity_at_low() {
        let mut t = turn_with(vec![("a", "aa", Severity::High)]);
        t.corrections[0].category = Category::Naturalness;
        sanitize(&mut t, "a", CorrectionMode::Strict);
        assert_eq!(t.corrections[0].severity, Severity::Low);
    }

    #[test]
    fn sanitize_keeps_capitalization_only_fixes() {
        let mut t = turn_with(vec![("i think", "I think", Severity::Low)]);
        assert_eq!(
            sanitize(&mut t, "so i think it works", CorrectionMode::Coaching),
            0
        );
    }

    #[tokio::test]
    async fn run_turn_returns_sanitized_structured_turn() {
        let fake = Fake::new(vec![Ok(GOOD.into())]);
        let t = run_turn(
            &fake,
            &history("I am agree with you"),
            TutorMode::Writing,
            CorrectionMode::Coaching,
            None,
        )
        .await
        .unwrap();
        assert!(t.structured);
        assert_eq!(t.corrections.len(), 1);
        let sent = &fake.seen.lock().unwrap()[0];
        assert_eq!(sent[0].role, Role::System);
        assert!(sent[0].content.contains("COACHING"));
    }

    #[tokio::test]
    async fn memory_reaches_the_system_prompt() {
        let fake = Fake::new(vec![Ok(GOOD.into())]);
        run_turn(
            &fake,
            &history("hi"),
            TutorMode::Writing,
            CorrectionMode::Coaching,
            Some("level B2"),
        )
        .await
        .unwrap();
        assert!(fake.seen.lock().unwrap()[0][0]
            .content
            .contains("<memory>\nlevel B2\n</memory>"));
    }

    #[tokio::test]
    async fn invalid_json_triggers_one_repair_retry() {
        let fake = Fake::new(vec![Ok("oops".into()), Ok(GOOD.into())]);
        let t = run_turn(
            &fake,
            &history("I am agree"),
            TutorMode::Writing,
            CorrectionMode::Coaching,
            None,
        )
        .await
        .unwrap();
        assert!(t.structured);
        let seen = fake.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        let retry = &seen[1];
        assert_eq!(
            retry[retry.len() - 2],
            ChatMessage::new(Role::Assistant, "oops")
        );
        assert!(retry.last().unwrap().content.contains("valid JSON"));
    }

    #[tokio::test]
    async fn two_invalid_answers_fall_back_to_plain_text_without_losing_it() {
        let fake = Fake::new(vec![Ok("bad".into()), Ok("Still not JSON".into())]);
        let t = run_turn(
            &fake,
            &history("hi"),
            TutorMode::Conversation,
            CorrectionMode::Coaching,
            None,
        )
        .await
        .unwrap();
        assert!(!t.structured);
        assert_eq!(t.reply, "Still not JSON");
        assert!(t.corrections.is_empty());
    }

    #[tokio::test]
    async fn transport_errors_propagate_without_retry() {
        let fake = Fake::new(vec![Err(LlmError::Timeout)]);
        let e = run_turn(
            &fake,
            &history("hi"),
            TutorMode::Conversation,
            CorrectionMode::Coaching,
            None,
        )
        .await
        .unwrap_err();
        assert!(e.contains("timed out"));
    }

    #[test]
    fn context_text_never_contains_json() {
        let t = parse_response(GOOD).unwrap();
        assert_eq!(t.context_text(), "Nice! Why?");
        assert!(t.to_plain_text().contains("\"I am agree\" -> \"I agree\""));
    }
}
