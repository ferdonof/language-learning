use crate::app::{App, Focus, Voice};
use crate::config::VoiceMode;
use crate::stats::{self, StatsView};
use crate::tutor::TutorTurn;
use domain::{Role, TutorMode};
use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap},
    Frame,
};

/// Color of the application: titles, the selected menu option and focused borders.
const ACCENT: Style = Style::new().fg(Color::Cyan);

const MIN_WIDTH: u16 = 40;
const MIN_HEIGHT: u16 = 10;
const SIDEBAR_MIN_WIDTH: u16 = 70;

fn block(title: &str, focused: bool) -> Block<'_> {
    let style = if focused {
        Style::new().fg(Color::Cyan)
    } else {
        Style::new()
    };
    Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(style)
        .title(title)
}

pub fn render(f: &mut Frame, app: &App) {
    let area = f.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        let msg = format!(
            "Terminal too small ({}x{}). Need {MIN_WIDTH}x{MIN_HEIGHT}.",
            area.width, area.height
        );
        f.render_widget(Paragraph::new(msg).wrap(Wrap { trim: true }), area);
        return;
    }

    let input_height = if app.stats_screen() {
        0
    } else {
        (app.input.line_count().min(6) + 2) as u16
    };
    let [header, body, input, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(input_height),
        Constraint::Length(1),
    ])
    .areas(f.area());

    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                " ENGLISH LEARNING AGENT",
                ACCENT.add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!(
                " | Mode: {}{}",
                app.mode().label(),
                voice_mode_label(app)
            )),
        ])),
        header,
    );

    let conv_area = if area.width >= SIDEBAR_MIN_WIDTH {
        let [side, conv] =
            Layout::horizontal([Constraint::Length(24), Constraint::Min(20)]).areas(body);
        render_modes(f, app, side);
        conv
    } else {
        body
    };

    let exercises = app.mode() == TutorMode::Exercises;
    let statistics = app.stats_screen();
    f.render_widget(
        Paragraph::new(if statistics {
            stats_text(app.stats.as_ref(), conv_area.width.saturating_sub(2))
        } else if exercises {
            exercise_text(app)
        } else {
            conversation_text(app)
        })
        .wrap(Wrap { trim: false })
        .scroll((app.scroll, 0))
        .block(block(
            if statistics {
                " Statistics "
            } else if exercises {
                " Exercises "
            } else {
                " Conversation "
            },
            app.focus == Focus::Conversation,
        )),
        conv_area,
    );
    if !statistics {
        render_input(f, app, input);
    }
    f.render_widget(footer_widget(app), footer);

    if app.show_help {
        render_help(f, area);
    }
}

/// Header suffix naming the voice mode, only when voice is available.
fn voice_mode_label(app: &App) -> &'static str {
    match (app.audio_enabled, app.voice_mode) {
        (false, _) => "",
        (true, VoiceMode::Text) => " | Voice: speak-to-text",
        (true, VoiceMode::Speech) => " | Voice: speak-to-speech",
    }
}

/// Footer: errors first, then what the voice side is doing, then the key hints.
fn footer_widget(app: &App) -> Paragraph<'static> {
    if let Some(n) = &app.notice {
        return Paragraph::new(format!(" {n}")).style(Style::new().fg(Color::Red));
    }
    let live = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
    match app.voice {
        Voice::Recording => {
            let secs = app.recording_started.map_or(0, |t| t.elapsed().as_secs());
            return Paragraph::new(format!(
                " ● Recording {}:{:02}  {}  [Esc] Cancel",
                secs / 60,
                secs % 60,
                if app.hold_since.is_some() {
                    "Release the key to transcribe"
                } else {
                    "[F5] Stop and transcribe"
                }
            ))
            .style(Style::new().fg(Color::Red).add_modifier(Modifier::BOLD));
        }
        Voice::Transcribing => {
            return Paragraph::new(" Transcribing...  [Esc] Cancel").style(live);
        }
        Voice::Idle => {}
    }
    if app.speaking {
        return Paragraph::new(" ♪ Speaking...  [F6] or [Esc] Stop").style(live);
    }
    let voice_keys = if app.audio_enabled {
        "  [F5] Record  [F6] Read aloud  [F7] Voice mode"
    } else {
        ""
    };
    Paragraph::new(format!(
        " [Tab] Focus  [Enter] Open  [F1] Help{voice_keys}  [Ctrl+Q] Quit"
    ))
    .style(Style::new().fg(Color::DarkGray))
}

