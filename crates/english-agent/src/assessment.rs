//! Comparable writing assessments: fixed tasks, the same correction policy every time, results
//! stored with the model name so a change of model is visible in the history.

use crate::store::{format_utc, AssessmentRow};
use crate::tutor::{self, Correction};
use domain::{ChatMessage, CorrectionMode, LlmProvider, Role, TutorMode};
use serde::Deserialize;

const TASKS_JSON: &str = include_str!("../../../prompts/assessment-tasks.json");

#[derive(Debug, Clone, Deserialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub prompt: String,
}

#[derive(Deserialize)]
struct TaskFile {
    tasks: Vec<Task>,
}

pub fn tasks() -> Vec<Task> {
    serde_json::from_str::<TaskFile>(TASKS_JSON)
        .expect("assessment-tasks.json is valid")
        .tasks
}

pub fn word_count(text: &str) -> usize {
    text.split_whitespace().count()
}

/// Corrections per 100 words.
pub fn density(corrections: usize, words: usize) -> Option<f64> {
    (words > 0).then(|| corrections as f64 * 100.0 / words as f64)
}

fn correction_count(row: &AssessmentRow) -> usize {
    serde_json::from_str::<Vec<Correction>>(&row.corrections)
        .map(|c| c.len())
        .unwrap_or(0)
}

/// Runs one assessment answer through the tutor in strict mode, without learner memory, so every
/// run uses the same conditions. Fails rather than storing an unstructured (unusable) result.
pub async fn evaluate(
    llm: &dyn LlmProvider,
    task: &Task,
    answer: &str,
    model: &str,
    now: i64,
) -> Result<AssessmentRow, String> {
    let history = [ChatMessage::new(Role::User, answer)];
    let turn = tutor::run_turn(
        llm,
        &history,
        TutorMode::Writing,
        CorrectionMode::Strict,
        None,
    )
    .await?;
    if !turn.structured {
        return Err(
            "The model did not return a structured review; nothing was stored. Try again.".into(),
        );
    }
    Ok(AssessmentRow {
        task_id: task.id.clone(),
        taken_at: now,
        model: model.to_string(),
        answer: answer.to_string(),
        word_count: word_count(answer) as i64,
        corrections: serde_json::to_string(&turn.corrections).map_err(|e| e.to_string())?,
    })
}

/// Chronological history per task with the change against the previous run of the same task.
pub fn history_text(rows: &[AssessmentRow]) -> String {
    if rows.is_empty() {
        return "No assessments yet. Run `english-agent assessment run`.".into();
    }
    let mut out = String::new();
    for task in tasks() {
        let runs: Vec<&AssessmentRow> = rows.iter().filter(|r| r.task_id == task.id).collect();
        if runs.is_empty() {
            continue;
        }
        out.push_str(&format!("{} ({})\n", task.title, task.id));
        let mut prev: Option<(&AssessmentRow, f64)> = None;
        for r in runs {
            let d = density(correction_count(r), r.word_count as usize);
            let delta = match (d, prev) {
                (Some(d), Some((p, pd))) => {
                    let note = if p.model != r.model {
                        ", model changed: not comparable"
                    } else {
                        ""
                    };
                    format!("  change {:+.1}{note}", d - pd)
                }
                _ => String::new(),
            };
            out.push_str(&format!(
                "  {}  {}  {} words  {} corrections  {} per 100 words{delta}\n",
                &format_utc(r.taken_at)[..10],
                r.model,
                r.word_count,
                correction_count(r),
                d.map_or("n/a".into(), |v| format!("{v:.1}"))
            ));
            if let Some(d) = d {
                prev = Some((r, d));
            }
        }
    }
    out.push_str("\nCounts are corrections suggested by the tutor model: indicative only, not a CEFR level.\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::{BoxFuture, LlmError};

    #[test]
    fn task_file_is_valid_with_unique_ids() {
        let t = tasks();
        assert!(t.len() >= 3);
        let mut ids: Vec<_> = t.iter().map(|x| x.id.clone()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), t.len());
    }

    #[test]
    fn counts_words_and_density() {
        assert_eq!(word_count("  a  b\nc "), 3);
        assert_eq!(density(3, 150), Some(2.0));
        assert_eq!(density(1, 0), None);
    }

    struct Fake(String);
    impl LlmProvider for Fake {
        fn chat<'a>(&'a self, _: &'a [ChatMessage]) -> BoxFuture<'a, Result<String, LlmError>> {
            unreachable!()
        }
        fn chat_json<'a>(
            &'a self,
            _: &'a [ChatMessage],
            _: &'a str,
        ) -> BoxFuture<'a, Result<String, LlmError>> {
            let r = self.0.clone();
            Box::pin(async move { Ok(r) })
        }
    }

    const REVIEW: &str = r#"{"reply":"ok","corrections":[{"original":"I am agree","corrected":"I agree","category":"grammar","explanation":"e","severity":"high"}],"vocabulary":[],"follow_up_question":"","memory_candidates":[]}"#;

    #[tokio::test]
    async fn evaluate_stores_answer_model_words_and_corrections() {
        let task = tasks().remove(0);
        let row = evaluate(&Fake(REVIEW.into()), &task, "I am agree with it", "m1", 42)
            .await
            .unwrap();
        assert_eq!(
            (
                row.task_id.as_str(),
                row.model.as_str(),
                row.word_count,
                row.taken_at
            ),
            (task.id.as_str(), "m1", 5, 42)
        );
        assert_eq!(correction_count(&row), 1);
        assert_eq!(row.answer, "I am agree with it");
    }

    #[tokio::test]
    async fn evaluate_refuses_unstructured_reviews() {
        let task = tasks().remove(0);
        let err = evaluate(&Fake("not json".into()), &task, "x y", "m1", 1)
            .await
            .unwrap_err();
        assert!(err.contains("structured"));
    }

    fn row(task: &str, t: i64, model: &str, words: i64, n: usize) -> AssessmentRow {
        let c = r#"{"original":"a","corrected":"b","category":"grammar","explanation":"e","severity":"low"}"#;
        AssessmentRow {
            task_id: task.into(),
            taken_at: t,
            model: model.into(),
            answer: String::new(),
            word_count: words,
            corrections: format!("[{}]", vec![c; n].join(",")),
        }
    }

    #[test]
    fn history_shows_change_per_task_and_flags_model_switches() {
        let id = tasks()[0].id.clone();
        let text = history_text(&[
            row(&id, 1_796_342_400, "a", 100, 4),
            row(&id, 1_796_342_400 + 86_400, "a", 100, 2),
            row(&id, 1_796_342_400 + 2 * 86_400, "b", 100, 1),
        ]);
        assert!(text.contains("4.0 per 100 words\n"));
        assert!(text.contains("2.0 per 100 words  change -2.0\n"));
        assert!(text.contains("1.0 per 100 words  change -1.0, model changed: not comparable"));
        assert!(text.contains("not a CEFR level"));
        assert!(history_text(&[]).contains("No assessments yet"));
    }
}
