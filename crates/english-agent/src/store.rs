use crate::exercises::{Exercise, NewExercise};
use anyhow::{bail, Context, Result};
use domain::{ChatMessage, Role, TutorMode};
use rusqlite::{params, Connection};
use std::path::Path;

/// Ordered migrations; `PRAGMA user_version` records how many were applied.
const MIGRATIONS: &[&str] = &[
    include_str!("../../../migrations/0001_init.sql"),
    include_str!("../../../migrations/0002_structured_replies.sql"),
    include_str!("../../../migrations/0003_exercises_assessments.sql"),
    include_str!("../../../migrations/0004_voice_transcripts.sql"),
];

/// One learner message and the tutor's answer to it.
pub struct Exchange<'a> {
    pub user: &'a ChatMessage,
    /// Literal speech-to-text output when the learner dictated the message.
    pub user_transcript: Option<&'a str>,
    pub assistant: &'a ChatMessage,
    /// Serialized structured reply behind the assistant message.
    pub structured: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummary {
    pub id: i64,
    pub started_at: i64,
    pub tutor: String,
    pub message_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMessage {
    /// Serialized `TutorTurn` for structured assistant replies.
    pub structured: Option<String>,
    /// Literal speech-to-text output when the message was spoken.
    pub transcript: Option<String>,
    pub role: Role,
    pub content: String,
    pub tutor: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssessmentRow {
    pub task_id: String,
    pub taken_at: i64,
    pub model: String,
    pub answer: String,
    pub word_count: i64,
    /// JSON array of corrections.
    pub corrections: String,
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("cannot create {}", dir.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("cannot open database {}", path.display()))?;
        Self::init(conn)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", true)?;
        migrate(&mut conn)?;
        Ok(Self { conn })
    }

    pub fn schema_version(&self) -> Result<usize> {
        let v: i64 = self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))?;
        Ok(v as usize)
    }

    pub fn create_session(&self, tutor: TutorMode, now: i64) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO sessions (started_at, tutor) VALUES (?1, ?2)",
            params![now, tutor.key()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Appends messages to a session atomically.
    #[cfg(test)]
    pub fn add_messages(
        &mut self,
        session_id: i64,
        tutor: TutorMode,
        messages: &[ChatMessage],
        now: i64,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        for m in messages {
            insert_message(&tx, session_id, tutor, m, None, None, now)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Saves a learner message and the tutor's answer atomically, keeping the structured
    /// reply (corrections, follow-up) next to the assistant message as evidence.
    pub fn add_exchange(
        &mut self,
        session_id: i64,
        tutor: TutorMode,
        ex: &Exchange,
        now: i64,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        insert_message(
            &tx,
            session_id,
            tutor,
            ex.user,
            None,
            ex.user_transcript,
            now,
        )?;
        insert_message(
            &tx,
            session_id,
            tutor,
            ex.assistant,
            ex.structured,
            None,
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_sessions(&self) -> Result<Vec<SessionSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.started_at, s.tutor, COUNT(m.id)
             FROM sessions s LEFT JOIN messages m ON m.session_id = s.id
             GROUP BY s.id ORDER BY s.id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(SessionSummary {
                id: r.get(0)?,
                started_at: r.get(1)?,
                tutor: r.get(2)?,
                message_count: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Returns `None` when the session does not exist.
    pub fn session_messages(&self, session_id: i64) -> Result<Option<Vec<StoredMessage>>> {
        let exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE id = ?1)",
            [session_id],
            |r| r.get(0),
        )?;
        if !exists {
            return Ok(None);
        }
        let mut stmt =
            self.conn.prepare("SELECT role, content, tutor, created_at, structured, transcript FROM messages WHERE session_id = ?1 ORDER BY id")?;
        let rows = stmt.query_map([session_id], |r| {
            let role: String = r.get(0)?;
            Ok(StoredMessage {
                role: match role.as_str() {
                    "system" => Role::System,
                    "assistant" => Role::Assistant,
                    _ => Role::User,
                },
                content: r.get(1)?,
                tutor: r.get(2)?,
                created_at: r.get(3)?,
                structured: r.get(4)?,
                transcript: r.get(5)?,
            })
        })?;
        Ok(Some(rows.collect::<rusqlite::Result<_>>()?))
    }

    /// Messages of all sessions with `created_at` in `[from, to)`, oldest first.
    pub fn messages_between(&self, from: i64, to: i64) -> Result<Vec<(i64, StoredMessage)>> {
        let mut stmt = self.conn.prepare(
            "SELECT session_id, role, content, tutor, created_at, structured, transcript FROM messages
             WHERE created_at >= ?1 AND created_at < ?2 ORDER BY id",
        )?;
        let rows = stmt.query_map([from, to], |r| {
            let role: String = r.get(1)?;
            Ok((
                r.get::<_, i64>(0)?,
                StoredMessage {
                    role: if role == "assistant" {
                        Role::Assistant
                    } else if role == "system" {
                        Role::System
                    } else {
                        Role::User
                    },
                    content: r.get(2)?,
                    tutor: r.get(3)?,
                    created_at: r.get(4)?,
                    structured: r.get(5)?,
                    transcript: r.get(6)?,
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Inserts an exercise unless one with the same (error, kind) exists. Returns whether it was new.
    pub fn add_exercise(&self, e: &NewExercise, now: i64) -> Result<bool> {
        let n = self.conn.execute(
            "INSERT OR IGNORE INTO exercises (error_id, kind, prompt, answer, hint, created_at, due_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![e.error_id, e.kind, e.prompt, e.answer, e.hint, now],
        )?;
        Ok(n > 0)
    }

    fn exercises_where(
        &self,
        clause: &str,
        args: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<Exercise>> {
        let sql = format!(
            "SELECT id, error_id, kind, prompt, answer, hint, box, attempts, correct, due_at FROM exercises {clause}"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(args, |r| {
            Ok(Exercise {
                id: r.get(0)?,
                error_id: r.get(1)?,
                kind: r.get(2)?,
                prompt: r.get(3)?,
                answer: r.get(4)?,
                hint: r.get(5)?,
                box_: r.get(6)?,
                attempts: r.get(7)?,
                correct: r.get(8)?,
                due_at: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn all_exercises(&self) -> Result<Vec<Exercise>> {
        self.exercises_where("ORDER BY due_at, id", &[])
    }

    /// Exercises due at `now`, most overdue first.
    pub fn due_exercises(&self, now: i64, limit: i64) -> Result<Vec<Exercise>> {
        self.exercises_where(
            "WHERE due_at <= ?1 ORDER BY due_at, id LIMIT ?2",
            &[&now, &limit],
        )
    }

    pub fn record_exercise_result(
        &self,
        id: i64,
        correct: bool,
        next_box: i64,
        due_at: i64,
        now: i64,
    ) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE exercises SET box = ?2, attempts = attempts + 1, correct = correct + ?3,
             due_at = ?4, last_practiced_at = ?5 WHERE id = ?1",
            params![id, next_box, i64::from(correct), due_at, now],
        )?;
        if n == 0 {
            bail!("exercise #{id} not found");
        }
        Ok(())
    }

    /// Unix times of everything that counts as study activity: messages you sent, assessments taken
    /// and exercises practised (only the latest practice of each exercise is stored).
    pub fn activity_timestamps(&self) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT created_at FROM messages WHERE role = 'user'
             UNION ALL SELECT taken_at FROM assessments
             UNION ALL SELECT last_practiced_at FROM exercises WHERE last_practiced_at IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, i64>(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn add_assessment(&self, a: &AssessmentRow) -> Result<()> {
        self.conn.execute(
            "INSERT INTO assessments (task_id, taken_at, model, answer, word_count, corrections)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                a.task_id,
                a.taken_at,
                a.model,
                a.answer,
                a.word_count,
                a.corrections
            ],
        )?;
        Ok(())
    }

    /// All assessments, oldest first.
    pub fn assessments(&self) -> Result<Vec<AssessmentRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT task_id, taken_at, model, answer, word_count, corrections FROM assessments ORDER BY taken_at, id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(AssessmentRow {
                task_id: r.get(0)?,
                taken_at: r.get(1)?,
                model: r.get(2)?,
                answer: r.get(3)?,
                word_count: r.get(4)?,
                corrections: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn insert_message(
    tx: &rusqlite::Transaction,
    session_id: i64,
    tutor: TutorMode,
    m: &ChatMessage,
    structured: Option<&str>,
    transcript: Option<&str>,
    now: i64,
) -> Result<()> {
    tx.execute(
        "INSERT INTO messages (session_id, role, content, tutor, created_at, structured, transcript) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![session_id, m.role.as_str(), m.content, tutor.key(), now, structured, transcript],
    )?;
    Ok(())
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let current = conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? as usize;
    if current > MIGRATIONS.len() {
        bail!(
            "database schema version {current} is newer than this build supports ({}); upgrade english-agent",
            MIGRATIONS.len()
        );
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)
            .with_context(|| format!("migration {} failed", i + 1))?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Calendar date (year, month, day) of a day count since 1970-01-01.
pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    // Howard Hinnant's algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Formats unix seconds as `YYYY-MM-DD HH:MM` (UTC).
pub fn format_utc(ts: i64) -> String {
    let secs = ts.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(ts.div_euclid(86_400));
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        secs / 3600,
        (secs % 3600) / 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_apply_once_and_are_idempotent() {
        let dir = std::env::temp_dir().join(format!("ea-store-test-{}", std::process::id()));
        let path = dir.join("nested").join("db.sqlite3");
        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        drop(store);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn v1_database_is_upgraded_in_place_keeping_data() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.pragma_update(None, "user_version", 1i64).unwrap();
        conn.execute(
            "INSERT INTO sessions (started_at, tutor) VALUES (1, 'writing')",
            [],
        )
        .unwrap();
        conn.execute("INSERT INTO messages (session_id, role, content, tutor, created_at) VALUES (1, 'user', 'old', 'writing', 1)", []).unwrap();
        migrate(&mut conn).unwrap();
        let store = Store { conn };
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        let msgs = store.session_messages(1).unwrap().unwrap();
        assert_eq!(
            (msgs[0].content.as_str(), msgs[0].structured.clone()),
            ("old", None)
        );
    }

    #[test]
    fn exchange_keeps_structured_reply_with_assistant_message_only() {
        let mut s = Store::open_in_memory().unwrap();
        let id = s.create_session(TutorMode::Writing, 1).unwrap();
        s.add_exchange(
            id,
            TutorMode::Writing,
            &Exchange {
                user: &ChatMessage::new(Role::User, "hi"),
                user_transcript: Some("i am agree"),
                assistant: &ChatMessage::new(Role::Assistant, "hello"),
                structured: Some("{\"k\":1}"),
            },
            2,
        )
        .unwrap();
        let m = s.session_messages(id).unwrap().unwrap();
        assert_eq!(
            (m[0].structured.clone(), m[1].structured.clone()),
            (None, Some("{\"k\":1}".to_string()))
        );
        assert_eq!(
            (m[0].transcript.as_deref(), m[1].transcript.as_deref()),
            (Some("i am agree"), None),
            "the literal transcript belongs to the learner message only"
        );
    }

    #[test]
    fn exercises_are_unique_per_error_and_kind_and_follow_the_schedule() {
        let s = Store::open_in_memory().unwrap();
        let ex = |kind: &'static str| NewExercise {
            error_id: "e1".into(),
            kind,
            prompt: "p".into(),
            answer: "a".into(),
            hint: "h".into(),
        };
        assert!(s.add_exercise(&ex("fix"), 100).unwrap());
        assert!(
            !s.add_exercise(&ex("fix"), 200).unwrap(),
            "same error and kind must not duplicate"
        );
        assert!(s.add_exercise(&ex("fill"), 100).unwrap());
        assert_eq!(s.due_exercises(100, 10).unwrap().len(), 2);
        assert_eq!(s.due_exercises(99, 10).unwrap().len(), 0);
        assert_eq!(s.due_exercises(100, 1).unwrap().len(), 1);
        let first = s.all_exercises().unwrap()[0].clone();
        s.record_exercise_result(first.id, true, 1, 5_000, 100)
            .unwrap();
        let after = s
            .all_exercises()
            .unwrap()
            .into_iter()
            .find(|e| e.id == first.id)
            .unwrap();
        assert_eq!(
            (after.box_, after.attempts, after.correct, after.due_at),
            (1, 1, 1, 5_000)
        );
        assert_eq!(
            s.due_exercises(100, 10).unwrap().len(),
            1,
            "answered exercise leaves the queue"
        );
        assert!(s.record_exercise_result(999, true, 0, 0, 0).is_err());
    }

    #[test]
    fn assessments_and_message_windows_round_trip() {
        let mut s = Store::open_in_memory().unwrap();
        let row = |t: i64| AssessmentRow {
            task_id: "t".into(),
            taken_at: t,
            model: "m".into(),
            answer: "x y".into(),
            word_count: 2,
            corrections: "[]".into(),
        };
        s.add_assessment(&row(20)).unwrap();
        s.add_assessment(&row(10)).unwrap();
        assert_eq!(
            s.assessments()
                .unwrap()
                .iter()
                .map(|a| a.taken_at)
                .collect::<Vec<_>>(),
            vec![10, 20]
        );
        let id = s.create_session(TutorMode::Writing, 5).unwrap();
        s.add_messages(
            id,
            TutorMode::Writing,
            &[ChatMessage::new(Role::User, "a")],
            5,
        )
        .unwrap();
        s.add_messages(
            id,
            TutorMode::Writing,
            &[ChatMessage::new(Role::User, "b")],
            50,
        )
        .unwrap();
        let w = s.messages_between(0, 50).unwrap();
        assert_eq!(w.len(), 1, "upper bound is exclusive");
        assert_eq!((w[0].0, w[0].1.content.as_str()), (id, "a"));
    }

    #[test]
    fn newer_schema_is_rejected_with_actionable_error() {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 99).unwrap();
        let err = Store::init(conn).err().unwrap().to_string();
        assert!(err.contains("newer") && err.contains("upgrade"));
    }

    #[test]
    fn stores_and_recovers_a_session_in_order() {
        let mut s = Store::open_in_memory().unwrap();
        let id = s.create_session(TutorMode::Writing, 1_000).unwrap();
        let msgs = [
            ChatMessage::new(Role::User, "héllo\nworld"),
            ChatMessage::new(Role::Assistant, "hi"),
        ];
        s.add_messages(id, TutorMode::Writing, &msgs, 1_001)
            .unwrap();
        let got = s.session_messages(id).unwrap().unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(
            (got[0].role, got[0].content.as_str()),
            (Role::User, "héllo\nworld")
        );
        assert_eq!(
            (got[1].role, got[1].tutor.as_str(), got[1].created_at),
            (Role::Assistant, "writing", 1_001)
        );
    }

    #[test]
    fn lists_sessions_newest_first_with_counts_and_unknown_is_none() {
        let mut s = Store::open_in_memory().unwrap();
        let a = s.create_session(TutorMode::Conversation, 1).unwrap();
        let b = s.create_session(TutorMode::Technical, 2).unwrap();
        s.add_messages(
            a,
            TutorMode::Conversation,
            &[ChatMessage::new(Role::User, "x")],
            1,
        )
        .unwrap();
        let list = s.list_sessions().unwrap();
        assert_eq!(
            list.iter()
                .map(|x| (x.id, x.message_count))
                .collect::<Vec<_>>(),
            vec![(b, 0), (a, 1)]
        );
        assert_eq!(list[0].tutor, "technical");
        assert!(s.session_messages(999).unwrap().is_none());
    }

    #[test]
    fn add_messages_is_atomic_on_failure() {
        let mut s = Store::open_in_memory().unwrap();
        // Foreign key violation on a missing session: nothing must be written.
        assert!(s
            .add_messages(
                42,
                TutorMode::Grammar,
                &[ChatMessage::new(Role::User, "x")],
                1
            )
            .is_err());
        let n: i64 = s
            .conn
            .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn formats_utc_timestamps() {
        assert_eq!(format_utc(0), "1970-01-01 00:00");
        assert_eq!(
            format_utc(1_709_164_800 + 3_600 * 13 + 60 * 5),
            "2024-02-29 13:05"
        );
        assert_eq!(format_utc(1_796_428_800), "2026-12-05 00:00");
    }
}