fn conversation_text(app: &App) -> Vec<Line<'static>> {
    let mut lines = vec![
        Line::from(Span::styled(
            "Tutor",
            Style::new().fg(Color::Green).add_modifier(Modifier::BOLD),
        )),
        Line::from("Welcome! Type a message and press Enter to start."),
    ];
    for (i, m) in app.history.iter().enumerate() {
        lines.push(Line::from(""));
        lines.push(match m.role {
            Role::User => Line::from(Span::styled(
                "You",
                Style::new().fg(Color::Blue).add_modifier(Modifier::BOLD),
            )),
            _ => Line::from(Span::styled(
                "Tutor",
                Style::new().fg(Color::Green).add_modifier(Modifier::BOLD),
            )),
        });
        match app.turns.get(i).and_then(|t| t.as_ref()) {
            Some(turn) => lines.extend(turn_lines(turn)),
            None => lines.extend(m.content.lines().map(|l| Line::from(l.to_string()))),
        }
    }
    if app.pending {
        lines.push(Line::from(""));
        lines.push(Line::from("Tutor is thinking... (Ctrl+C to cancel)"));
    }
    lines
}

/// Shades of the activity grid, from no activity to a lot (the same greens GitHub uses).
const GRID_COLORS: [Color; 5] = [
    Color::Rgb(48, 54, 61),
    Color::Rgb(14, 68, 41),
    Color::Rgb(0, 109, 50),
    Color::Rgb(38, 166, 65),
    Color::Rgb(57, 211, 83),
];
const GRID_LABEL_WIDTH: usize = 5;

fn heading(text: &str) -> Line<'static> {
    Line::from(Span::styled(
        text.to_string(),
        ACCENT.add_modifier(Modifier::BOLD),
    ))
}

fn days(n: u32) -> String {
    format!("{n} day{}", if n == 1 { "" } else { "s" })
}

/// The Statistics screen: streaks, the activity grid and the totals.
fn stats_text(view: Option<&StatsView>, width: u16) -> Vec<Line<'static>> {
    let Some(v) = view else {
        return vec![Line::from("Loading statistics...")];
    };
    let dim = Style::new().fg(Color::DarkGray);
    let strong = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
    let mut lines = vec![
        heading("Streak"),
        Line::from(vec![
            Span::raw("  Current  "),
            Span::styled(days(v.current_streak), strong),
            Span::raw("    Longest  "),
            Span::styled(days(v.longest_streak), strong),
            Span::raw("    Active days  "),
            Span::styled(v.active_days.to_string(), strong),
        ]),
        Line::from(""),
        heading("Activity"),
    ];
    lines.extend(heatmap_lines(v, width));

    let all = &v.all_time;
    lines.push(Line::from(""));
    lines.push(heading("Classes"));
    lines.push(Line::from(format!(
        "  Sessions {}   Messages you sent {}   Words {}   Corrections received {}",
        all.sessions, all.learner_messages, all.learner_words, all.corrections
    )));
    let rate =
        |s: &crate::progress::Stats| s.rate().map_or("n/a".to_string(), |r| format!("{r:.1}"));
    lines.push(Line::from(format!(
        "  Corrections per 100 words: last 7 days {}, before that {} (lower is better)",
        rate(&v.last_7_days),
        rate(&v.previous_7_days)
    )));
    if !all.by_category.is_empty() {
        let mut top: Vec<_> = all.by_category.iter().collect();
        top.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let top: Vec<String> = top
            .iter()
            .take(4)
            .map(|(k, n)| format!("{k} {n}"))
            .collect();
        lines.push(Line::from(format!("  Most corrected: {}", top.join(", "))));
    }

    lines.push(Line::from(""));
    lines.push(heading("Exercises"));
    lines.push(Line::from(format!(
        "  In the queue {}   Due now {}   Answers {}   Accuracy {}",
        v.exercises_total,
        v.exercises_due,
        v.exercise_attempts,
        v.exercise_accuracy()
            .map_or("n/a".to_string(), |a| format!("{a:.0}%"))
    )));
    lines.push(Line::from(""));
    lines.push(heading("Assessments"));
    lines.push(Line::from(format!("  Taken {}", v.assessments)));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "A day counts when you sent a message, took an assessment or practised an exercise. \
         For exercises only the latest practice of each one is stored.",
        dim,
    )));
    lines
}

