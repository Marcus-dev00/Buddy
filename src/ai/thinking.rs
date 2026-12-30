//! Real-time streaming splitter for `<think>...</think>` and `<buddy_thought>...</buddy_thought>`
//! plus fenced code block extraction.

const TAG_PAIRS: &[(&str, &str)] = &[
    ("<buddy_thought>", "</buddy_thought>"),
    ("<think>", "</think>"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum SplitPhase {
    Preamble,
    InsideThought(&'static str),
    Answer,
}

/// Splits reasoning tags out of streamed text deltas cleanly across chunk & UTF-8 boundaries.
pub struct ThoughtTagSplitter {
    enabled: bool,
    phase: SplitPhase,
    buf: String,
}

impl ThoughtTagSplitter {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            phase: if enabled {
                SplitPhase::Preamble
            } else {
                SplitPhase::Answer
            },
            buf: String::new(),
        }
    }

    pub fn push(&mut self, delta: &str) -> (String, String) {
        if delta.is_empty() {
            return (String::new(), String::new());
        }
        if !self.enabled || self.phase == SplitPhase::Answer {
            return (String::new(), delta.to_string());
        }

        self.buf.push_str(delta);
        let mut thought_out = String::new();
        let mut answer_out = String::new();

        loop {
            match self.phase {
                SplitPhase::Preamble => {
                    let trimmed = self.buf.trim_start();
                    if trimmed.is_empty() {
                        break;
                    }
                    if let Some((open, close)) = TAG_PAIRS
                        .iter()
                        .copied()
                        .find(|(open, _)| trimmed.starts_with(open))
                    {
                        let rest = trimmed[open.len()..]
                            .trim_start_matches(['\r', '\n'])
                            .to_string();
                        self.buf = rest;
                        self.phase = SplitPhase::InsideThought(close);
                        continue;
                    }
                    if TAG_PAIRS
                        .iter()
                        .any(|(open, _)| open.starts_with(trimmed))
                    {
                        break;
                    }
                    answer_out.push_str(&self.buf);
                    self.buf.clear();
                    self.phase = SplitPhase::Answer;
                    break;
                }
                SplitPhase::InsideThought(close_tag) => {
                    if let Some(pos) = self.buf.find(close_tag) {
                        thought_out.push_str(&self.buf[..pos]);
                        let after = self.buf[pos + close_tag.len()..]
                            .trim_start_matches(['\r', '\n'])
                            .to_string();
                        self.buf.clear();
                        self.phase = SplitPhase::Answer;
                        if !after.is_empty() {
                            answer_out.push_str(&after);
                        }
                        break;
                    }
                    let hold = trailing_tag_prefix_len(&self.buf, close_tag);
                    let mut emit_len = self.buf.len().saturating_sub(hold);
                    while emit_len > 0 && !self.buf.is_char_boundary(emit_len) {
                        emit_len -= 1;
                    }
                    if emit_len > 0 {
                        thought_out.push_str(&self.buf[..emit_len]);
                        self.buf.drain(..emit_len);
                    }
                    break;
                }
                SplitPhase::Answer => {
                    if !self.buf.is_empty() {
                        answer_out.push_str(&self.buf);
                        self.buf.clear();
                    }
                    break;
                }
            }
        }

        (thought_out, answer_out)
    }

    pub fn finish(&mut self) -> (String, String) {
        if self.buf.is_empty() {
            return (String::new(), String::new());
        }
        let leftover = std::mem::take(&mut self.buf);
        if matches!(self.phase, SplitPhase::InsideThought(_)) {
            (leftover, String::new())
        } else {
            (String::new(), leftover)
        }
    }
}

fn trailing_tag_prefix_len(text: &str, tag: &str) -> usize {
    let max_check = tag.len().saturating_sub(1).min(text.len());
    for len in (1..=max_check).rev() {
        let start = text.len() - len;
        if text.is_char_boundary(start) && tag.starts_with(&text[start..]) {
            return len;
        }
    }
    0
}

/// Extracts the body of the first triple-backtick fenced code block (stripping its info string).
#[allow(dead_code)]
pub fn extract_first_code_block(text: &str) -> Option<String> {
    let start = text.find("```")?;
    let after = &text[start + 3..];
    let nl = after.find('\n')?;
    let body_start = &after[nl + 1..];
    let end = body_start.find("```")?;
    let code = body_start[..end].trim_end_matches(['\r', '\n']);
    if code.is_empty() {
        None
    } else {
        Some(code.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_think_and_buddy_thought_across_chunks() {
        let mut s = ThoughtTagSplitter::new(true);
        let (t1, a1) = s.push("<thi");
        assert!(t1.is_empty() && a1.is_empty());
        let (t2, a2) = s.push("nk>\n先分析问题");
        assert_eq!(t2, "先分析问题");
        assert!(a2.is_empty());
        let (t3, a3) = s.push("</thi");
        assert!(t3.is_empty() && a3.is_empty());
        let (t4, a4) = s.push("nk>\n最终答案");
        assert!(t4.is_empty());
        assert_eq!(a4, "最终答案");

        let mut s2 = ThoughtTagSplitter::new(true);
        let (bt, ba) = s2.push("<buddy_thought>step 1</buddy_thought>\nHello!");
        assert_eq!(bt, "step 1");
        assert_eq!(ba, "Hello!");
    }

    #[test]
    fn extracts_first_fenced_code_block() {
        let md = "Here you go:\n```rust\nfn main() {}\n```\nDone.";
        assert_eq!(extract_first_code_block(md), Some("fn main() {}".to_string()));
        assert_eq!(extract_first_code_block("no code here"), None);
    }
}
