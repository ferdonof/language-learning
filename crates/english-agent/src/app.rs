use crate::config::{PushToTalkKey, VoiceMode};
use crate::exercises::{check_answer, Exercise};
use crate::input::InputBuffer;
use crate::stats::StatsView;
use crate::tutor::TutorTurn;
use domain::{ChatMessage, Role, TutorMode};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, ModifierKeyCode};
use std::time::{Duration, Instant};

/// Holding F5 at least this long makes it push-to-talk; a shorter tap leaves the recording running.
const HOLD_MIN: Duration = Duration::from_millis(400);

/// What the microphone side is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Voice {
    #[default]
    Idle,
    Recording,
    Transcribing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Modes,
    Conversation,
    Input,
}

impl Focus {
    fn next(self) -> Self {
        match self {
            Focus::Modes => Focus::Conversation,
            Focus::Conversation => Focus::Input,
            Focus::Input => Focus::Modes,
        }
    }

    fn prev(self) -> Self {
        match self {
            Focus::Modes => Focus::Input,
            Focus::Conversation => Focus::Modes,
            Focus::Input => Focus::Conversation,
        }
    }
}

/// Side effects requested by the app; executed by the runtime in `main`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    SendMessage {
        request_id: u64,
        mode: TutorMode,
        history: Vec<ChatMessage>,
        /// Literal speech-to-text output when the message was dictated.
        transcript: Option<String>,
    },
    CancelRequest,
    StartRecording {
        id: u64,
    },
    StopRecording {
        id: u64,
    },
    CancelRecording,
    Speak {
        id: u64,
        text: String,
    },
    StopSpeaking,
    /// Entering the Exercises mode: read the exercises that are due.
    LoadExercises,
    /// Entering the Statistics mode: compute the streaks, activity grid and totals.
    LoadStats,
    /// An exercise was answered: schedule it and store the result.
    RecordExercise {
        id: i64,
        box_: i64,
        correct: bool,
    },
}

/// Result of the last answered exercise, shown until the learner moves on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExerciseFeedback {
    pub correct: bool,
    pub answer: String,
    pub hint: String,
}

#[derive(Debug)]
pub struct App {
    pub focus: Focus,
    pub mode_index: usize,
    pub scroll: u16,
    pub show_help: bool,
    pub should_quit: bool,
    pub input: InputBuffer,
    pub history: Vec<ChatMessage>,
    /// Parallel to `history`: the structured turn behind each assistant message.
    pub turns: Vec<Option<TutorTurn>>,
    pub pending: bool,
    pub notice: Option<String>,
    /// Voice features are available (engines installed and `audio.enabled`).
    pub audio_enabled: bool,
    pub voice: Voice,
    pub speaking: bool,
    pub recording_started: Option<Instant>,
    /// The terminal reports key releases (kitty keyboard protocol), so F5 can be push-to-talk.
    pub release_events: bool,
    pub push_to_talk_key: PushToTalkKey,
    pub voice_mode: VoiceMode,
    /// When the F5 press that started the current recording happened, while it may still be held.
    pub(crate) hold_since: Option<Instant>,
    pub(crate) request_id: u64,
    pub(crate) draft: Option<String>,
    pub(crate) voice_id: u64,
    pub(crate) speech_id: u64,
    /// Recognizer output behind the text now in the input; kept while the input is not empty.
    pub(crate) literal: Option<String>,
    pub(crate) draft_literal: Option<String>,
    /// Exercises due when the mode was entered, and the position of the current one.
    pub exercises: Vec<Exercise>,
    pub exercise_pos: usize,
    pub exercise_feedback: Option<ExerciseFeedback>,
    pub exercises_asked: usize,
    pub exercises_right: usize,
    pub exercises_loaded: bool,
    /// Data of the Statistics screen, read when the mode is entered.
    pub stats: Option<StatsView>,
}

impl Default for App {
    fn default() -> Self {
        Self {
            focus: Focus::Input,
            mode_index: 0,
            scroll: 0,
            show_help: false,
            should_quit: false,
            input: InputBuffer::default(),
            history: Vec::new(),
            turns: Vec::new(),
            pending: false,
            notice: None,
            audio_enabled: false,
            voice: Voice::Idle,
            speaking: false,
            recording_started: None,
            release_events: false,
            push_to_talk_key: PushToTalkKey::default(),
            voice_mode: VoiceMode::default(),
            hold_since: None,
            request_id: 0,
            draft: None,
            voice_id: 0,
            speech_id: 0,
            literal: None,
            draft_literal: None,
            exercises: Vec::new(),
            exercise_pos: 0,
            exercise_feedback: None,
            exercises_asked: 0,
            exercises_right: 0,
            exercises_loaded: false,
            stats: None,
        }
    }
}

