//! Statistics screen data: study streaks, a GitHub-style activity grid and summary numbers.
//! Everything here is a plain computation over stored rows, so it is deterministic and testable.
//! Days are local days: `offset` is the local UTC offset in seconds.

use crate::progress::{self, Stats};
use crate::store::Store;
use anyhow::Result;
use std::collections::BTreeMap;

const DAY: i64 = 86_400;

/// Everything the Statistics screen shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StatsView {
    /// Local day number (days since 1970-01-01) of "today".
    pub today: i64,
    /// Activity events per local day.
    pub counts: BTreeMap<i64, u32>,
    pub current_streak: u32,
    pub longest_streak: u32,
    pub active_days: usize,
    pub all_time: Stats,
    pub last_7_days: Stats,
    pub previous_7_days: Stats,
    pub exercises_total: usize,
    pub exercises_due: usize,
    pub exercise_attempts: i64,
    pub exercise_correct: i64,
    pub assessments: usize,
}

impl StatsView {
    /// Share of right exercise answers, if any were given.
    pub fn exercise_accuracy(&self) -> Option<f64> {
        (self.exercise_attempts > 0)
            .then(|| self.exercise_correct as f64 * 100.0 / self.exercise_attempts as f64)
    }
}

/// Reads everything the screen needs from the database.
pub fn load(store: &Store, now: i64, offset: i64) -> Result<StatsView> {
    let counts = day_counts(&store.activity_timestamps()?, offset);
    let today = local_day(now, offset);
    let (current_streak, longest_streak) = streaks(&counts, today);
    let week = 7 * DAY;
    let exercises = store.all_exercises()?;
    Ok(StatsView {
        today,
        current_streak,
        longest_streak,
        active_days: counts.len(),
        all_time: progress::compute(&store.messages_between(0, now + 1)?),
        last_7_days: progress::compute(&store.messages_between(now - week, now + 1)?),
        previous_7_days: progress::compute(&store.messages_between(now - 2 * week, now - week)?),
        exercises_total: exercises.len(),
        exercises_due: exercises.iter().filter(|e| e.due_at <= now).count(),
        exercise_attempts: exercises.iter().map(|e| e.attempts).sum(),
        exercise_correct: exercises.iter().map(|e| e.correct).sum(),
        assessments: store.assessments()?.len(),
        counts,
    })
}

/// Local day number of a unix time.
pub fn local_day(ts: i64, offset: i64) -> i64 {
    (ts + offset).div_euclid(DAY)
}

/// Events per local day.
pub fn day_counts(timestamps: &[i64], offset: i64) -> BTreeMap<i64, u32> {
    let mut counts = BTreeMap::new();
    for &t in timestamps {
        *counts.entry(local_day(t, offset)).or_default() += 1;
    }
    counts
}

/// (current, longest) streak in days. The current streak survives a day without activity yet:
/// if you have not studied today, it counts back from yesterday.
pub fn streaks(counts: &BTreeMap<i64, u32>, today: i64) -> (u32, u32) {
    let mut longest = 0;
    let mut run = 0;
    let mut previous: Option<i64> = None;
    for &day in counts.keys() {
        run = if previous == Some(day - 1) {
            run + 1
        } else {
            1
        };
        longest = longest.max(run);
        previous = Some(day);
    }
    let mut day = if counts.contains_key(&today) {
        today
    } else {
        today - 1
    };
    let mut current = 0;
    while counts.contains_key(&day) {
        current += 1;
        day -= 1;
    }
    (current, longest)
}

/// Monday is 0 and Sunday is 6 (1970-01-01 was a Thursday).
pub fn weekday(day: i64) -> usize {
    (day + 3).rem_euclid(7) as usize
}

/// Shade of a cell, 0 (no activity) to 4 (a lot).
pub fn level(count: u32) -> u8 {
    match count {
        0 => 0,
        1..=2 => 1,
        3..=5 => 2,
        6..=9 => 3,
        _ => 4,
    }
}

/// One column of the grid is a week, Monday to Sunday. `None` marks days that have not happened yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Week {
    /// Day number of the Monday of this week.
    pub monday: i64,
    pub cells: [Option<u8>; 7],
}

/// The last `weeks` weeks ending with the current one, oldest first.
pub fn heatmap(counts: &BTreeMap<i64, u32>, today: i64, weeks: usize) -> Vec<Week> {
    let this_monday = today - weekday(today) as i64;
    (0..weeks)
        .map(|i| {
            let monday = this_monday - 7 * (weeks - 1 - i) as i64;
            let mut cells = [None; 7];
            for (row, cell) in cells.iter_mut().enumerate() {
                let day = monday + row as i64;
                if day <= today {
                    *cell = Some(level(counts.get(&day).copied().unwrap_or(0)));
                }
            }
            Week { monday, cells }
        })
        .collect()
}

/// Local UTC offset of this machine in seconds (0 if it cannot be read).
pub fn local_utc_offset() -> i64 {
    std::process::Command::new("date")
        .arg("+%z")
        .output()
        .ok()
        .and_then(|o| parse_offset(String::from_utf8_lossy(&o.stdout).trim()))
        .unwrap_or(0)
}

/// `+0100` or `-0530` to seconds.
fn parse_offset(s: &str) -> Option<i64> {
    let (sign, digits) = match s.as_bytes().first()? {
        b'+' => (1, &s[1..]),
        b'-' => (-1, &s[1..]),
        _ => return None,
    };
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, m): (i64, i64) = (digits[..2].parse().ok()?, digits[2..].parse().ok()?);
    (h < 24 && m < 60).then_some(sign * (h * 3600 + m * 60))
}