/// Month names, seven weekday rows and a legend, like the contribution graph on GitHub.
fn heatmap_lines(v: &StatsView, width: u16) -> Vec<Line<'static>> {
    let weeks = ((width as usize).saturating_sub(GRID_LABEL_WIDTH + 1) / 2).clamp(4, 53);
    let grid = stats::heatmap(&v.counts, v.today, weeks);

    let mut months = vec![' '; weeks * 2 + 3];
    let (mut previous, mut free_from) = (0, 0);
    for (i, week) in grid.iter().enumerate() {
        let month = crate::store::civil_from_days(week.monday).1;
        if month != previous {
            if i * 2 >= free_from {
                for (k, ch) in stats::month_name(month).chars().enumerate() {
                    months[i * 2 + k] = ch;
                }
                free_from = i * 2 + 4;
            }
            previous = month;
        }
    }
    let dim = Style::new().fg(Color::DarkGray);
    let mut lines = vec![Line::from(Span::styled(
        format!(
            "{}{}",
            " ".repeat(GRID_LABEL_WIDTH),
            months.iter().collect::<String>().trim_end()
        ),
        dim,
    ))];
    for (row, label) in ["Mon", "", "Wed", "", "Fri", "", ""].iter().enumerate() {
        let mut spans = vec![Span::styled(
            format!("{label:<w$}", w = GRID_LABEL_WIDTH),
            dim,
        )];
        for week in &grid {
            spans.push(match week.cells[row] {
                Some(level) => Span::styled("■ ", Style::new().fg(GRID_COLORS[usize::from(level)])),
                None => Span::raw("  "),
            });
        }
        lines.push(Line::from(spans));
    }
    let mut legend = vec![
        Span::raw(" ".repeat(GRID_LABEL_WIDTH)),
        Span::styled("Less ", dim),
    ];
    legend.extend(
        GRID_COLORS
            .iter()
            .map(|c| Span::styled("■ ", Style::new().fg(*c))),
    );
    legend.push(Span::styled("More", dim));
    lines.push(Line::from(legend));
    lines
}

/// The review screen: progress, the current exercise and, once answered, its result.
fn exercise_text(app: &App) -> Vec<Line<'static>> {
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let dim = Style::new().fg(Color::DarkGray);
    if !app.exercises_loaded {
        return vec![Line::from("Loading exercises...")];
    }
    let total = app.exercises.len();
    let Some(e) = app.exercises.get(app.exercise_pos) else {
        let mut lines = vec![Line::from(Span::styled("Review", bold))];
        if total == 0 {
            lines.push(Line::from("Nothing is due. Come back later."));
            lines.push(Line::from(Span::styled(
                "Create more with `english-agent exercises generate`.",
                dim,
            )));
        } else {
            lines.push(Line::from(format!(
                "Done: {}/{} correct.",
                app.exercises_right, app.exercises_asked
            )));
            lines.push(Line::from(Span::styled(
                "Select the mode again to check for more.",
                dim,
            )));
        }
        return lines;
    };
    let mut lines = vec![
        Line::from(Span::styled(
            format!(
                "Exercise {} of {}  ({})",
                app.exercise_pos + 1,
                total,
                e.kind
            ),
            dim,
        )),
        Line::from(""),
    ];
    lines.extend(
        e.prompt
            .lines()
            .map(|l| Line::from(Span::styled(l.to_string(), bold))),
    );
    match &app.exercise_feedback {
        None => {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Type your answer and press Enter.",
                dim,
            )));
        }
        Some(fb) => {
            lines.push(Line::from(""));
            if fb.correct {
                lines.push(Line::from(Span::styled(
                    "Correct.",
                    Style::new().fg(Color::Green).add_modifier(Modifier::BOLD),
                )));
            } else {
                lines.push(Line::from(Span::styled(
                    "Not quite.",
                    Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
                )));
                lines.push(Line::from(format!("Answer: {}", fb.answer)));
            }
            if !fb.hint.is_empty() {
                lines.push(Line::from(format!("Why: {}", fb.hint)));
            }
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Press Enter for the next one.",
                dim,
            )));
        }
    }
    lines
}

