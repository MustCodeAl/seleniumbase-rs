//! Character-indexed multi-line text buffer shared by interactive terminal apps.

/// Text being edited: lines and a cursor.
///
/// The cursor is a line and a column counted in characters, never in the
/// middle of one. Text round-trips exactly: `from_text(t).to_text() == t` for
/// any `t` with LF line ends, so a file that ends in a newline keeps its last
/// empty line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TextBuffer {
    lines: Vec<String>,
    row: usize,
    col: usize,
}

/// The byte index of character `col` of `line`, or its end.
fn byte_at(line: &str, col: usize) -> usize {
    line.char_indices()
        .nth(col)
        .map_or(line.len(), |(at, _)| at)
}

fn width(line: &str) -> usize {
    line.chars().count()
}

impl TextBuffer {
    /// The buffer for `text`, with the cursor at its start. A CRLF line end
    /// becomes LF.
    pub(crate) fn from_text(text: &str) -> Self {
        Self {
            lines: text
                .replace("\r\n", "\n")
                .split('\n')
                .map(str::to_owned)
                .collect(),
            row: 0,
            col: 0,
        }
    }

    /// The text, with LF line ends.
    pub(crate) fn to_text(&self) -> String {
        self.lines.join("\n")
    }

    pub(crate) fn lines(&self) -> &[String] {
        &self.lines
    }

    /// The line the cursor is on, counted from 0.
    pub(crate) fn row(&self) -> usize {
        self.row
    }

    /// The column the cursor is on, in characters, counted from 0.
    pub(crate) fn col(&self) -> usize {
        self.col
    }

    /// Types a character at the cursor. A control character is not text and
    /// is ignored; it returns whether the text changed.
    pub(crate) fn insert(&mut self, c: char) -> bool {
        if c.is_control() {
            return false;
        }
        let line = &mut self.lines[self.row];
        line.insert(byte_at(line, self.col), c);
        self.col += 1;
        true
    }

    /// Breaks the line at the cursor.
    pub(crate) fn newline(&mut self) {
        let line = &mut self.lines[self.row];
        let rest = line.split_off(byte_at(line, self.col));
        self.lines.insert(self.row + 1, rest);
        self.row += 1;
        self.col = 0;
    }

    /// Deletes the character before the cursor, or joins the line to the one
    /// above at its start. Returns whether the text changed.
    pub(crate) fn backspace(&mut self) -> bool {
        if self.col > 0 {
            let line = &mut self.lines[self.row];
            line.remove(byte_at(line, self.col - 1));
            self.col -= 1;
            true
        } else if self.row > 0 {
            let line = self.lines.remove(self.row);
            self.row -= 1;
            self.col = width(&self.lines[self.row]);
            self.lines[self.row].push_str(&line);
            true
        } else {
            false
        }
    }

    /// Deletes the character at the cursor, or joins the next line at the end
    /// of a line. Returns whether the text changed.
    pub(crate) fn delete(&mut self) -> bool {
        if self.col < width(&self.lines[self.row]) {
            let line = &mut self.lines[self.row];
            line.remove(byte_at(line, self.col));
            true
        } else if self.row + 1 < self.lines.len() {
            let next = self.lines.remove(self.row + 1);
            self.lines[self.row].push_str(&next);
            true
        } else {
            false
        }
    }

    pub(crate) fn left(&mut self) {
        if self.col > 0 {
            self.col -= 1;
        } else if self.row > 0 {
            self.row -= 1;
            self.col = width(&self.lines[self.row]);
        }
    }