/// Short English month name for 1..=12.
pub fn month_name(month: i64) -> &'static str {
    const NAMES: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    NAMES[(month - 1).clamp(0, 11) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(days: &[i64]) -> BTreeMap<i64, u32> {
        days.iter().map(|&d| (d, 1)).collect()
    }

    #[test]
    fn local_day_follows_the_utc_offset() {
        // 23:30 UTC on day 10 is already day 11 in UTC+1, still day 10 in UTC.
        let ts = 10 * DAY + 23 * 3600 + 1800;
        assert_eq!(local_day(ts, 0), 10);
        assert_eq!(local_day(ts, 3600), 11);
        assert_eq!(local_day(ts, -3600 * 5), 10);
        assert_eq!(local_day(10 * DAY, -1), 9);
    }

    #[test]
    fn day_counts_group_events_by_local_day() {
        let c = day_counts(&[DAY, DAY + 5, 3 * DAY], 0);
        assert_eq!(c.get(&1), Some(&2));
        assert_eq!(c.get(&3), Some(&1));
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn streak_counts_back_from_today_or_from_yesterday() {
        let c = counts(&[7, 8, 9, 10]);
        assert_eq!(streaks(&c, 10), (4, 4));
        // Not studied yet today: the streak is still alive.
        assert_eq!(streaks(&c, 11), (4, 4));
        // A full day without study ends it.
        assert_eq!(streaks(&c, 12), (0, 4));
    }

    #[test]
    fn longest_streak_may_be_an_older_run() {
        let c = counts(&[1, 2, 3, 4, 5, 9, 10]);
        assert_eq!(streaks(&c, 10), (2, 5));
        assert_eq!(streaks(&BTreeMap::new(), 10), (0, 0));
    }

    #[test]
    fn weekday_is_monday_based() {
        assert_eq!(weekday(0), 3); // 1970-01-01 was a Thursday
        assert_eq!(weekday(4), 0); // 1970-01-05 was a Monday
        assert_eq!(weekday(10), 6); // Sunday
        assert_eq!(weekday(-1), 2); // Wednesday 1969-12-31
    }

    #[test]
    fn levels_have_five_shades() {
        let l: Vec<u8> = [0, 1, 2, 3, 5, 6, 9, 10, 99]
            .into_iter()
            .map(level)
            .collect();
        assert_eq!(l, [0, 1, 1, 2, 2, 3, 3, 4, 4]);
    }

    #[test]
    fn heatmap_ends_with_the_current_week_and_hides_the_future() {
        // Day 7 is a Thursday (1970-01-08); its Monday is day 4.
        let c: BTreeMap<i64, u32> = BTreeMap::from([(7, 4), (5, 1)]);
        let grid = heatmap(&c, 7, 3);
        assert_eq!(grid.len(), 3);
        assert_eq!(grid[2].monday, 4);
        assert_eq!(grid[0].monday, -10);
        assert_eq!(
            grid[2].cells,
            [Some(0), Some(1), Some(0), Some(2), None, None, None]
        );
        assert!(grid[0].cells.iter().all(|c| *c == Some(0)));
    }

    #[test]
    fn utc_offsets_parse_or_fall_back() {
        assert_eq!(parse_offset("+0100"), Some(3600));
        assert_eq!(parse_offset("-0530"), Some(-(5 * 3600 + 1800)));
        assert_eq!(parse_offset("+0000"), Some(0));
        for bad in ["", "0100", "+01", "+2500", "+0160", "abc!"] {
            assert_eq!(parse_offset(bad), None, "{bad}");
        }
    }

    #[test]
    fn exercise_accuracy_needs_attempts() {
        let mut v = StatsView::default();
        assert_eq!(v.exercise_accuracy(), None);
        v.exercise_attempts = 8;
        v.exercise_correct = 6;
        assert_eq!(v.exercise_accuracy(), Some(75.0));
    }

    #[test]
    fn load_combines_messages_exercises_and_assessments() {
        use crate::exercises::NewExercise;
        use domain::{ChatMessage, Role};
        let mut store = Store::open_in_memory().unwrap();
        let now = 20 * DAY + 3600;
        let id = store
            .create_session(domain::TutorMode::Writing, now)
            .unwrap();
        let msgs = [ChatMessage::new(Role::User, "I am agree".to_string())];
        // One message today, one yesterday, one three days ago.
        for t in [now, now - DAY, now - 3 * DAY] {
            store
                .add_messages(id, domain::TutorMode::Writing, &msgs, t)
                .unwrap();
        }
        store
            .add_exercise(
                &NewExercise {
                    error_id: "e".into(),
                    kind: "fix",
                    prompt: "p".into(),
                    answer: "a".into(),
                    hint: String::new(),
                },
                now,
            )
            .unwrap();
        store
            .record_exercise_result(1, true, 1, now + DAY, now - 2 * DAY)
            .unwrap();
        let v = load(&store, now, 0).unwrap();
        assert_eq!(v.today, 20);
        assert_eq!(v.active_days, 4); // days 20, 19, 18 (exercise) and 17
        assert_eq!((v.current_streak, v.longest_streak), (4, 4));
        assert_eq!(v.all_time.learner_messages, 3);
        assert_eq!(v.last_7_days.learner_messages, 3);
        assert_eq!(v.previous_7_days.learner_messages, 0);
        assert_eq!((v.exercises_total, v.exercises_due), (1, 0));
        assert_eq!(v.exercise_accuracy(), Some(100.0));
    }

    #[test]
    fn month_names_cover_the_year() {
        assert_eq!(month_name(1), "Jan");
        assert_eq!(month_name(12), "Dec");
    }
}
