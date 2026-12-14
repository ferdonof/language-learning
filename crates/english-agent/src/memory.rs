//! Memory proposals (spec section 8.3): turns the corrections saved with a session into
//! Markdown changes for the vault. Everything is deterministic: ids, dates and counters come from
//! the stored evidence, never from the model. Changes are applied only after approval.

use crate::store::{format_utc, StoredMessage};
use crate::tutor::TutorTurn;
use crate::vault::{join_frontmatter, split_frontmatter, Vault};
use anyhow::{bail, Context, Result};
use domain::Role;
use serde_yaml_ng::{Mapping, Value};
use std::collections::BTreeMap;

pub struct SessionData {
    pub id: i64,
    pub started_at: i64,
    pub tutor: String,
    pub messages: Vec<StoredMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub is_new: bool,
    pub content: String,
    pub description: String,
}

struct Evidence {
    category: String,
    original: String,
    corrected: String,
    explanation: String,
    date: String,
    line_tail: String,
}

fn date_of(ts: i64) -> String {
    format_utc(ts)[..10].to_string()
}

pub fn session_key(started_at: i64, id: i64) -> String {
    format!("session-{}-{id:03}", date_of(started_at))
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-')
        .chars()
        .take(60)
        .collect::<String>()
        .trim_end_matches('-')
        .to_string()
}

/// Single-line text that cannot create wikilinks (model output is untrusted).
fn clean(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("[[", "[ [")
        .replace("]]", "] ]")
        .chars()
        .take(200)
        .collect()
}

fn dir_for(category: &str) -> &'static str {
    match category {
        "vocabulary" | "collocation" => "04-Errors/Vocabulary-Errors",
        "naturalness" | "register" => "04-Errors/Naturalness-Errors",
        _ => "04-Errors/Grammar-Errors",
    }
}

fn collect_evidence(s: &SessionData, key: &str) -> BTreeMap<String, Vec<Evidence>> {
    let mut by_note: BTreeMap<String, Vec<Evidence>> = BTreeMap::new();
    for m in s.messages.iter().filter(|m| m.role == Role::Assistant) {
        let Some(turn) = m
            .structured
            .as_deref()
            .and_then(|j| serde_json::from_str::<TutorTurn>(j).ok())
        else {
            continue;
        };
        for c in turn.corrections {
            let category = format!("{:?}", c.category).to_lowercase();
            let id = format!("err-{category}-{}", slug(&c.corrected));
            if id.ends_with('-') || slug(&c.corrected).is_empty() {
                continue;
            }
            let (original, corrected) = (clean(&c.original), clean(&c.corrected));
            let date = date_of(m.created_at);
            let line_tail = format!("{key}: \"{original}\" → \"{corrected}\"");
            let list = by_note.entry(id).or_default();
            if list.iter().any(|e| e.line_tail == line_tail) {
                continue;
            }
            list.push(Evidence {
                category,
                original,
                corrected,
                explanation: clean(&c.explanation),
                date,
                line_tail,
            });
        }
    }
    by_note
}

fn evidence_line(e: &Evidence) -> String {
    format!("- {} · {}", e.date, e.line_tail)
}

fn s(v: &str) -> Value {
    Value::String(v.to_string())
}

fn insert_into_section(body: &str, heading: &str, new_lines: &[String]) -> String {
    let mut lines: Vec<String> = body.lines().map(str::to_string).collect();
    let marker = format!("## {heading}");
    match lines.iter().position(|l| l.trim() == marker) {
        Some(i) => {
            let mut end = i + 1;
            while end < lines.len() && !lines[end].starts_with("## ") {
                end += 1;
            }
            while end > i + 1 && lines[end - 1].trim().is_empty() {
                end -= 1;
            }
            for (k, l) in new_lines.iter().enumerate() {
                lines.insert(end + k, l.clone());
            }
        }
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(marker);
            lines.extend(new_lines.iter().cloned());
        }
    }
    lines.join("\n") + "\n"
}

