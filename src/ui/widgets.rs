//! Pure-Rust UI widgets (`TextField`, `ScrollView`) testable without Win32.

#[derive(Clone, Debug, Default)]
pub struct TextField {
    pub text: String,
    /// Caret position as a UTF-8 byte index (always on a char boundary).
    pub cursor: usize,
    pub focused: bool,
}

impl TextField {
    pub fn insert_char(&mut self, ch: char) {
        if ch.is_control() {
            return;
        }
        self.text.insert(self.cursor, ch);
        self.cursor += ch.len_utf8();
    }

    #[allow(dead_code)]
    pub fn insert_str(&mut self, s: &str) {
        for ch in s.chars() {
            if ch != '\r' && ch != '\n' {
                self.insert_char(ch);
            }
        }
    }

    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let prev = self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0);
        self.text.drain(prev..self.cursor);
        self.cursor = prev;
    }

    pub fn delete(&mut self) {
        if self.cursor >= self.text.len() {
            return;
        }
        let next = self.text[self.cursor..]
            .chars()
            .next()
            .map(|c| self.cursor + c.len_utf8())
            .unwrap_or(self.text.len());
        self.text.drain(self.cursor..next);
    }

    pub fn move_left(&mut self) {
        if self.cursor == 0 {
            return;
        }
        self.cursor = self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0);
    }

    pub fn move_right(&mut self) {
        if self.cursor >= self.text.len() {
            return;
        }
        if let Some(c) = self.text[self.cursor..].chars().next() {
            self.cursor += c.len_utf8();
        }
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.text.len();
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
    }

    pub fn set_text(&mut self, s: &str) {
        self.clear();
        self.insert_str(s);
    }

    pub fn before_cursor(&self) -> &str {
        &self.text[..self.cursor]
    }
}

#[derive(Clone, Copy, Debug, Default)]
#[allow(dead_code)]
pub struct ScrollView {
    pub offset: f32,
    pub content_h: f32,
    pub view_h: f32,
}

#[allow(dead_code)]
impl ScrollView {
    pub fn max_offset(&self) -> f32 {
        (self.content_h - self.view_h).max(0.0)
    }

    pub fn wheel(&mut self, delta: f32) {
        self.offset = (self.offset - delta).clamp(0.0, self.max_offset());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_field_handles_unicode_and_editing() {
        let mut f = TextField::default();
        f.insert_str("你好 Buddy");
        assert_eq!(f.text, "你好 Buddy");
        f.backspace();
        assert_eq!(f.text, "你好 Budd");
        f.home();
        f.move_right();
        f.insert_char('!');
        assert_eq!(f.text, "你!好 Budd");
        f.delete();
        assert_eq!(f.text, "你! Budd");
        f.end();
        assert_eq!(f.before_cursor(), "你! Budd");
    }

    #[test]
    fn scroll_view_clamps_bounds() {
        let mut sv = ScrollView {
            offset: 0.0,
            content_h: 500.0,
            view_h: 200.0,
        };
        sv.wheel(50.0);
        assert_eq!(sv.offset, 0.0);
        sv.wheel(-120.0);
        assert_eq!(sv.offset, 120.0);
        sv.wheel(-1000.0);
        assert_eq!(sv.offset, 300.0);
    }
}