fn turn_lines(turn: &TutorTurn) -> Vec<Line<'static>> {
    let dim = Style::new().fg(Color::DarkGray);
    let mut lines: Vec<Line> = turn
        .reply
        .lines()
        .map(|l| Line::from(l.to_string()))
        .collect();
    if !turn.structured {
        lines.push(Line::styled(
            "(unstructured reply: corrections unavailable)",
            dim,
        ));
    }
    if !turn.corrections.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            "CORRECTIONS",
            Style::new().add_modifier(Modifier::BOLD),
        ));
        for c in &turn.corrections {
            lines.push(Line::from(vec![
                Span::styled("  x ", Style::new().fg(Color::Red)),
                Span::raw(c.original.clone()),
            ]));
            lines.push(Line::from(vec![
                Span::styled("  > ", Style::new().fg(Color::Green)),
                Span::raw(c.corrected.clone()),
            ]));
            lines.push(Line::styled(
                format!(
                    "    {} [{:?} / {:?}]",
                    c.explanation, c.category, c.severity
                ),
                dim,
            ));
        }
    }
    if !turn.follow_up.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            format!("? {}", turn.follow_up),
            Style::new().fg(Color::Cyan),
        ));
    }
    lines
}

fn render_input(f: &mut Frame, app: &App, area: Rect) {
    let visible = area.height.saturating_sub(2) as usize;
    let (row, col) = app.input.cursor();
    // Keep the cursor row inside the visible window.
    let top = (row + 1).saturating_sub(visible);
    let text: Vec<Line> = app
        .input
        .lines()
        .skip(top)
        .take(visible)
        .map(Line::from)
        .collect();
    let title = if app.mode() == TutorMode::Exercises {
        " Answer (Enter check / next) "
    } else {
        " Input (Enter send, Ctrl+J newline) "
    };
    f.render_widget(
        Paragraph::new(text).block(block(title, app.focus == Focus::Input)),
        area,
    );
    if app.focus == Focus::Input && !app.show_help {
        let x = area.x + 1 + (col as u16).min(area.width.saturating_sub(3));
        f.set_cursor_position((x, area.y + 1 + (row - top) as u16));
    }
}

fn render_modes(f: &mut Frame, app: &App, area: Rect) {
    let items: Vec<ListItem> = TutorMode::ALL
        .iter()
        .map(|m| ListItem::new(m.label()))
        .collect();
    let list = List::new(items)
        .block(block(" Modes ", app.focus == Focus::Modes))
        .highlight_symbol("▶ ")
        .highlight_style(ACCENT.add_modifier(Modifier::BOLD));
    let mut state = ListState::default().with_selected(Some(app.mode_index));
    f.render_stateful_widget(list, area, &mut state);
}