fn new_error_note(id: &str, key: &str, evidence: &[Evidence]) -> Result<String> {
    let first = &evidence[0];
    let mut m = Mapping::new();
    m.insert(s("id"), s(id));
    m.insert(s("type"), s("learning-error"));
    m.insert(s("category"), s(&first.category));
    m.insert(s("status"), s("needs-practice"));
    m.insert(
        s("occurrences"),
        Value::Number((evidence.len() as u64).into()),
    );
    m.insert(
        s("first_seen"),
        s(evidence.iter().map(|e| e.date.as_str()).min().unwrap()),
    );
    m.insert(
        s("last_seen"),
        s(evidence.iter().map(|e| e.date.as_str()).max().unwrap()),
    );
    m.insert(s("source_sessions"), Value::Sequence(vec![s(key)]));
    m.insert(s("tags"), Value::Sequence(vec![s(&first.category)]));
    let lines: Vec<String> = evidence.iter().map(evidence_line).collect();
    let body = format!(
        "\n# {}: {}\n\n## Original\n{}\n\n## Improved\n{}\n\n## Explanation\n{}\n\n## Evidence\n{}\n",
        first.category,
        first.corrected,
        first.original,
        first.corrected,
        first.explanation,
        lines.join("\n")
    );
    join_frontmatter(&m, &body)
}

fn update_error_note(
    existing: &str,
    key: &str,
    new: &[&Evidence],
    path: &str,
) -> Result<Option<String>> {
    let (mut map, body) = split_frontmatter(existing)
        .with_context(|| format!("cannot update {path}"))?
        .with_context(|| format!("cannot update {path}: no frontmatter"))?;
    let fresh: Vec<&&Evidence> = new
        .iter()
        .filter(|e| !body.contains(&evidence_line(e)))
        .collect();
    if fresh.is_empty() {
        return Ok(None);
    }
    let occ = map.get("occurrences").and_then(|v| v.as_u64()).unwrap_or(0) + fresh.len() as u64;
    map.insert(s("occurrences"), Value::Number(occ.into()));
    let newest = fresh.iter().map(|e| e.date.as_str()).max().unwrap();
    if map
        .get("last_seen")
        .and_then(|v| v.as_str())
        .is_none_or(|old| old < newest)
    {
        map.insert(s("last_seen"), s(newest));
    }
    let mut sessions = map
        .get("source_sessions")
        .and_then(|v| v.as_sequence().cloned())
        .unwrap_or_default();
    if !sessions.iter().any(|x| x.as_str() == Some(key)) {
        sessions.push(s(key));
    }
    map.insert(s("source_sessions"), Value::Sequence(sessions));
    let lines: Vec<String> = fresh.iter().map(|e| evidence_line(e)).collect();
    Ok(Some(join_frontmatter(
        &map,
        &insert_into_section(body, "Evidence", &lines),
    )?))
}

fn transcript(s_: &SessionData, key: &str) -> Result<String> {
    let mut m = Mapping::new();
    m.insert(s("id"), s(&format!("transcript-{key}")));
    m.insert(s("type"), s("session-transcript"));
    m.insert(s("session"), s(key));
    m.insert(s("date"), s(&date_of(s_.started_at)));
    m.insert(s("tutor"), s(&s_.tutor));
    m.insert(
        s("messages"),
        Value::Number((s_.messages.len() as u64).into()),
    );
    let mut body = format!("\n# Transcript {key}\n");
    for msg in &s_.messages {
        let who = if msg.role == Role::User {
            "You"
        } else {
            "Tutor"
        };
        body.push_str(&format!(
            "\n### {who} ({})\n{}\n",
            &format_utc(msg.created_at)[11..],
            msg.content.replace("[[", "[ [")
        ));
    }
    join_frontmatter(&m, &body)
}

