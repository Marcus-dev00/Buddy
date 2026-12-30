//! Pure-Rust UI widgets (`TextField`, `ScrollView`) testable without Win32.

use crate::config::MotionProfile;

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
    pub target: f32,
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
        self.target = self.offset;
    }

    pub fn set_immediate(&mut self, val: f32) {
        let v = val.max(0.0);
        self.offset = v;
        self.target = v;
    }

    pub fn clamp_bounds(&mut self) {
        let m = self.max_offset();
        self.offset = self.offset.clamp(0.0, m);
        self.target = self.target.clamp(0.0, m);
    }

    pub fn wheel_smooth(&mut self, delta: f32, profile: MotionProfile) {
        self.target = (self.target - delta).clamp(0.0, self.max_offset());
        if profile == MotionProfile::Reduced {
            self.offset = self.target;
        }
    }

    pub fn is_animating(&self) -> bool {
        (self.offset - self.target).abs() > 0.35
    }

    pub fn step_smooth(&mut self, dt: f32, profile: MotionProfile) {
        if profile == MotionProfile::Reduced {
            self.offset = self.target;
            return;
        }
        let diff = self.target - self.offset;
        if diff.abs() <= 0.35 {
            self.offset = self.target;
        } else {
            let k = 1.0 - (-dt.clamp(0.0, 0.05) * 18.0).exp();
            self.offset += diff * k;
        }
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
            target: 0.0,
            content_h: 500.0,
            view_h: 200.0,
        };
        sv.wheel(50.0);
        assert_eq!(sv.offset, 0.0);
        assert_eq!(sv.target, 0.0);
        sv.wheel(-120.0);
        assert_eq!(sv.offset, 120.0);
        assert_eq!(sv.target, 120.0);
        sv.wheel(-1000.0);
        assert_eq!(sv.offset, 300.0);
        assert_eq!(sv.target, 300.0);
    }

    #[test]
    fn scroll_view_smooth_converges_and_clamps() {
        let mut sv = ScrollView {
            content_h: 600.0,
            view_h: 200.0,
            ..Default::default()
        };
        sv.wheel_smooth(-150.0, MotionProfile::Bouncy);
        assert!(sv.is_animating());
        assert_eq!(sv.target, 150.0);
        for _ in 0..80 {
            sv.step_smooth(1.0 / 60.0, MotionProfile::Bouncy);
        }
        assert!(!sv.is_animating());
        assert_eq!(sv.offset, 150.0);

        sv.set_immediate(900.0);
        sv.clamp_bounds();
        assert_eq!(sv.offset, 400.0);
        assert_eq!(sv.target, 400.0);
    }
}