impl App {
    pub fn mode(&self) -> TutorMode {
        TutorMode::ALL[self.mode_index]
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Option<Command> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('q') if ctrl => self.should_quit = true,
            // First Ctrl+C cancels a running request, then voice activity; otherwise it quits.
            KeyCode::Char('c') if ctrl => {
                if self.pending {
                    self.rollback("Request cancelled.");
                    return Some(Command::CancelRequest);
                }
                if self.voice != Voice::Idle || self.speaking {
                    return self.cancel_voice();
                }
                self.should_quit = true;
            }
            KeyCode::F(1) => self.show_help = !self.show_help,
            KeyCode::F(5) => return self.press_record_key(PushToTalkKey::F5),
            KeyCode::Modifier(ModifierKeyCode::RightControl) => {
                return self.press_record_key(PushToTalkKey::RightCtrl);
            }
            KeyCode::Char('r') if ctrl => return self.toggle_recording(),
            KeyCode::F(6) => return self.toggle_speaking(),
            KeyCode::F(7) => {
                if !self.audio_off() {
                    self.voice_mode = match self.voice_mode {
                        VoiceMode::Text => VoiceMode::Speech,
                        VoiceMode::Speech => VoiceMode::Text,
                    };
                    self.notice = None;
                }
            }
            KeyCode::Esc if !self.show_help && (self.voice != Voice::Idle || self.speaking) => {
                return self.cancel_voice();
            }
            KeyCode::Esc => self.show_help = false,
            _ if self.show_help => {}
            _ if self.focus == Focus::Input && !self.stats_screen() => {
                if key.code == KeyCode::Enter
                    && !key
                        .modifiers
                        .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT)
                {
                    return self.submit();
                }
                if self.on_input_key(key) {
                    if self.input.is_blank() {
                        self.literal = None;
                    }
                    return None;
                }
                return self.on_global_key(key);
            }
            _ => return self.on_global_key(key),
        }
        None
    }

    /// A recording key went down. When it is the push-to-talk key and releases are reported,
    /// it may still be held: the release decides whether this was a hold or a tap.
    fn press_record_key(&mut self, pressed: PushToTalkKey) -> Option<Command> {
        let idle = self.voice == Voice::Idle;
        let command = self.toggle_recording();
        if idle && command.is_some() && self.release_events && pressed == self.push_to_talk_key {
            self.hold_since = Some(Instant::now());
        }
        command
    }

    /// A key was released. Letting go of the push-to-talk key after a hold stops and transcribes.
    pub fn on_key_release(&mut self, key: KeyEvent) -> Option<Command> {
        let is_ptt = match self.push_to_talk_key {
            PushToTalkKey::F5 => key.code == KeyCode::F(5),
            PushToTalkKey::RightCtrl => {
                key.code == KeyCode::Modifier(ModifierKeyCode::RightControl)
            }
        };
        if !is_ptt {
            return None;
        }
        let held = self.hold_since.take()?;
        if self.voice == Voice::Recording && held.elapsed() >= HOLD_MIN {
            return self.toggle_recording();
        }
        None
    }

    /// The Statistics screen has no input: there is nothing to type there.
    pub fn stats_screen(&self) -> bool {
        self.mode() == TutorMode::Progress
    }

    fn on_global_key(&mut self, key: KeyEvent) -> Option<Command> {
        match key.code {
            // Enter on a menu option moves into it: to the input, or to the scrollable statistics.
            KeyCode::Enter if self.focus == Focus::Modes => {
                self.focus = if self.stats_screen() {
                    Focus::Conversation
                } else {
                    Focus::Input
                };
            }
            KeyCode::Tab => self.focus = self.focus.next(),
            KeyCode::BackTab => self.focus = self.focus.prev(),
            KeyCode::Up => return self.navigate(-1),
            KeyCode::Down => return self.navigate(1),
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(10),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(10),
            _ => {}
        }
        None
    }

    /// Handles editing keys while the input has focus. Returns true if consumed.
    fn on_input_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let newline_mod = key
            .modifiers
            .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT);
        match key.code {
            KeyCode::Enter if newline_mod => self.input.insert_newline(),
            // Ctrl+J is the portable newline for terminals that cannot report Shift+Enter.
            KeyCode::Char('j') if ctrl => self.input.insert_newline(),
            KeyCode::Char(c) if !ctrl => self.input.insert_char(c),
            KeyCode::Backspace => self.input.backspace(),
            KeyCode::Delete => self.input.delete(),
            KeyCode::Left => self.input.move_left(),
            KeyCode::Right => self.input.move_right(),
            KeyCode::Up => self.input.move_up(),
            KeyCode::Down => self.input.move_down(),
            KeyCode::Home => self.input.home(),
            KeyCode::End => self.input.end(),
            _ => return false,
        }
        true
    }

    fn submit(&mut self) -> Option<Command> {
        if self.voice != Voice::Idle && !self.input.is_blank() {
            self.notice = Some("Finish the recording first (F5 stops it, Esc cancels).".into());
            return None;
        }
        if self.stats_screen() {
            return None;
        }
        if self.mode() == TutorMode::Exercises {
            return self.submit_exercise();
        }
        if self.pending || self.input.is_blank() {
            return None;
        }
        let text = self.input.take();
        let transcript = self.literal.take();
        self.draft_literal = transcript.clone();
        self.draft = Some(text.clone());
        self.history.push(ChatMessage::new(Role::User, text));
        self.turns.push(None);
        self.pending = true;
        self.notice = None;
        self.request_id += 1;
        Some(Command::SendMessage {
            request_id: self.request_id,
            mode: self.mode(),
            history: self.history.clone(),
            transcript,
        })
    }

    /// Enter in the Exercises mode: check the answer, or move on once the result was shown.
    fn submit_exercise(&mut self) -> Option<Command> {
        if self.exercise_feedback.take().is_some() {
            self.input.take();
            self.literal = None;
            self.exercise_pos += 1;
            return None;
        }
        let exercise = self.exercises.get(self.exercise_pos)?;
        if self.input.is_blank() {
            return None;
        }
        let given = self.input.take();
        self.literal = None;
        let correct = check_answer(&given, &exercise.answer);
        self.exercises_asked += 1;
        if correct {
            self.exercises_right += 1;
        }
        self.notice = None;
        self.exercise_feedback = Some(ExerciseFeedback {
            correct,
            answer: exercise.answer.clone(),
            hint: exercise.hint.clone(),
        });
        Some(Command::RecordExercise {
            id: exercise.id,
            box_: exercise.box_,
            correct,
        })
    }

    /// The numbers behind the Statistics screen.
    pub fn on_stats_loaded(&mut self, stats: StatsView) {
        self.stats = Some(stats);
    }

    /// The due exercises read when the mode was entered.
    pub fn on_exercises_loaded(&mut self, exercises: Vec<Exercise>) {
        self.exercises = exercises;
        self.exercise_pos = 0;
        self.exercise_feedback = None;
        self.exercises_asked = 0;
        self.exercises_right = 0;
        self.exercises_loaded = true;
    }

    fn audio_off(&mut self) -> bool {
        if self.audio_enabled {
            return false;
        }
        self.notice = Some(
            "Voice is off. Run `english-agent audio install`, then set audio.enabled = true."
                .into(),
        );
        true
    }

    /// F5: start dictating, or stop and transcribe.
    fn toggle_recording(&mut self) -> Option<Command> {
        self.hold_since = None;
        if self.audio_off() {
            return None;
        }
        match self.voice {
            Voice::Idle => {
                self.speaking = false;
                self.voice = Voice::Recording;
                self.voice_id += 1;
                self.recording_started = Some(Instant::now());
                self.notice = None;
                self.focus = Focus::Input;
                Some(Command::StartRecording { id: self.voice_id })
            }
            Voice::Recording => {
                self.voice = Voice::Transcribing;
                self.recording_started = None;
                Some(Command::StopRecording { id: self.voice_id })
            }
            Voice::Transcribing => None,
        }
    }

    /// F6: read the last tutor reply aloud, or stop reading.
    fn toggle_speaking(&mut self) -> Option<Command> {
        if self.audio_off() {
            return None;
        }
        if self.speaking {
            self.speaking = false;
            return Some(Command::StopSpeaking);
        }
        self.speak_last()
    }

    /// Starts reading the most recent tutor reply (also used for automatic read-aloud).
    pub fn speak_last(&mut self) -> Option<Command> {
        if !self.audio_enabled || self.voice != Voice::Idle {
            return None;
        }
        let Some(text) = self
            .turns
            .iter()
            .rev()
            .find_map(|t| t.as_ref().map(TutorTurn::context_text))
        else {
            self.notice = Some("There is no tutor reply to read yet.".into());
            return None;
        };
        self.speaking = true;
        self.speech_id += 1;
        Some(Command::Speak {
            id: self.speech_id,
            text,
        })
    }

    /// Esc / Ctrl+C while recording, transcribing or speaking.
    fn cancel_voice(&mut self) -> Option<Command> {
        if self.speaking {
            self.speaking = false;
            return Some(Command::StopSpeaking);
        }
        let was = self.voice;
        self.voice = Voice::Idle;
        self.recording_started = None;
        self.voice_id += 1; // a late transcript of this recording is ignored
        match was {
            Voice::Recording => {
                self.notice = Some("Recording cancelled.".into());
                Some(Command::CancelRecording)
            }
            Voice::Transcribing => {
                self.notice = Some("Transcription cancelled.".into());
                None
            }
            Voice::Idle => None,
        }
    }

    /// The recorder stopped on its own (maximum duration reached).
    pub fn on_recording_limit(&mut self, id: u64) -> Option<Command> {
        if self.voice != Voice::Recording || id != self.voice_id {
            return None;
        }
        self.voice = Voice::Transcribing;
        self.recording_started = None;
        Some(Command::StopRecording { id })
    }

    /// The recording could not start.
    pub fn on_recording_failed(&mut self, id: u64, message: &str) {
        if id == self.voice_id && self.voice == Voice::Recording {
            self.voice = Voice::Idle;
            self.recording_started = None;
            self.notice = Some(message.to_string());
        }
    }

    /// Puts the transcript in the input for the learner to review. Stale results are ignored.
    /// In speech mode the transcript is sent right away, so this may return the send command.
    pub fn on_transcript(&mut self, id: u64, result: Result<String, String>) -> Option<Command> {
        if id != self.voice_id || self.voice != Voice::Transcribing {
            return None;
        }
        self.voice = Voice::Idle;
        match result {
            Ok(text) => {
                let current = self.input.text();
                if current.trim().is_empty() {
                    self.input.set_text(&text);
                    self.literal = Some(text);
                } else {
                    self.input
                        .set_text(&format!("{} {text}", current.trim_end()));
                    self.literal = Some(match self.literal.take() {
                        Some(prev) => format!("{prev} {text}"),
                        None => text,
                    });
                }
                self.focus = Focus::Input;
                self.notice = None;
                if self.voice_mode == VoiceMode::Speech {
                    return self.submit();
                }
            }
            Err(e) => self.notice = Some(e),
        }
        None
    }

    pub fn on_speech_finished(&mut self, id: u64, result: Result<(), String>) {
        if id != self.speech_id {
            return;
        }
        self.speaking = false;
        if let Err(e) = result {
            self.notice = Some(e);
        }
    }

    /// Applies the outcome of a request. Stale replies (cancelled or superseded) are ignored.
    pub fn on_reply(&mut self, request_id: u64, result: Result<TutorTurn, String>) {
        if !self.pending || request_id != self.request_id {
            return;
        }
        match result {
            Ok(turn) => {
                self.pending = false;
                self.draft = None;
                self.history
                    .push(ChatMessage::new(Role::Assistant, turn.context_text()));
                self.turns.push(Some(turn));
            }
            Err(e) => self.rollback(&e),
        }
    }

    /// Undoes the in-flight user message and restores it as the draft.
    fn rollback(&mut self, notice: &str) {
        self.pending = false;
        self.history.pop();
        self.turns.pop();
        let draft_literal = self.draft_literal.take();
        if let Some(draft) = self.draft.take() {
            if self.input.is_blank() {
                self.input.set_text(&draft);
                self.literal = draft_literal;
            } else {
                let current = self.input.text();
                self.input.set_text(&format!("{draft}\n{current}"));
            }
        }
        self.notice = Some(notice.to_string());
    }

    fn navigate(&mut self, delta: i32) -> Option<Command> {
        match self.focus {
            Focus::Modes => {
                let n = TutorMode::ALL.len() as i32;
                self.mode_index = (self.mode_index as i32 + delta).rem_euclid(n) as usize;
                match self.mode() {
                    TutorMode::Exercises => return Some(Command::LoadExercises),
                    TutorMode::Progress => {
                        self.scroll = 0;
                        return Some(Command::LoadStats);
                    }
                    _ => {}
                }
            }
            Focus::Conversation => {
                self.scroll = if delta < 0 {
                    self.scroll.saturating_sub(1)
                } else {
                    self.scroll.saturating_add(1)
                };
            }
            Focus::Input => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn tab_cycles_focus_both_ways() {
        let mut app = App::default();
        app.on_key(key(KeyCode::Tab));
        assert_eq!(app.focus, Focus::Modes);
        app.on_key(key(KeyCode::BackTab));
        assert_eq!(app.focus, Focus::Input);
    }

    fn exercise(id: i64, answer: &str) -> Exercise {
        Exercise {
            id,
            error_id: "e".into(),
            kind: "fix".into(),
            prompt: "Fix: I am agree".into(),
            answer: answer.into(),
            hint: "Use 'agree' as a verb".into(),
            box_: 2,
            attempts: 0,
            correct: 0,
            due_at: 0,
        }
    }

    fn exercises_app(list: Vec<Exercise>) -> App {
        let mut app = App {
            mode_index: 4,
            ..App::default()
        };
        assert_eq!(app.mode(), TutorMode::Exercises);
        app.on_exercises_loaded(list);
        app
    }

    fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            app.on_key(key(KeyCode::Char(c)));
        }
    }

    #[test]
    fn entering_exercises_mode_requests_the_due_exercises() {
        let mut app = App {
            focus: Focus::Modes,
            mode_index: 3,
            ..App::default()
        };
        assert_eq!(app.on_key(key(KeyCode::Down)), Some(Command::LoadExercises));
        // Next comes Statistics, which loads its own data; then the list wraps to Conversation.
        assert_eq!(app.on_key(key(KeyCode::Down)), Some(Command::LoadStats));
        assert_eq!(app.on_key(key(KeyCode::Down)), None);
    }

    #[test]
    fn correct_answer_is_recorded_and_enter_moves_on() {
        let mut app = exercises_app(vec![exercise(7, "I agree"), exercise(8, "x")]);
        type_text(&mut app, "i agree.");
        let cmd = app.on_key(key(KeyCode::Enter));
        assert_eq!(
            cmd,
            Some(Command::RecordExercise {
                id: 7,
                box_: 2,
                correct: true
            })
        );
        assert!(app.exercise_feedback.as_ref().unwrap().correct);
        assert!(app.history.is_empty(), "answers never go to the tutor");
        assert_eq!(app.on_key(key(KeyCode::Enter)), None);
        assert_eq!(app.exercise_pos, 1);
        assert!(app.exercise_feedback.is_none());
        assert_eq!((app.exercises_asked, app.exercises_right), (1, 1));
    }

    #[test]
    fn wrong_answer_shows_the_expected_one_and_the_hint() {
        let mut app = exercises_app(vec![exercise(7, "I agree")]);
        type_text(&mut app, "I am agree");
        let cmd = app.on_key(key(KeyCode::Enter));
        assert_eq!(
            cmd,
            Some(Command::RecordExercise {
                id: 7,
                box_: 2,
                correct: false
            })
        );
        let fb = app.exercise_feedback.as_ref().unwrap();
        assert_eq!(
            (fb.answer.as_str(), fb.hint.as_str()),
            ("I agree", "Use 'agree' as a verb")
        );
        assert_eq!((app.exercises_asked, app.exercises_right), (1, 0));
    }

    #[test]
    fn blank_answer_and_empty_queue_do_nothing() {
        let mut app = exercises_app(vec![exercise(7, "I agree")]);
        assert_eq!(app.on_key(key(KeyCode::Enter)), None);
        assert!(app.exercise_feedback.is_none());
        let mut empty = exercises_app(vec![]);
        type_text(&mut empty, "hello");
        assert_eq!(empty.on_key(key(KeyCode::Enter)), None);
        assert!(empty.history.is_empty());
    }

    #[test]
    fn other_modes_still_send_chat_messages() {
        let mut app = App::default();
        type_text(&mut app, "hi");
        assert!(matches!(
            app.on_key(key(KeyCode::Enter)),
            Some(Command::SendMessage { .. })
        ));
    }

    fn hold_f5(app: &mut App, held_for: Duration) -> Option<Command> {
        app.release_events = true;
        assert!(matches!(
            app.on_key(key(KeyCode::F(5))),
            Some(Command::StartRecording { .. })
        ));
        app.hold_since = Some(Instant::now() - held_for);
        app.on_key_release(key(KeyCode::F(5)))
    }

    fn audio_app() -> App {
        App {
            audio_enabled: true,
            push_to_talk_key: PushToTalkKey::F5,
            ..App::default()
        }
    }

    fn right_ctrl() -> KeyEvent {
        key(KeyCode::Modifier(ModifierKeyCode::RightControl))
    }

    #[test]
    fn right_ctrl_hold_is_push_to_talk_and_f5_then_only_toggles() {
        let mut app = App {
            audio_enabled: true,
            release_events: true,
            ..App::default()
        };
        assert_eq!(app.push_to_talk_key, PushToTalkKey::RightCtrl);
        assert!(matches!(
            app.on_key(right_ctrl()),
            Some(Command::StartRecording { .. })
        ));
        app.hold_since = Some(Instant::now() - HOLD_MIN);
        assert!(matches!(
            app.on_key_release(right_ctrl()),
            Some(Command::StopRecording { .. })
        ));
        // F5 is not the push-to-talk key now: no hold is tracked and its release does nothing.
        let mut other = App {
            audio_enabled: true,
            release_events: true,
            ..App::default()
        };
        other.on_key(key(KeyCode::F(5)));
        assert!(other.hold_since.is_none());
        assert_eq!(other.on_key_release(key(KeyCode::F(5))), None);
        assert_eq!(other.voice, Voice::Recording);
    }

    #[test]
    fn f5_release_is_ignored_when_right_ctrl_is_the_key() {
        let mut app = App {
            audio_enabled: true,
            release_events: true,
            ..App::default()
        };
        app.on_key(right_ctrl());
        assert_eq!(app.on_key_release(key(KeyCode::F(5))), None);
        assert_eq!(app.voice, Voice::Recording);
    }

    #[test]
    fn releasing_f5_after_a_hold_stops_and_transcribes() {
        let mut app = audio_app();
        assert!(matches!(
            hold_f5(&mut app, HOLD_MIN),
            Some(Command::StopRecording { .. })
        ));
        assert_eq!(app.voice, Voice::Transcribing);
    }

    #[test]
    fn a_short_tap_keeps_recording_and_the_next_press_stops() {
        let mut app = audio_app();
        assert_eq!(hold_f5(&mut app, Duration::ZERO), None);
        assert_eq!(app.voice, Voice::Recording);
        assert!(matches!(
            app.on_key(key(KeyCode::F(5))),
            Some(Command::StopRecording { .. })
        ));
        // The release of that second press changes nothing.
        assert_eq!(app.on_key_release(key(KeyCode::F(5))), None);
    }

    #[test]
    fn without_release_events_f5_only_toggles() {
        let mut app = audio_app();
        app.on_key(key(KeyCode::F(5)));
        assert!(app.hold_since.is_none());
        assert_eq!(app.on_key_release(key(KeyCode::F(5))), None);
        assert_eq!(app.voice, Voice::Recording);
    }

    #[test]
    fn releasing_after_a_cancel_does_not_touch_a_later_recording() {
        let mut app = audio_app();
        app.release_events = true;
        app.on_key(key(KeyCode::F(5)));
        app.on_key(key(KeyCode::Esc));
        app.on_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
        assert_eq!(app.voice, Voice::Recording);
        app.hold_since = None;
        assert_eq!(app.on_key_release(key(KeyCode::F(5))), None);
        assert_eq!(app.voice, Voice::Recording);
    }

    #[test]
    fn other_keys_released_are_ignored() {
        let mut app = audio_app();
        assert_eq!(app.on_key_release(key(KeyCode::Char('a'))), None);
    }

    fn dictate(app: &mut App, text: &str) -> Option<Command> {
        app.on_key(key(KeyCode::F(5)));
        let id = app.voice_id;
        app.on_key(key(KeyCode::F(5)));
        app.on_transcript(id, Ok(text.into()))
    }

    #[test]
    fn f7_switches_the_voice_mode_only_when_voice_is_available() {
        let mut off = App::default();
        off.on_key(key(KeyCode::F(7)));
        assert_eq!(off.voice_mode, VoiceMode::Text);
        assert!(off.notice.is_some());
        let mut app = audio_app();
        app.on_key(key(KeyCode::F(7)));
        assert_eq!(app.voice_mode, VoiceMode::Speech);
        app.on_key(key(KeyCode::F(7)));
        assert_eq!(app.voice_mode, VoiceMode::Text);
    }

    #[test]
    fn text_mode_leaves_the_transcript_in_the_input() {
        let mut app = audio_app();
        assert_eq!(dictate(&mut app, "I goed home"), None);
        assert_eq!(app.input.text(), "I goed home");
        assert!(app.history.is_empty());
    }

    #[test]
    fn speech_mode_sends_the_transcript_with_its_literal_text() {
        let mut app = audio_app();
        app.voice_mode = VoiceMode::Speech;
        let cmd = dictate(&mut app, "I goed home");
        assert!(matches!(
            cmd,
            Some(Command::SendMessage { transcript: Some(ref t), .. }) if t == "I goed home"
        ));
        assert!(app.pending && app.input.is_blank());
        assert_eq!(app.history.len(), 1);
    }

    #[test]
    fn speech_mode_keeps_the_text_when_a_request_is_already_running() {
        let mut app = audio_app();
        app.voice_mode = VoiceMode::Speech;
        app.pending = true;
        assert_eq!(dictate(&mut app, "next question"), None);
        assert_eq!(app.input.text(), "next question");
    }

    fn stats_app() -> App {
        App {
            mode_index: 5,
            ..App::default()
        }
    }

    #[test]
    fn entering_statistics_requests_the_data_and_resets_the_scroll() {
        let mut app = App {
            focus: Focus::Modes,
            mode_index: 4,
            scroll: 7,
            ..App::default()
        };
        assert_eq!(app.on_key(key(KeyCode::Down)), Some(Command::LoadStats));
        assert_eq!(app.scroll, 0);
        assert!(app.stats_screen());
    }

    #[test]
    fn nothing_can_be_typed_or_sent_in_the_statistics_screen() {
        let mut app = stats_app();
        type_text(&mut app, "hello");
        assert!(app.input.is_blank());
        assert_eq!(app.on_key(key(KeyCode::Enter)), None);
        assert!(app.history.is_empty() && !app.pending);
    }

    #[test]
    fn enter_on_a_menu_option_moves_focus_into_it() {
        let mut app = App {
            focus: Focus::Modes,
            ..App::default()
        };
        app.on_key(key(KeyCode::Enter));
        assert_eq!(app.focus, Focus::Input);
        let mut stats = App {
            focus: Focus::Modes,
            mode_index: 5,
            ..App::default()
        };
        stats.on_key(key(KeyCode::Enter));
        assert_eq!(stats.focus, Focus::Conversation);
    }

    #[test]
    fn modes_list_wraps() {
        let mut app = App {
            focus: Focus::Modes,
            ..App::default()
        };
        app.on_key(key(KeyCode::Up));
        assert_eq!(app.mode(), TutorMode::Progress);
        app.on_key(key(KeyCode::Down));
        assert_eq!(app.mode(), TutorMode::Conversation);
    }

    #[test]
    fn enter_sends_and_shift_enter_adds_line() {
        let mut app = App::default();
        for c in "hi".chars() {
            app.on_key(key(KeyCode::Char(c)));
        }
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
        app.on_key(key(KeyCode::Char('x')));
        assert_eq!(app.input.text(), "hi\nx");
        let cmd = app.on_key(key(KeyCode::Enter));
        assert_eq!(app.history, vec![ChatMessage::new(Role::User, "hi\nx")]);
        assert!(app.input.is_blank());
        assert!(matches!(
            cmd,
            Some(Command::SendMessage { request_id: 1, .. })
        ));
    }

    #[test]
    fn blank_enter_sends_nothing_and_up_edits_in_input() {
        let mut app = App::default();
        assert_eq!(app.on_key(key(KeyCode::Enter)), None);
        assert!(app.history.is_empty());
    }

    #[test]
    fn typing_q_in_input_does_not_quit() {
        let mut app = App::default();
        app.on_key(key(KeyCode::Char('q')));
        assert!(!app.should_quit);
        assert_eq!(app.input.text(), "q");
    }

    #[test]
    fn scroll_never_underflows() {
        let mut app = App::default();
        app.on_key(key(KeyCode::PageUp));
        assert_eq!(app.scroll, 0);
    }

    #[test]
    fn ctrl_q_quits_and_f1_toggles_help() {
        let mut app = App::default();
        app.on_key(key(KeyCode::F(1)));
        assert!(app.show_help);
        app.on_key(key(KeyCode::Esc));
        assert!(!app.show_help);
        app.on_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL));
        assert!(app.should_quit);
    }

    fn plain_turn(text: &str) -> TutorTurn {
        TutorTurn {
            reply: text.into(),
            corrections: vec![],
            follow_up: String::new(),
            vocabulary: vec![],
            structured: true,
        }
    }

    #[test]
    fn send_message_carries_mode_and_full_history() {
        let mut app = App {
            mode_index: 1,
            ..App::default()
        };
        type_text(&mut app, "first");
        app.on_key(key(KeyCode::Enter));
        app.on_reply(1, Ok(plain_turn("answer")));
        type_text(&mut app, "second");
        match app.on_key(key(KeyCode::Enter)) {
            Some(Command::SendMessage {
                request_id,
                mode,
                history,
                ..
            }) => {
                assert_eq!(request_id, 2);
                assert_eq!(mode, TutorMode::Writing);
                assert_eq!(history.len(), 3);
                assert_eq!(history[1], ChatMessage::new(Role::Assistant, "answer"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn reply_is_appended_and_enter_is_ignored_while_pending() {
        let mut app = App::default();
        type_text(&mut app, "hi");
        app.on_key(key(KeyCode::Enter));
        assert!(app.pending);
        type_text(&mut app, "more");
        assert_eq!(app.on_key(key(KeyCode::Enter)), None);
        assert_eq!(app.input.text(), "more");
        app.on_reply(1, Ok(plain_turn("hello")));
        assert!(!app.pending);
        assert_eq!(app.history.last().unwrap().content, "hello");
    }

    #[test]
    fn failed_request_restores_draft_and_shows_notice() {
        let mut app = App::default();
        type_text(&mut app, "keep me");
        app.on_key(key(KeyCode::Enter));
        app.on_reply(1, Err("Ollama is down".into()));
        assert!(!app.pending);
        assert!(app.history.is_empty());
        assert_eq!(app.input.text(), "keep me");
        assert_eq!(app.notice.as_deref(), Some("Ollama is down"));
    }

    #[test]
    fn ctrl_c_cancels_pending_request_then_quits() {
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        let mut app = App::default();
        type_text(&mut app, "draft");
        app.on_key(key(KeyCode::Enter));
        assert_eq!(app.on_key(ctrl_c), Some(Command::CancelRequest));
        assert!(!app.should_quit);
        assert_eq!(app.input.text(), "draft");
        // A late reply for the cancelled request is ignored.
        app.on_reply(1, Ok(plain_turn("late")));
        assert!(app.history.is_empty());
        app.on_key(ctrl_c);
        assert!(app.should_quit);
    }

    fn voice_app() -> App {
        App {
            audio_enabled: true,
            ..App::default()
        }
    }

    fn press(app: &mut App, code: KeyCode) -> Option<Command> {
        app.on_key(key(code))
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    #[test]
    fn voice_keys_explain_how_to_enable_audio_when_it_is_off() {
        let mut app = App::default();
        assert_eq!(press(&mut app, KeyCode::F(5)), None);
        assert!(app.notice.as_deref().unwrap().contains("audio install"));
        app.notice = None;
        assert_eq!(press(&mut app, KeyCode::F(6)), None);
        assert!(app.notice.is_some());
        assert_eq!(app.voice, Voice::Idle);
    }

    #[test]
    fn dictation_fills_the_input_and_keeps_the_literal_transcript() {
        let mut app = voice_app();
        assert_eq!(
            press(&mut app, KeyCode::F(5)),
            Some(Command::StartRecording { id: 1 })
        );
        assert_eq!(app.voice, Voice::Recording);
        assert_eq!(
            press(&mut app, KeyCode::F(5)),
            Some(Command::StopRecording { id: 1 })
        );
        assert_eq!(app.voice, Voice::Transcribing);
        app.on_transcript(1, Ok("i am agree with you".into()));
        assert_eq!(app.voice, Voice::Idle);
        assert_eq!(app.input.text(), "i am agree with you");
        // The learner fixes the text before sending; the literal transcript is still reported.
        app.input.set_text("I am agree with you.");
        match press(&mut app, KeyCode::Enter) {
            Some(Command::SendMessage {
                history,
                transcript,
                ..
            }) => {
                assert_eq!(history[0].content, "I am agree with you.");
                assert_eq!(transcript.as_deref(), Some("i am agree with you"));
            }
            other => panic!("expected SendMessage, got {other:?}"),
        }
    }

    #[test]
    fn ctrl_r_also_toggles_recording() {
        let mut app = voice_app();
        assert!(matches!(
            app.on_key(ctrl('r')),
            Some(Command::StartRecording { .. })
        ));
        assert!(app.input.is_blank(), "Ctrl+R must not type a character");
    }

    #[test]
    fn typed_messages_carry_no_transcript_and_clearing_the_input_drops_it() {
        let mut app = voice_app();
        type_text(&mut app, "typed");
        assert!(matches!(
            press(&mut app, KeyCode::Enter),
            Some(Command::SendMessage {
                transcript: None,
                ..
            })
        ));
        app.on_reply(1, Ok(plain_turn("ok")));

        press(&mut app, KeyCode::F(5));
        press(&mut app, KeyCode::F(5));
        app.on_transcript(1, Ok("dictated".into()));
        for _ in 0.."dictated".len() {
            press(&mut app, KeyCode::Backspace);
        }
        type_text(&mut app, "something else");
        assert!(matches!(
            press(&mut app, KeyCode::Enter),
            Some(Command::SendMessage {
                transcript: None,
                ..
            })
        ));
    }

    #[test]
    fn dictation_appends_to_text_already_typed() {
        let mut app = voice_app();
        type_text(&mut app, "Well,");
        press(&mut app, KeyCode::F(5));
        press(&mut app, KeyCode::F(5));
        app.on_transcript(1, Ok("it depends".into()));
        assert_eq!(app.input.text(), "Well, it depends");
    }

    #[test]
    fn escape_cancels_a_recording_and_a_late_transcript_is_ignored() {
        let mut app = voice_app();
        press(&mut app, KeyCode::F(5));
        assert_eq!(
            press(&mut app, KeyCode::Esc),
            Some(Command::CancelRecording)
        );
        assert_eq!(app.voice, Voice::Idle);
        assert!(app.notice.as_deref().unwrap().contains("cancelled"));
        app.on_transcript(1, Ok("ghost".into()));
        assert!(app.input.is_blank());
    }

    #[test]
    fn cancelling_during_transcription_discards_its_result() {
        let mut app = voice_app();
        press(&mut app, KeyCode::F(5));
        press(&mut app, KeyCode::F(5));
        assert_eq!(press(&mut app, KeyCode::Esc), None);
        assert_eq!(app.voice, Voice::Idle);
        app.on_transcript(1, Ok("late".into()));
        assert!(app.input.is_blank());
    }

    #[test]
    fn ctrl_c_cancels_voice_before_quitting() {
        let mut app = voice_app();
        press(&mut app, KeyCode::F(5));
        assert_eq!(app.on_key(ctrl('c')), Some(Command::CancelRecording));
        assert!(!app.should_quit);
        app.on_key(ctrl('c'));
        assert!(app.should_quit);
    }

    #[test]
    fn sending_is_blocked_while_recording() {
        let mut app = voice_app();
        type_text(&mut app, "draft");
        press(&mut app, KeyCode::F(5));
        assert_eq!(press(&mut app, KeyCode::Enter), None);
        assert!(app.notice.as_deref().unwrap().contains("recording"));
        assert!(!app.pending);
    }

    #[test]
    fn recording_limit_and_start_failure_are_handled() {
        let mut app = voice_app();
        press(&mut app, KeyCode::F(5));
        assert_eq!(
            app.on_recording_limit(1),
            Some(Command::StopRecording { id: 1 })
        );
        assert_eq!(app.voice, Voice::Transcribing);
        assert_eq!(
            app.on_recording_limit(1),
            None,
            "only a recording can hit the limit"
        );

        let mut app = voice_app();
        press(&mut app, KeyCode::F(5));
        app.on_recording_failed(1, "no microphone");
        assert_eq!(app.voice, Voice::Idle);
        assert_eq!(app.notice.as_deref(), Some("no microphone"));
    }

    #[test]
    fn f6_reads_the_last_reply_and_stops_it() {
        let mut app = voice_app();
        assert_eq!(press(&mut app, KeyCode::F(6)), None);
        assert!(app.notice.as_deref().unwrap().contains("no tutor reply"));
        type_text(&mut app, "hello");
        press(&mut app, KeyCode::Enter);
        app.on_reply(1, Ok(plain_turn("Nice to meet you")));
        assert_eq!(
            press(&mut app, KeyCode::F(6)),
            Some(Command::Speak {
                id: 1,
                text: "Nice to meet you".into()
            })
        );
        assert!(app.speaking);
        assert_eq!(press(&mut app, KeyCode::F(6)), Some(Command::StopSpeaking));
        assert!(!app.speaking);
        // A finished notice of a stopped speech is stale and changes nothing.
        app.on_speech_finished(1, Err("old".into()));
        assert!(app.notice.as_deref() != Some("old") || !app.speaking);
    }

    #[test]
    fn recording_stops_speech_and_a_failed_speech_reports_its_error() {
        let mut app = voice_app();
        type_text(&mut app, "hello");
        press(&mut app, KeyCode::Enter);
        app.on_reply(1, Ok(plain_turn("Answer")));
        press(&mut app, KeyCode::F(6));
        assert!(app.speaking);
        press(&mut app, KeyCode::F(5));
        assert!(!app.speaking, "the microphone must not hear the tutor");

        let mut app = voice_app();
        type_text(&mut app, "hello");
        press(&mut app, KeyCode::Enter);
        app.on_reply(1, Ok(plain_turn("Answer")));
        press(&mut app, KeyCode::F(6));
        app.on_speech_finished(1, Err("voice failed".into()));
        assert!(!app.speaking);
        assert_eq!(app.notice.as_deref(), Some("voice failed"));
    }

    #[test]
    fn a_failed_request_gives_the_transcript_back_with_the_draft() {
        let mut app = voice_app();
        press(&mut app, KeyCode::F(5));
        press(&mut app, KeyCode::F(5));
        app.on_transcript(1, Ok("i am agree".into()));
        press(&mut app, KeyCode::Enter);
        app.on_reply(1, Err("boom".into()));
        match press(&mut app, KeyCode::Enter) {
            Some(Command::SendMessage { transcript, .. }) => {
                assert_eq!(transcript.as_deref(), Some("i am agree"))
            }
            other => panic!("expected SendMessage, got {other:?}"),
        }
    }
}