fn summary(s_: &SessionData, key: &str, notes: &BTreeMap<String, Vec<Evidence>>) -> Result<String> {
    let user_msgs = s_.messages.iter().filter(|m| m.role == Role::User).count();
    let total: usize = notes.values().map(Vec::len).sum();
    let mut m = Mapping::new();
    m.insert(s("id"), s(&format!("summary-{key}")));
    m.insert(s("type"), s("session-summary"));
    m.insert(s("session"), s(key));
    m.insert(s("date"), s(&date_of(s_.started_at)));
    m.insert(s("tutor"), s(&s_.tutor));
    m.insert(
        s("learner_messages"),
        Value::Number((user_msgs as u64).into()),
    );
    m.insert(s("corrections"), Value::Number((total as u64).into()));
    let mut body = format!(
        "\n# Session {key}\n\n{user_msgs} learner message(s) in {} mode, {total} correction(s). Full text: [[{}-{key}-transcript]].\n\n## Corrections\n",
        s_.tutor,
        date_of(s_.started_at)
    );
    if notes.is_empty() {
        body.push_str("None recorded.\n");
    }
    for (id, ev) in notes {
        for e in ev {
            body.push_str(&format!(
                "- [[{id}]]: \"{}\" → \"{}\"\n",
                e.original, e.corrected
            ));
        }
    }
    let follow_up = s_
        .messages
        .iter()
        .rev()
        .filter(|m| m.role == Role::Assistant)
        .find_map(|m| {
            m.structured
                .as_deref()
                .and_then(|j| serde_json::from_str::<TutorTurn>(j).ok())
        })
        .map(|t| t.follow_up)
        .filter(|q| !q.is_empty());
    if let Some(q) = follow_up {
        body.push_str(&format!("\n## Last follow-up question\n{}\n", clean(&q)));
    }
    join_frontmatter(&m, &body)
}

/// Builds the changes a session would make. Idempotent: running it again after the changes were
/// applied returns nothing.
pub fn propose(vault: &Vault, session: &SessionData) -> Result<Vec<Change>> {
    if !session.messages.iter().any(|m| m.role == Role::Assistant) {
        return Ok(vec![]);
    }
    let key = session_key(session.started_at, session.id);
    let date = date_of(session.started_at);
    let evidence = collect_evidence(session, &key);
    let mut changes = Vec::new();

    for (id, ev) in &evidence {
        let path = format!("{}/{id}.md", dir_for(&ev[0].category));
        if vault.exists(&path) {
            let refs: Vec<&Evidence> = ev.iter().collect();
            if let Some(content) = update_error_note(&vault.read(&path)?, &key, &refs, &path)? {
                let added = refs
                    .iter()
                    .filter(|e| {
                        !vault
                            .read(&path)
                            .unwrap_or_default()
                            .contains(&evidence_line(e))
                    })
                    .count();
                changes.push(Change {
                    path,
                    is_new: false,
                    content,
                    description: format!("+{added} occurrence(s)"),
                });
            }
        } else {
            let content = new_error_note(id, &key, ev)?;
            changes.push(Change {
                path,
                is_new: true,
                content,
                description: format!("new error note, {} occurrence(s)", ev.len()),
            });
        }
    }
    let t_path = format!("07-Sessions/Transcripts/{date}-{key}-transcript.md");
    if !vault.exists(&t_path) {
        changes.push(Change {
            path: t_path,
            is_new: true,
            content: transcript(session, &key)?,
            description: "session transcript".into(),
        });
    }
    let s_path = format!("07-Sessions/Summaries/{date}-{key}.md");
    if !vault.exists(&s_path) {
        changes.push(Change {
            path: s_path,
            is_new: true,
            content: summary(session, &key, &evidence)?,
            description: "session summary".into(),
        });
    }
    Ok(changes)
}

