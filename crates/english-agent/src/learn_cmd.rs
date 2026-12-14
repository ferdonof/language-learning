//! CLI handlers for exercises, progress reports and assessments.

use crate::assessment;
use crate::config::Config;
use crate::exercises::{self, check_answer, next_schedule};
use crate::ollama::OllamaClient;
use crate::progress;
use crate::store::{format_utc, now_unix, Store};
use crate::vault::Vault;
use anyhow::{bail, Context, Result};
use std::io::{BufRead, Write};
use std::path::Path;

const DAY: i64 = 86_400;

fn store(cfg: &Config) -> Result<Store> {
    Store::open(&cfg.database_path())
}

fn vault(cfg: &Config) -> Result<Vault> {
    let path = cfg.vault_path().context("memory.vault_path is not set")?;
    Vault::open(&path)
}

pub fn backup(cfg: &Config) -> Result<()> {
    let db = cfg.database_path();
    let dir = db.parent().unwrap_or(Path::new(".")).join("backups");
    let file = crate::maintenance::backup_db(&db, &dir, now_unix())?;
    let pruned = crate::maintenance::prune_db_backups(&dir, cfg.backup.keep_db)?;
    println!(
        "Database snapshot: {} ({pruned} old snapshot(s) removed, keeping {})",
        file.display(),
        cfg.backup.keep_db
    );
    if let Ok(v) = vault(cfg) {
        let n = crate::maintenance::prune_vault_backups(&v, cfg.backup.keep_vault)?;
        println!(
            "Vault backups pruned: {n} removed, keeping {}. Your notes are never deleted.",
            cfg.backup.keep_vault
        );
    }
    let logs = crate::maintenance::prune_logs(
        &crate::config::state_dir(),
        cfg.backup.log_days,
        now_unix(),
    );
    println!(
        "Log files removed: {logs} (older than {} days)",
        cfg.backup.log_days
    );
    Ok(())
}

pub fn exercises_generate(cfg: &Config, min: u64) -> Result<()> {
    let (store, vault) = (store(cfg)?, vault(cfg)?);
    let now = now_unix();
    let (mut added, mut existing, mut considered) = (0, 0, 0);
    for note in vault
        .error_notes()?
        .into_iter()
        .filter(|n| n.occurrences >= min && n.status != "mastered")
    {
        considered += 1;
        for e in exercises::generate(&note) {
            if store.add_exercise(&e, now)? {
                added += 1;
            } else {
                existing += 1;
            }
        }
    }
    println!("{considered} error note(s) with at least {min} occurrence(s): {added} new exercise(s), {existing} already in the queue.");
    if considered == 0 {
        println!(
            "Apply session memory first (`english-agent memory apply <session>`) or lower --min."
        );
    }
    Ok(())
}

pub fn exercises_list(cfg: &Config) -> Result<()> {
    let all = store(cfg)?.all_exercises()?;
    if all.is_empty() {
        println!("No exercises yet. Run `english-agent exercises generate`.");
    }
    let now = now_unix();
    for e in all {
        let due = if e.due_at <= now {
            "due now".to_string()
        } else {
            format!("due {}", &format_utc(e.due_at)[..10])
        };
        println!(
            "#{}  {}  box {}  {}/{} correct  {}  {}",
            e.id, e.kind, e.box_, e.correct, e.attempts, due, e.prompt
        );
    }
    Ok(())
}

/// Interactive practice over `input`/`output` so it can be tested. Returns (asked, correct).
pub fn practice(
    store: &Store,
    limit: i64,
    now: i64,
    input: &mut impl BufRead,
    output: &mut impl Write,
) -> Result<(usize, usize)> {
    let due = store.due_exercises(now, limit)?;
    if due.is_empty() {
        writeln!(
            output,
            "Nothing is due. Come back later or run `english-agent exercises generate`."
        )?;
        return Ok((0, 0));
    }
    let (mut asked, mut right) = (0, 0);
    for e in due {
        writeln!(output, "\n[{}] {}", e.kind, e.prompt)?;
        write!(output, "> ")?;
        output.flush()?;
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            break; // end of input: stop without recording anything for this exercise
        }
        asked += 1;
        let ok = check_answer(&line, &e.answer);
        let (next_box, due_at) = next_schedule(e.box_, ok, now);
        store.record_exercise_result(e.id, ok, next_box, due_at, now)?;
        if ok {
            right += 1;
            writeln!(output, "Correct.")?;
        } else {
            writeln!(output, "Not quite. Answer: {}", e.answer)?;
            if !e.hint.is_empty() {
                writeln!(output, "Why: {}", e.hint)?;
            }
        }
    }
    writeln!(output, "\n{right}/{asked} correct.")?;
    Ok((asked, right))
}

pub fn exercises_practice(cfg: &Config, limit: i64) -> Result<()> {
    let store = store(cfg)?;
    practice(
        &store,
        limit,
        now_unix(),
        &mut std::io::stdin().lock(),
        &mut std::io::stdout(),
    )?;
    Ok(())
}

pub fn exercises_export(cfg: &Config, out: Option<&Path>) -> Result<()> {
    let text = exercises::to_anki(&store(cfg)?.all_exercises()?);
    match out {
        Some(p) => {
            std::fs::write(p, &text).with_context(|| format!("cannot write {}", p.display()))?;
            println!(
                "Wrote {} (import it in Anki with File > Import).",
                p.display()
            );
        }
        None => print!("{text}"),
    }
    Ok(())
}

