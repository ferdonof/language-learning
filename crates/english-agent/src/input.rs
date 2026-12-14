/// Multiline text buffer with a cursor, stored as lines of chars.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputBuffer {
    lines: Vec<Vec<char>>,
    row: usize,
    col: usize,
}

impl Default for InputBuffer {
    fn default() -> Self {
        Self {
            lines: vec![Vec::new()],
            row: 0,
            col: 0,
        }
    }
}

impl InputBuffer {
    pub fn lines(&self) -> impl Iterator<Item = String> + '_ {
        self.lines.iter().map(|l| l.iter().collect())
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Cursor position as (row, column) in chars.
    pub fn cursor(&self) -> (usize, usize) {
        (self.row, self.col)
    }

    pub fn is_blank(&self) -> bool {
        self.lines
            .iter()
            .all(|l| l.iter().all(|c| c.is_whitespace()))
    }

    pub fn text(&self) -> String {
        self.lines().collect::<Vec<_>>().join("\n")
    }

    /// Returns the current text and resets the buffer.
    pub fn take(&mut self) -> String {
        let text = self.text();
        *self = Self::default();
        text
    }

    /// Replaces the content and moves the cursor to the end (used to restore a draft).
    pub fn set_text(&mut self, text: &str) {
        self.lines = text.split('\n').map(|l| l.chars().collect()).collect();
        self.row = self.lines.len() - 1;
        self.col = self.lines[self.row].len();
    }

    pub fn insert_char(&mut self, c: char) {
        self.lines[self.row].insert(self.col, c);
        self.col += 1;
    }

    pub fn insert_newline(&mut self) {
        let rest = self.lines[self.row].split_off(self.col);
        self.row += 1;
        self.lines.insert(self.row, rest);
        self.col = 0;
    }

    pub fn backspace(&mut self) {
        if self.col > 0 {
            self.col -= 1;
            self.lines[self.row].remove(self.col);
        } else if self.row > 0 {
            let current = self.lines.remove(self.row);
            self.row -= 1;
            self.col = self.lines[self.row].len();
            self.lines[self.row].extend(current);
        }
    }

    pub fn delete(&mut self) {
        if self.col < self.lines[self.row].len() {
            self.lines[self.row].remove(self.col);
        } else if self.row + 1 < self.lines.len() {
            let next = self.lines.remove(self.row + 1);
            self.lines[self.row].extend(next);
        }
    }

    pub fn move_left(&mut self) {
        if self.col > 0 {
            self.col -= 1;
        } else if self.row > 0 {
            self.row -= 1;
            self.col = self.lines[self.row].len();
        }
    }

    pub fn move_right(&mut self) {
        if self.col < self.lines[self.row].len() {
            self.col += 1;
        } else if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = 0;
        }
    }

    pub fn move_up(&mut self) {
        if self.row > 0 {
            self.row -= 1;
            self.col = self.col.min(self.lines[self.row].len());
        }
    }

    pub fn move_down(&mut self) {
        if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = self.col.min(self.lines[self.row].len());
        }
    }

    pub fn home(&mut self) {
        self.col = 0;
    }

    pub fn end(&mut self) {
        self.col = self.lines[self.row].len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &str) -> InputBuffer {
        let mut b = InputBuffer::default();
        for c in s.chars() {
            if c == '\n' {
                b.insert_newline();
            } else {
                b.insert_char(c);
            }
        }
        b
    }

    #[test]
    fn types_and_splits_lines_at_cursor() {
        let mut b = typed("helloworld");
        for _ in 0..5 {
            b.move_left();
        }
        b.insert_newline();
        assert_eq!(b.text(), "hello\nworld");
        assert_eq!(b.cursor(), (1, 0));
    }

    #[test]
    fn backspace_joins_lines() {
        let mut b = typed("ab\ncd");
        b.home();
        b.backspace();
        assert_eq!(b.text(), "abcd");
        assert_eq!(b.cursor(), (0, 2));
    }

    #[test]
    fn delete_joins_next_line() {
        let mut b = typed("ab\ncd");
        b.move_up();
        b.end();
        b.delete();
        assert_eq!(b.text(), "abcd");
    }

    #[test]
    fn vertical_move_clamps_column() {
        let mut b = typed("abcdef\nx");
        b.move_up();
        b.end();
        b.move_down();
        assert_eq!(b.cursor(), (1, 1));
    }

    #[test]
    fn handles_multibyte_chars() {
        let mut b = typed("añb");
        b.move_left();
        b.backspace();
        assert_eq!(b.text(), "ab");
    }

    #[test]
    fn set_text_restores_multiline_draft_with_cursor_at_end() {
        let mut b = InputBuffer::default();
        b.set_text("one\ntwo");
        assert_eq!(b.text(), "one\ntwo");
        assert_eq!(b.cursor(), (1, 3));
    }

    #[test]
    fn take_resets_and_blank_detected() {
        let mut b = typed("  \n ");
        assert!(b.is_blank());
        let mut b2 = typed("hi");
        assert_eq!(b2.take(), "hi");
        assert!(b2.is_blank());
        assert_eq!(b2.cursor(), (0, 0));
        let _ = &mut b;
    }
}