/// Validates every change first, then backs up and writes them atomically one by one.
/// Nothing is written if any change is invalid.
pub fn apply(vault: &Vault, changes: &[Change], stamp: &str) -> Result<usize> {
    for c in changes {
        vault.resolve(&c.path)?;
        if split_frontmatter(&c.content)
            .with_context(|| format!("invalid content for {}", c.path))?
            .is_none()
        {
            bail!("invalid content for {}: missing frontmatter", c.path);
        }
        if c.is_new && vault.exists(&c.path) {
            bail!("{} already exists; run `memory propose` again", c.path);
        }
    }
    for c in changes {
        vault.backup(&c.path, stamp)?;
        vault.write_atomic(&c.path, &c.content)?;
    }
    Ok(changes.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tutor::{Category, Correction, Severity};
    use domain::Role;

    const T0: i64 = 1_796_342_400; // 2026-12-04 00:00 UTC

    fn turn(corrections: Vec<(&str, &str, Category)>, follow_up: &str) -> String {
        serde_json::to_string(&TutorTurn {
            reply: "ok".into(),
            corrections: corrections
                .into_iter()
                .map(|(o, c, cat)| Correction {
                    original: o.into(),
                    corrected: c.into(),
                    category: cat,
                    explanation: "Because [[rule]].".into(),
                    severity: Severity::High,
                })
                .collect(),
            follow_up: follow_up.into(),
            vocabulary: vec![],
            structured: true,
        })
        .unwrap()
    }

    fn msg(role: Role, content: &str, structured: Option<String>, at: i64) -> StoredMessage {
        StoredMessage {
            role,
            content: content.into(),
            tutor: "writing".into(),
            created_at: at,
            structured,
            transcript: None,
        }
    }

    fn session(id: i64, at: i64, corrections: Vec<(&str, &str, Category)>) -> SessionData {
        SessionData {
            id,
            started_at: at,
            tutor: "writing".into(),
            messages: vec![
                msg(Role::User, "I am agree", None, at),
                msg(
                    Role::Assistant,
                    "ok Why?",
                    Some(turn(corrections, "Why?")),
                    at + 5,
                ),
            ],
        }
    }

    fn vault() -> (tempfile::TempDir, Vault) {
        let d = tempfile::tempdir().unwrap();
        let v = Vault::init(&d.path().join("v")).unwrap();
        (d, v)
    }

    #[test]
    fn slug_and_clean_are_safe() {
        assert_eq!(
            slug("I'm thinking of developing!"),
            "i-m-thinking-of-developing"
        );
        assert_eq!(slug("!!!"), "");
        assert!(slug(&"a".repeat(200)).len() <= 60);
        assert_eq!(clean("a [[b]]\nc"), "a [ [b] ] c");
    }

    #[test]
    fn proposes_error_note_transcript_and_summary_with_deterministic_data() {
        let (_d, v) = vault();
        let s = session(7, T0, vec![("I am agree", "I agree", Category::Grammar)]);
        let changes = propose(&v, &s).unwrap();
        let paths: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "04-Errors/Grammar-Errors/err-grammar-i-agree.md",
                "07-Sessions/Transcripts/2026-12-04-session-2026-12-04-007-transcript.md",
                "07-Sessions/Summaries/2026-12-04-session-2026-12-04-007.md",
            ]
        );
        let note = &changes[0].content;
        for needle in [
            "id: err-grammar-i-agree",
            "occurrences: 1",
            "first_seen: 2026-12-04",
            "- session-2026-12-04-007",
            "## Improved\nI agree",
            "· session-2026-12-04-007: \"I am agree\" → \"I agree\"",
        ] {
            assert!(note.contains(needle), "missing {needle} in\n{note}");
        }
        assert!(
            note.contains("Because [ [rule] ]."),
            "wikilinks from the model must be defused"
        );
    }

    #[test]
    fn applied_changes_pass_vault_check_and_are_idempotent() {
        let (_d, v) = vault();
        let s = session(7, T0, vec![("I am agree", "I agree", Category::Grammar)]);
        let n = apply(&v, &propose(&v, &s).unwrap(), "1").unwrap();
        assert_eq!(n, 3);
        assert_eq!(v.check().unwrap(), Vec::<String>::new());
        assert!(
            propose(&v, &s).unwrap().is_empty(),
            "same session must not change anything twice"
        );
    }

    #[test]
    fn second_session_updates_counters_dates_sources_and_keeps_human_edits() {
        let (_d, v) = vault();
        apply(
            &v,
            &propose(
                &v,
                &session(1, T0, vec![("I am agree", "I agree", Category::Grammar)]),
            )
            .unwrap(),
            "1",
        )
        .unwrap();
        let path = "04-Errors/Grammar-Errors/err-grammar-i-agree.md";
        v.write_atomic(
            path,
            &format!(
                "{}\n## My notes\nRemember this one!\n",
                v.read(path).unwrap().trim_end()
            ),
        )
        .unwrap();
        let later = T0 + 3 * 86_400;
        let changes = propose(
            &v,
            &session(2, later, vec![("I am agree", "I agree", Category::Grammar)]),
        )
        .unwrap();
        let upd = changes.iter().find(|c| c.path == path).unwrap();
        assert!(!upd.is_new);
        apply(&v, &changes, "2").unwrap();
        let note = v.read(path).unwrap();
        for needle in [
            "occurrences: 2",
            "first_seen: 2026-12-04",
            "last_seen: 2026-12-07",
            "session-2026-12-04-001",
            "session-2026-12-07-002",
            "Remember this one!",
        ] {
            assert!(note.contains(needle), "missing {needle} in\n{note}");
        }
        // The new evidence stays inside the Evidence section, before the human section.
        assert!(
            note.find("2026-12-07-002: \"I am agree\"").unwrap()
                < note.find("## My notes").unwrap()
        );
        // The previous version was backed up before being replaced.
        assert!(v.exists(&format!(".english-agent-backups/2/{path}")));
        assert_eq!(v.check().unwrap(), Vec::<String>::new());
    }

    #[test]
    fn duplicate_corrections_in_one_session_count_once_and_category_picks_folder() {
        let (_d, v) = vault();
        let mut s = session(
            3,
            T0,
            vec![
                ("assisted to", "attended", Category::Vocabulary),
                ("stiff", "natural", Category::Naturalness),
            ],
        );
        s.messages.push(msg(
            Role::Assistant,
            "again",
            Some(turn(
                vec![("assisted to", "attended", Category::Vocabulary)],
                "",
            )),
            T0 + 9,
        ));
        let changes = propose(&v, &s).unwrap();
        let vocab = changes
            .iter()
            .find(|c| c.path.starts_with("04-Errors/Vocabulary-Errors/"))
            .unwrap();
        assert!(vocab.content.contains("occurrences: 1"));
        assert!(changes
            .iter()
            .any(|c| c.path.starts_with("04-Errors/Naturalness-Errors/")));
    }

    #[test]
    fn sessions_without_tutor_answers_or_corrections_behave() {
        let (_d, v) = vault();
        let only_user = SessionData {
            id: 1,
            started_at: T0,
            tutor: "writing".into(),
            messages: vec![msg(Role::User, "hi", None, T0)],
        };
        assert!(propose(&v, &only_user).unwrap().is_empty());
        let clean_session = session(2, T0, vec![]);
        let changes = propose(&v, &clean_session).unwrap();
        assert_eq!(changes.len(), 2, "transcript and summary only");
        assert!(changes[1].content.contains("None recorded."));
        let unstructured = SessionData {
            id: 3,
            started_at: T0,
            tutor: "writing".into(),
            messages: vec![
                msg(Role::User, "a", None, T0),
                msg(Role::Assistant, "b", None, T0),
            ],
        };
        assert_eq!(propose(&v, &unstructured).unwrap().len(), 2);
    }

    #[test]
    fn apply_rejects_invalid_changes_without_writing_anything() {
        let (_d, v) = vault();
        let good = Change {
            path: "08-System/ok.md".into(),
            is_new: true,
            content: "---\nid: ok\n---\nx".into(),
            description: String::new(),
        };
        let escape = Change {
            path: "../evil.md".into(),
            is_new: true,
            content: "---\nid: e\n---\n".into(),
            description: String::new(),
        };
        assert!(apply(&v, &[good.clone(), escape], "1").is_err());
        assert!(!v.exists("08-System/ok.md"));
        let bad_yaml = Change {
            path: "08-System/bad.md".into(),
            is_new: true,
            content: "---\nid: [x\n---\n".into(),
            description: String::new(),
        };
        assert!(apply(&v, &[good.clone(), bad_yaml], "1").is_err());
        let no_fm = Change {
            path: "08-System/n.md".into(),
            is_new: true,
            content: "plain".into(),
            description: String::new(),
        };
        assert!(apply(&v, &[no_fm], "1").is_err());
        apply(&v, std::slice::from_ref(&good), "1").unwrap();
        assert!(apply(&v, &[good], "1")
            .unwrap_err()
            .to_string()
            .contains("already exists"));
    }

    #[test]
    fn updating_a_note_with_broken_yaml_is_an_error_not_a_silent_overwrite() {
        let (_d, v) = vault();
        let path = "04-Errors/Grammar-Errors/err-grammar-i-agree.md";
        v.write_atomic(path, "---\nid: [broken\n---\nbody").unwrap();
        let s = session(1, T0, vec![("I am agree", "I agree", Category::Grammar)]);
        assert!(propose(&v, &s)
            .unwrap_err()
            .to_string()
            .contains("cannot update"));
        assert_eq!(v.read(path).unwrap(), "---\nid: [broken\n---\nbody");
    }
}