pub fn progress_errors(cfg: &Config, min: u64) -> Result<()> {
    let notes: Vec<_> = vault(cfg)?
        .error_notes()?
        .into_iter()
        .filter(|n| n.occurrences >= min)
        .collect();
    if notes.is_empty() {
        println!("No errors with at least {min} occurrence(s).");
    }
    for n in notes {
        println!(
            "{}x  {}  \"{}\" -> \"{}\"  [{}]",
            n.occurrences, n.id, n.original, n.improved, n.status
        );
    }
    Ok(())
}

pub fn progress_report(cfg: &Config, monthly: bool, save: bool) -> Result<()> {
    let store = store(cfg)?;
    let (kind, days, dir) = if monthly {
        ("monthly", 30, "05-Progress/Monthly-Assessments")
    } else {
        ("weekly", 7, "05-Progress/Weekly-Reports")
    };
    let to = now_unix();
    let from = to - days * DAY;
    let now_stats = progress::compute(&store.messages_between(from, to)?);
    let prev_stats = progress::compute(&store.messages_between(from - days * DAY, from)?);
    let recurring = match vault(cfg) {
        Ok(v) => v.error_notes()?,
        Err(_) => vec![],
    };
    let md = progress::report_markdown(kind, from, to, &now_stats, &prev_stats, &recurring);
    println!("{md}");
    if save {
        let v = vault(cfg)?;
        let rel = format!("{dir}/{}-{kind}.md", &format_utc(to - 1)[..10]);
        v.backup(&rel, &to.to_string())?;
        v.write_atomic(&rel, &md)?;
        println!("Saved {rel}");
    }
    Ok(())
}

pub fn assessment_run(
    cfg: &Config,
    runtime: &tokio::runtime::Runtime,
    task_id: Option<&str>,
) -> Result<()> {
    let tasks = assessment::tasks();
    let task = match task_id {
        Some(id) => tasks.iter().find(|t| t.id == id).with_context(|| {
            format!(
                "unknown task \"{id}\"; available: {}",
                tasks
                    .iter()
                    .map(|t| t.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })?,
        None => &tasks[0],
    };
    if cfg.llm.model.is_empty() {
        bail!("llm.model is not set");
    }
    println!(
        "{}\n\n{}\n\nWrite your answer, then finish with an empty line:",
        task.title, task.prompt
    );
    let mut answer = String::new();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() && !answer.trim().is_empty() {
            break;
        }
        answer.push_str(&line);
        answer.push('\n');
    }
    let answer = answer.trim().to_string();
    if answer.is_empty() {
        bail!("empty answer: nothing was stored");
    }
    let client = OllamaClient::new(&cfg.llm)?;
    let row = runtime
        .block_on(assessment::evaluate(
            &client,
            task,
            &answer,
            &cfg.llm.model,
            now_unix(),
        ))
        .map_err(anyhow::Error::msg)?;
    store(cfg)?.add_assessment(&row)?;
    println!(
        "\nStored. {}",
        assessment::history_text(
            &store(cfg)?
                .assessments()?
                .into_iter()
                .filter(|r| r.task_id == task.id)
                .collect::<Vec<_>>()
        )
    );
    Ok(())
}

pub fn assessment_history(cfg: &Config) -> Result<()> {
    println!("{}", assessment::history_text(&store(cfg)?.assessments()?));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exercises::NewExercise;
    use std::io::Cursor;

    fn seeded() -> Store {
        let s = Store::open_in_memory().unwrap();
        for (kind, answer) in [("fix", "I agree"), ("fill", "on")] {
            s.add_exercise(
                &NewExercise {
                    error_id: "e".into(),
                    kind,
                    prompt: format!("p-{kind}"),
                    answer: answer.into(),
                    hint: "because".into(),
                },
                100,
            )
            .unwrap();
        }
        s
    }

    #[test]
    fn practice_grades_records_and_reschedules() {
        let s = seeded();
        let mut out = Vec::new();
        let (asked, right) =
            practice(&s, 10, 100, &mut Cursor::new("i agree.\nwrong\n"), &mut out).unwrap();
        assert_eq!((asked, right), (2, 1));
        let text = String::from_utf8(out).unwrap();
        assert!(
            text.contains("Correct.")
                && text.contains("Not quite. Answer: on")
                && text.contains("Why: because")
        );
        let all = s.all_exercises().unwrap();
        let fix = all.iter().find(|e| e.kind == "fix").unwrap();
        let fill = all.iter().find(|e| e.kind == "fill").unwrap();
        assert_eq!((fix.box_, fix.correct, fix.due_at), (1, 1, 100 + 3 * DAY));
        assert_eq!((fill.box_, fill.correct, fill.due_at), (0, 0, 100 + DAY));
        assert!(s.due_exercises(100, 10).unwrap().is_empty());
    }

    #[test]
    fn practice_stops_at_end_of_input_without_recording_the_unanswered() {
        let s = seeded();
        let (asked, _) =
            practice(&s, 10, 100, &mut Cursor::new("I agree\n"), &mut Vec::new()).unwrap();
        assert_eq!(asked, 1);
        assert_eq!(s.due_exercises(100, 10).unwrap().len(), 1);
    }

    #[test]
    fn practice_reports_when_nothing_is_due() {
        let s = Store::open_in_memory().unwrap();
        let mut out = Vec::new();
        assert_eq!(
            practice(&s, 10, 0, &mut Cursor::new(""), &mut out).unwrap(),
            (0, 0)
        );
        assert!(String::from_utf8(out).unwrap().contains("Nothing is due"));
    }
}