    pub(crate) fn right(&mut self) {
        if self.col < width(&self.lines[self.row]) {
            self.col += 1;
        } else if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = 0;
        }
    }

    /// Moves `delta` lines down (up if negative), stopping at the first and
    /// last line. The column stays, or moves to the end of a shorter line.
    pub(crate) fn vertical(&mut self, delta: isize) {
        self.row = self
            .row
            .saturating_add_signed(delta)
            .min(self.lines.len() - 1);
        self.col = self.col.min(width(&self.lines[self.row]));
    }

    pub(crate) fn home(&mut self) {
        self.col = 0;
    }

    pub(crate) fn end(&mut self) {
        self.col = width(&self.lines[self.row]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(text: &str) -> TextBuffer {
        TextBuffer::from_text(text)
    }

    #[test]
    fn text_goes_in_and_out_unchanged_apart_from_crlf() {
        for text in ["", "a", "a\n", "a\n\nb\n", "h\u{e9}llo\nw\u{f6}rld"] {
            assert_eq!(buffer(text).to_text(), text, "{text:?}");
        }
        assert_eq!(buffer("a\r\nb\r\n").to_text(), "a\nb\n");
        assert_eq!(buffer("").lines(), [""], "an empty text has one empty line");
    }

    #[test]
    fn typing_inserts_at_the_cursor_and_moves_it() {
        let mut text = buffer("ac");
        text.right();

        assert!(text.insert('b'));

        assert_eq!(text.to_text(), "abc");
        assert_eq!((text.row(), text.col()), (0, 2));
    }

    #[test]
    fn a_control_character_is_not_text() {
        let mut text = buffer("ab");

        assert!(!text.insert('\u{7}'));
        assert!(!text.insert('\t'));

        assert_eq!(text.to_text(), "ab");
        assert_eq!(text.col(), 0);
    }

    #[test]
    fn columns_count_characters_not_bytes() {
        let mut text = buffer("\u{e9}\u{e9}");
        text.right();

        text.insert('x');
        assert_eq!(text.to_text(), "\u{e9}x\u{e9}");
        assert_eq!(text.col(), 2);

        assert!(text.backspace());
        assert!(text.backspace());
        assert_eq!(text.to_text(), "\u{e9}");
    }

    #[test]
    fn enter_splits_the_line_at_the_cursor() {
        let mut text = buffer("abcd");
        text.right();
        text.right();

        text.newline();

        assert_eq!(text.lines(), ["ab", "cd"]);
        assert_eq!((text.row(), text.col()), (1, 0));
    }

    #[test]
    fn backspace_at_the_start_of_a_line_joins_it_to_the_one_above() {
        let mut text = buffer("ab\ncd");
        text.vertical(1);

        assert!(text.backspace());

        assert_eq!(text.lines(), ["abcd"]);
        assert_eq!(
            (text.row(), text.col()),
            (0, 2),
            "the cursor is at the join"
        );
    }

    #[test]
    fn backspace_at_the_very_start_does_nothing() {
        let mut text = buffer("ab");

        assert!(!text.backspace());

        assert_eq!(text.to_text(), "ab");
    }

    #[test]
    fn delete_removes_the_character_at_the_cursor_or_joins_the_next_line() {
        let mut text = buffer("ab\ncd");

        assert!(text.delete());
        assert_eq!(text.lines(), ["b", "cd"]);
        text.end();
        assert!(text.delete());
        assert_eq!(text.lines(), ["bcd"]);
        text.end();
        assert!(!text.delete(), "nothing after the last character");
    }

    #[test]
    fn the_arrows_cross_line_ends_and_stop_at_the_text_ends() {
        let mut text = buffer("ab\nc");

        text.left();
        assert_eq!((text.row(), text.col()), (0, 0));
        text.right();
        text.right();
        text.right();
        assert_eq!(
            (text.row(), text.col()),
            (1, 0),
            "right at a line end wraps"
        );
        text.left();
        assert_eq!(
            (text.row(), text.col()),
            (0, 2),
            "left at a line start wraps"
        );
        text.vertical(5);
        text.end();
        text.right();
        assert_eq!((text.row(), text.col()), (1, 1));
    }

    #[test]
    fn moving_down_to_a_shorter_line_puts_the_cursor_at_its_end() {
        let mut text = buffer("abcdef\nxy\nlonger line");
        text.end();

        text.vertical(1);
        assert_eq!(text.col(), 2);
        text.vertical(1);
        assert_eq!(text.col(), 2, "the column is not remembered");
        text.vertical(-9);
        assert_eq!(text.row(), 0);
        text.vertical(9);
        assert_eq!(text.row(), 2);
    }
}
