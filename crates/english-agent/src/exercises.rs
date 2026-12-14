//! Exercises generated deterministically from recurring errors, plus spaced-repetition
//! scheduling and Anki export. No model is involved: exercises come from stored evidence.

use crate::vault::ErrorNote;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewExercise {
    pub error_id: String,
    pub kind: &'static str,
    pub prompt: String,
    pub answer: String,
    pub hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exercise {
    pub id: i64,
    pub error_id: String,
    pub kind: String,
    pub prompt: String,
    pub answer: String,
    pub hint: String,
    pub box_: i64,
    pub attempts: i64,
    pub correct: i64,
    pub due_at: i64,
}

const DAY: i64 = 86_400;
/// Days until the next review for each Leitner box.
const INTERVAL_DAYS: [i64; 5] = [1, 3, 7, 14, 30];

/// New box and due time after an answer: correct moves up a box, wrong goes back to the first.
pub fn next_schedule(box_: i64, correct: bool, now: i64) -> (i64, i64) {
    let b = if correct {
        (box_ + 1).min(INTERVAL_DAYS.len() as i64 - 1)
    } else {
        0
    };
    (b, now + INTERVAL_DAYS[b as usize] * DAY)
}

fn normalize_answer(s: &str) -> String {
    let unified: String = s
        .chars()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            c => c,
        })
        .collect();
    unified
        .trim()
        .trim_matches(|c: char| matches!(c, '.' | '!' | '?' | '"' | '\'' | ' '))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Lenient comparison: ignores case, extra spaces, quotes and final punctuation.
pub fn check_answer(given: &str, expected: &str) -> bool {
    let g = normalize_answer(given);
    !g.is_empty() && g == normalize_answer(expected)
}

/// The words that changed between the original and the correction, as `(prefix, changed, suffix)`
/// of the corrected sentence. `changed` is empty for pure deletions.
fn changed_span<'a>(
    original: &'a str,
    corrected: &'a str,
) -> (Vec<&'a str>, Vec<&'a str>, Vec<&'a str>) {
    let o: Vec<&str> = original.split_whitespace().collect();
    let c: Vec<&str> = corrected.split_whitespace().collect();
    let mut p = 0;
    while p < o.len() && p < c.len() && o[p] == c[p] {
        p += 1;
    }
    let mut s = 0;
    while s < o.len() - p && s < c.len() - p && o[o.len() - 1 - s] == c[c.len() - 1 - s] {
        s += 1;
    }
    (
        c[..p].to_vec(),
        c[p..c.len() - s].to_vec(),
        c[c.len() - s..].to_vec(),
    )
}

/// Exercises for one error note: always a "fix" exercise, plus a "fill the gap" one when the
/// correction replaced 1-4 words (a pure deletion has nothing to fill).
pub fn generate(note: &ErrorNote) -> Vec<NewExercise> {
    if note.original.trim().is_empty()
        || note.improved.trim().is_empty()
        || note.original.trim() == note.improved.trim()
    {
        return vec![];
    }
    let mut out = vec![NewExercise {
        error_id: note.id.clone(),
        kind: "fix",
        prompt: format!("Correct this sentence: {}", note.original.trim()),
        answer: note.improved.trim().to_string(),
        hint: note.explanation.clone(),
    }];
    let (prefix, changed, suffix) = changed_span(&note.original, &note.improved);
    if (1..=4).contains(&changed.len()) {
        let mut words: Vec<&str> = prefix;
        words.push("____");
        words.extend(suffix);
        out.push(NewExercise {
            error_id: note.id.clone(),
            kind: "fill",
            prompt: format!("Fill the gap: {}", words.join(" ")),
            answer: changed.join(" "),
            hint: note.explanation.clone(),
        });
    }
    out
}

fn html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace(['\t', '\r'], " ")
        .replace('\n', "<br>")
}

/// Anki "Import File" text: tab separated, with header directives so re-importing updates cards
/// (the guid column is the exercise id) instead of duplicating them.
pub fn to_anki(exercises: &[Exercise]) -> String {
    let mut out = String::from("#separator:tab\n#html:true\n#guid column:1\n#tags column:4\n");
    for e in exercises {
        let back = if e.hint.is_empty() {
            html(&e.answer)
        } else {
            format!("{}<br><br>{}", html(&e.answer), html(&e.hint))
        };
        out.push_str(&format!(
            "english-agent-{}\t{}\t{}\t{} {}\n",
            e.id,
            html(&e.prompt),
            back,
            e.kind,
            e.error_id
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(original: &str, improved: &str) -> ErrorNote {
        ErrorNote {
            id: "err-x".into(),
            original: original.into(),
            improved: improved.into(),
            explanation: "Because.".into(),
            occurrences: 2,
            status: "needs-practice".into(),
        }
    }

    #[test]
    fn replacement_gets_fix_and_fill_exercises() {
        let ex = generate(&note(
            "I am working in a new feature",
            "I am working on a new feature",
        ));
        assert_eq!(ex.len(), 2);
        assert_eq!(
            (ex[0].kind, ex[0].answer.as_str()),
            ("fix", "I am working on a new feature")
        );
        assert!(ex[0].prompt.ends_with("I am working in a new feature"));
        assert_eq!(
            (ex[1].kind, ex[1].prompt.as_str(), ex[1].answer.as_str()),
            (
                "fill",
                "Fill the gap: I am working ____ a new feature",
                "on"
            )
        );
    }

    #[test]
    fn pure_deletion_or_huge_rewrite_has_no_fill_and_noop_has_nothing() {
        assert_eq!(
            generate(&note(
                "we discussed about the plan",
                "we discussed the plan"
            ))
            .len(),
            1
        );
        assert_eq!(generate(&note("a b c d e f g", "x y z w v u t")).len(), 1);
        assert!(generate(&note("same", "same")).is_empty());
        assert!(generate(&note("", "x")).is_empty());
    }

    #[test]
    fn answers_are_compared_leniently() {
        assert!(check_answer("  i work on it! ", "I work on it."));
        assert!(check_answer("\u{201C}I\u{2019}m fine\u{201D}", "I'm fine"));
        assert!(!check_answer("I work in it", "I work on it"));
        assert!(!check_answer("", ""));
    }

    #[test]
    fn leitner_boxes_move_up_on_success_and_reset_on_failure() {
        let now = 1_000;
        assert_eq!(next_schedule(0, true, now), (1, now + 3 * DAY));
        assert_eq!(next_schedule(4, true, now), (4, now + 30 * DAY));
        assert_eq!(next_schedule(3, false, now), (0, now + DAY));
    }

    #[test]
    fn anki_export_has_directives_stable_guid_and_escaped_fields() {
        let e = Exercise {
            id: 7,
            error_id: "err-x".into(),
            kind: "fix".into(),
            prompt: "Correct: a <b>\tc".into(),
            answer: "a & b".into(),
            hint: "line1\nline2".into(),
            box_: 0,
            attempts: 0,
            correct: 0,
            due_at: 0,
        };
        let out = to_anki(&[e]);
        let mut lines = out.lines();
        assert_eq!(
            lines.by_ref().take(4).collect::<Vec<_>>(),
            [
                "#separator:tab",
                "#html:true",
                "#guid column:1",
                "#tags column:4"
            ]
        );
        let row: Vec<&str> = lines.next().unwrap().split('\t').collect();
        assert_eq!(row.len(), 4);
        assert_eq!(row[0], "english-agent-7");
        assert_eq!(row[1], "Correct: a &lt;b&gt; c");
        assert_eq!(row[2], "a &amp; b<br><br>line1<br>line2");
        assert_eq!(row[3], "fix err-x");
    }
}