fn render_help(f: &mut Frame, area: Rect) {
    let w = area.width.min(54);
    let h = area.height.min(15);
    let popup = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    let lines = vec![
        Line::from("Tab / Shift+Tab  Change focus"),
        Line::from("Up / Down        Choose mode (menu) / scroll"),
        Line::from("Enter            Open the selected mode (menu)"),
        Line::from("PageUp / PageDn  Scroll"),
        Line::from("F1               Toggle help"),
        Line::from("F5 / Ctrl+R      Record, press again to transcribe"),
        Line::from("Hold Right Ctrl  Push-to-talk (audio.push_to_talk_key)"),
        Line::from("F6               Read the last reply aloud / stop"),
        Line::from("F7               Voice: speak-to-text / speak-to-speech"),
        Line::from("Esc              Close dialog / cancel voice"),
        Line::from("Ctrl+Q / Ctrl+C  Quit"),
    ];
    f.render_widget(Clear, popup);
    f.render_widget(Paragraph::new(lines).block(block(" Help ", true)), popup);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tutor::{Category, Correction, Severity};
    use ratatui::{backend::TestBackend, Terminal};

    fn draw(w: u16, h: u16, app: &App) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| render(f, app)).unwrap();
        format!("{}", t.backend())
    }

    #[test]
    fn small_terminal_shows_message() {
        assert!(draw(20, 5, &App::default()).contains("too small"));
    }

    #[test]
    fn wide_terminal_shows_sidebar_and_narrow_hides_it() {
        assert!(draw(100, 24, &App::default()).contains("Modes"));
        assert!(!draw(60, 24, &App::default()).contains("Modes"));
    }

    #[test]
    fn sent_message_and_draft_are_rendered() {
        let mut app = App::default();
        app.history
            .push(domain::ChatMessage::new(Role::User, "I like Rust"));
        for c in "draft".chars() {
            app.input.insert_char(c);
        }
        let out = draw(100, 24, &app);
        assert!(out.contains("I like Rust"));
        assert!(out.contains("draft"));
    }

    fn exercises_app() -> App {
        let mut app = App {
            mode_index: 4,
            ..App::default()
        };
        app.on_exercises_loaded(vec![crate::exercises::Exercise {
            id: 1,
            error_id: "e".into(),
            kind: "fix".into(),
            prompt: "Fix: I am agree".into(),
            answer: "I agree".into(),
            hint: "Agree is a verb".into(),
            box_: 0,
            attempts: 0,
            correct: 0,
            due_at: 0,
        }]);
        app
    }

    #[test]
    fn exercise_screen_shows_prompt_then_result_then_summary() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut app = exercises_app();
        let out = draw(100, 24, &app);
        assert!(out.contains("Exercise 1 of 1") && out.contains("Fix: I am agree"));
        assert!(out.contains("Answer (Enter check"));
        for c in "I am agree".chars() {
            app.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let out = draw(100, 24, &app);
        assert!(out.contains("Not quite.") && out.contains("Answer: I agree"));
        assert!(out.contains("Why: Agree is a verb"));
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(draw(100, 24, &app).contains("Done: 0/1 correct."));
    }

    #[test]
    fn exercise_screen_explains_an_empty_queue() {
        let mut app = App {
            mode_index: 4,
            ..App::default()
        };
        assert!(draw(100, 24, &app).contains("Loading exercises"));
        app.on_exercises_loaded(vec![]);
        let out = draw(100, 24, &app);
        assert!(out.contains("Nothing is due") && out.contains("exercises generate"));
    }

    fn sample_stats() -> StatsView {
        let today = 20_000; // a Wednesday... any day works, the grid is relative to it
        let mut counts = std::collections::BTreeMap::new();
        for d in [today, today - 1, today - 2, today - 40] {
            counts.insert(d, 4);
        }
        counts.insert(today - 10, 12);
        StatsView {
            today,
            counts,
            current_streak: 3,
            longest_streak: 9,
            active_days: 5,
            exercises_total: 12,
            exercises_due: 4,
            exercise_attempts: 10,
            exercise_correct: 7,
            assessments: 2,
            ..StatsView::default()
        }
    }

    #[test]
    fn statistics_screen_shows_streaks_grid_and_totals_without_an_input_box() {
        let mut app = App {
            mode_index: 5,
            ..App::default()
        };
        assert!(draw(110, 40, &app).contains("Loading statistics"));
        app.on_stats_loaded(sample_stats());
        let out = draw(110, 40, &app);
        for text in [
            "Statistics",
            "Current  3 days",
            "Longest  9 days",
            "Active days  5",
            "Mon",
            "Wed",
            "Fri",
            "Less",
            "More",
            "Sessions 0",
            "Accuracy 70%",
            "Due now 4",
            "Taken 2",
        ] {
            assert!(out.contains(text), "missing {text:?} in:\n{out}");
        }
        assert!(!out.contains("Input (Enter send"));
        assert!(out.matches('■').count() > 7 * 20, "the grid is drawn");
    }

    #[test]
    fn the_grid_shades_busy_days_and_leaves_the_future_blank() {
        let v = sample_stats();
        let mut t = Terminal::new(TestBackend::new(110, 40)).unwrap();
        let app = App {
            mode_index: 5,
            stats: Some(v.clone()),
            ..App::default()
        };
        t.draw(|f| render(f, &app)).unwrap();
        let buf = t.backend().buffer();
        let fg_of_squares: std::collections::BTreeSet<String> = buf
            .content()
            .iter()
            .filter(|c| c.symbol() == "■")
            .map(|c| format!("{:?}", c.fg))
            .collect();
        // Five shades plus the legend: at least the empty shade and a busy shade appear.
        assert!(fg_of_squares.len() >= 3, "{fg_of_squares:?}");
        assert!(fg_of_squares.contains(&format!("{:?}", GRID_COLORS[0])));
        assert!(fg_of_squares.contains(&format!("{:?}", GRID_COLORS[4])));
    }

    #[test]
    fn the_selected_menu_option_is_bold_and_colored() {
        let app = App::default();
        let mut t = Terminal::new(TestBackend::new(110, 20)).unwrap();
        t.draw(|f| render(f, &app)).unwrap();
        let buf = t.backend().buffer();
        let row = |y: u16| -> String { (0..110).map(|x| buf[(x, y)].symbol()).collect() };
        let y = (0..20)
            .find(|&y| row(y).contains("▶ Conversation"))
            .unwrap();
        let x = row(y).find("Conversation").unwrap();
        // `find` gives a byte offset; convert it to a column.
        let col = row(y)[..x].chars().count() as u16;
        let cell = &buf[(col, y)];
        assert_eq!(cell.fg, Color::Cyan);
        assert!(cell.modifier.contains(Modifier::BOLD));
        // Other options keep the plain style.
        let y2 = (0..20).find(|&y| row(y).contains("Writing")).unwrap();
        let x2 = row(y2)[..row(y2).find("Writing").unwrap()].chars().count() as u16;
        assert_ne!(buf[(x2, y2)].fg, Color::Cyan);
        assert!(!buf[(x2, y2)].modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn header_names_the_voice_mode_only_when_voice_is_available() {
        let mut app = App::default();
        assert!(!draw(110, 20, &app).contains("Voice:"));
        app.audio_enabled = true;
        assert!(draw(110, 20, &app).contains("Voice: speak-to-text"));
        app.voice_mode = VoiceMode::Speech;
        assert!(draw(110, 20, &app).contains("Voice: speak-to-speech"));
    }

    #[test]
    fn help_popup_renders() {
        let app = App {
            show_help: true,
            ..App::default()
        };
        assert!(draw(100, 24, &app).contains("Toggle help"));
    }

    #[test]
    fn pending_and_notice_are_shown() {
        let app = App {
            pending: true,
            notice: Some("boom".into()),
            ..App::default()
        };
        let out = draw(100, 24, &app);
        assert!(out.contains("thinking"));
        assert!(out.contains("boom"));
    }

    #[test]
    fn structured_turn_shows_original_correction_explanation_and_follow_up() {
        let mut app = App::default();
        app.history
            .push(domain::ChatMessage::new(Role::User, "I am agree"));
        app.turns.push(None);
        app.history
            .push(domain::ChatMessage::new(Role::Assistant, "Nice!"));
        app.turns.push(Some(TutorTurn {
            reply: "Nice point!".into(),
            corrections: vec![Correction {
                original: "I am agree".into(),
                corrected: "I agree".into(),
                category: Category::Grammar,
                explanation: "No 'am' with agree.".into(),
                severity: Severity::High,
            }],
            follow_up: "Why do you think so?".into(),
            vocabulary: vec![],
            structured: true,
        }));
        let out = draw(120, 30, &app);
        for needle in [
            "Nice point!",
            "CORRECTIONS",
            "x I am agree",
            "> I agree",
            "No 'am' with agree.",
            "Grammar / High",
            "? Why do you think so?",
        ] {
            assert!(out.contains(needle), "missing {needle}");
        }
    }

    #[test]
    fn unstructured_turn_is_flagged() {
        let mut app = App::default();
        app.history
            .push(domain::ChatMessage::new(Role::Assistant, "raw"));
        app.turns.push(Some(TutorTurn {
            reply: "raw".into(),
            corrections: vec![],
            follow_up: String::new(),
            vocabulary: vec![],
            structured: false,
        }));
        assert!(draw(120, 30, &app).contains("unstructured reply"));
    }

    #[test]
    fn footer_shows_voice_state_and_key_hints() {
        let off = draw(100, 24, &App::default());
        assert!(!off.contains("[F5]"));
        let on = App {
            audio_enabled: true,
            ..App::default()
        };
        assert!(draw(100, 24, &on).contains("[F5] Record"));
        let rec = App {
            audio_enabled: true,
            voice: Voice::Recording,
            recording_started: Some(std::time::Instant::now()),
            ..App::default()
        };
        let text = draw(100, 24, &rec);
        assert!(
            text.contains("Recording 0:00") && text.contains("[Esc] Cancel"),
            "{text}"
        );
        let busy = App {
            voice: Voice::Transcribing,
            ..App::default()
        };
        assert!(draw(100, 24, &busy).contains("Transcribing"));
        let talking = App {
            speaking: true,
            ..App::default()
        };
        assert!(draw(100, 24, &talking).contains("Speaking"));
    }

    #[test]
    fn errors_win_over_voice_state_in_the_footer() {
        let app = App {
            voice: Voice::Recording,
            notice: Some("no microphone".into()),
            ..App::default()
        };
        let text = draw(100, 24, &app);
        assert!(text.contains("no microphone") && !text.contains("Recording"));
    }

    #[test]
    fn help_lists_the_voice_keys() {
        let app = App {
            show_help: true,
            ..App::default()
        };
        let text = draw(100, 24, &app);
        assert!(text.contains("F5") && text.contains("F6"), "{text}");
    }
}
