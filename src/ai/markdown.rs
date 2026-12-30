//! Lightweight streaming-safe Markdown parser with UTF-16 span offsets for DirectWrite.
//! Supports headings (`#..###`), fenced code blocks, bold (`**...**`), inline code (`` `...` ``),
//! bullet/numbered lists, and blockquotes with zero external dependencies.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineStyle {
    Bold,
    Code,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InlineSpan {
    pub start_utf16: u32,
    pub len_utf16: u32,
    pub style: InlineStyle,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StyledText {
    pub plain: String,
    pub spans: Vec<InlineSpan>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MdBlock {
    Heading {
        level: u8,
        text: StyledText,
    },
    Paragraph(StyledText),
    BulletItem(StyledText),
    NumberedItem {
        num: String,
        text: StyledText,
    },
    Quote(StyledText),
    CodeBlock {
        lang: String,
        code: String,
        block_idx: usize,
    },
}

fn push_str_utf16(out: &mut String, utf16_pos: &mut u32, s: &str) {
    out.push_str(s);
    *utf16_pos += s.encode_utf16().count() as u32;
}

/// Parses inline `` `code` `` and `**bold**` markers into plain text + UTF-16 spans.
/// Unclosed delimiters during live SSE streaming degrade gracefully to literal text.
pub fn parse_inline(raw: &str) -> StyledText {
    let mut plain = String::with_capacity(raw.len());
    let mut spans = Vec::new();
    let mut utf16_pos = 0u32;
    let bytes = raw.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        let rest = &raw[i..];
        if rest.starts_with('`') {
            if let Some(end_rel) = rest[1..].find('`') {
                let inner = &rest[1..1 + end_rel];
                if !inner.is_empty() && !inner.contains('\n') {
                    let start = utf16_pos;
                    push_str_utf16(&mut plain, &mut utf16_pos, inner);
                    let len = utf16_pos - start;
                    spans.push(InlineSpan {
                        start_utf16: start,
                        len_utf16: len,
                        style: InlineStyle::Code,
                    });
                    i += 1 + end_rel + 1;
                    continue;
                }
            }
            push_str_utf16(&mut plain, &mut utf16_pos, "`");
            i += 1;
            continue;
        }
        if rest.starts_with("**") {
            if let Some(end_rel) = rest[2..].find("**") {
                let inner = &rest[2..2 + end_rel];
                if !inner.is_empty() {
                    let start = utf16_pos;
                    push_str_utf16(&mut plain, &mut utf16_pos, inner);
                    let len = utf16_pos - start;
                    spans.push(InlineSpan {
                        start_utf16: start,
                        len_utf16: len,
                        style: InlineStyle::Bold,
                    });
                    i += 2 + end_rel + 2;
                    continue;
                }
            }
            push_str_utf16(&mut plain, &mut utf16_pos, "**");
            i += 2;
            continue;
        }
        let ch = rest.chars().next().unwrap();
        plain.push(ch);
        utf16_pos += ch.len_utf16() as u32;
        i += ch.len_utf8();
    }

    StyledText { plain, spans }
}

fn parse_numbered_item(line: &str) -> Option<(String, &str)> {
    let trimmed = line.trim_start();
    let mut digits_end = 0usize;
    for (idx, ch) in trimmed.char_indices() {
        if ch.is_ascii_digit() {
            digits_end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if digits_end == 0 || digits_end > 3 {
        return None;
    }
    let after = &trimmed[digits_end..];
    if let Some(rest) = after.strip_prefix(". ") {
        Some((format!("{}.", &trimmed[..digits_end]), rest))
    } else {
        None
    }
}

fn parse_heading(line: &str) -> Option<(u8, &str)> {
    if let Some(rest) = line.strip_prefix("### ") {
        Some((3, rest.trim()))
    } else if let Some(rest) = line.strip_prefix("## ") {
        Some((2, rest.trim()))
    } else if let Some(rest) = line.strip_prefix("# ") {
        Some((1, rest.trim()))
    } else {
        None
    }
}

fn parse_bullet(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("• "))
}

pub fn parse_markdown(raw: &str) -> Vec<MdBlock> {
    let norm = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut blocks = Vec::new();
    let mut para_buf: Vec<&str> = Vec::new();
    let mut in_code = false;
    let mut code_lang = String::new();
    let mut code_buf: Vec<&str> = Vec::new();
    let mut next_code_idx = 0usize;

    let flush_para = |buf: &mut Vec<&str>, out: &mut Vec<MdBlock>| {
        if !buf.is_empty() {
            let joined = buf.join("\n");
            buf.clear();
            out.push(MdBlock::Paragraph(parse_inline(&joined)));
        }
    };

    for line in norm.split('\n') {
        let trimmed = line.trim_start();
        if let Some(fence_rest) = trimmed.strip_prefix("```") {
            if !in_code {
                flush_para(&mut para_buf, &mut blocks);
                in_code = true;
                code_lang = fence_rest.trim().to_string();
                code_buf.clear();
            } else {
                let code = code_buf.join("\n");
                blocks.push(MdBlock::CodeBlock {
                    lang: std::mem::take(&mut code_lang),
                    code,
                    block_idx: next_code_idx,
                });
                next_code_idx += 1;
                code_buf.clear();
                in_code = false;
            }
            continue;
        }

        if in_code {
            code_buf.push(line);
            continue;
        }

        if line.trim().is_empty() {
            flush_para(&mut para_buf, &mut blocks);
            continue;
        }

        if let Some((level, txt)) = parse_heading(trimmed) {
            flush_para(&mut para_buf, &mut blocks);
            blocks.push(MdBlock::Heading {
                level,
                text: parse_inline(txt),
            });
        } else if let Some(rest) = trimmed.strip_prefix("> ") {
            flush_para(&mut para_buf, &mut blocks);
            blocks.push(MdBlock::Quote(parse_inline(rest)));
        } else if let Some(rest) = parse_bullet(line) {
            flush_para(&mut para_buf, &mut blocks);
            blocks.push(MdBlock::BulletItem(parse_inline(rest)));
        } else if let Some((num, rest)) = parse_numbered_item(line) {
            flush_para(&mut para_buf, &mut blocks);
            blocks.push(MdBlock::NumberedItem {
                num,
                text: parse_inline(rest),
            });
        } else {
            para_buf.push(line);
        }
    }

    if in_code {
        blocks.push(MdBlock::CodeBlock {
            lang: code_lang,
            code: code_buf.join("\n"),
            block_idx: next_code_idx,
        });
    } else {
        flush_para(&mut para_buf, &mut blocks);
    }

    blocks
}

pub fn extract_code_block_by_index(raw: &str, target_idx: usize) -> Option<String> {
    parse_markdown(raw).into_iter().find_map(|b| match b {
        MdBlock::CodeBlock {
            code, block_idx, ..
        } if block_idx == target_idx => Some(code),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_utf16_spans_handle_cjk_bold_and_code() {
        let st = parse_inline("你好 **世界** 用 `fn main()` 即可");
        assert_eq!(st.plain, "你好 世界 用 fn main() 即可");
        assert_eq!(st.spans.len(), 2);

        // "你好 " = 3 UTF-16 code units; "世界" = 2 code units
        assert_eq!(st.spans[0].start_utf16, 3);
        assert_eq!(st.spans[0].len_utf16, 2);
        assert_eq!(st.spans[0].style, InlineStyle::Bold);

        // "你好 世界 用 " = 8 UTF-16 code units; "fn main()" = 9 code units
        assert_eq!(st.spans[1].start_utf16, 8);
        assert_eq!(st.spans[1].len_utf16, 9);
        assert_eq!(st.spans[1].style, InlineStyle::Code);

        // Unclosed streaming markers degrade gracefully
        let streaming = parse_inline("正在输出 `code 和 **粗体");
        assert_eq!(streaming.plain, "正在输出 `code 和 **粗体");
        assert!(streaming.spans.is_empty());
    }

    #[test]
    fn parse_markdown_handles_blocks_and_multi_code_extract() {
        let md = "# Title\n\nIntro line 1\nIntro line 2\n\n- bullet one\n1. step one\n> quote\n\n```rust\nlet x = 1;\n```\n\n```py\nprint(2)\n";
        let blocks = parse_markdown(md);
        assert!(matches!(&blocks[0], MdBlock::Heading { level: 1, .. }));
        assert!(matches!(&blocks[1], MdBlock::Paragraph(p) if p.plain == "Intro line 1\nIntro line 2"));
        assert!(matches!(&blocks[2], MdBlock::BulletItem(_)));
        assert!(matches!(&blocks[3], MdBlock::NumberedItem { num, .. } if num == "1."));
        assert!(matches!(&blocks[4], MdBlock::Quote(_)));
        assert!(matches!(&blocks[5], MdBlock::CodeBlock { lang, block_idx: 0, .. } if lang == "rust"));
        assert!(matches!(&blocks[6], MdBlock::CodeBlock { lang, block_idx: 1, .. } if lang == "py"));

        assert_eq!(extract_code_block_by_index(md, 0).as_deref(), Some("let x = 1;"));
        assert_eq!(extract_code_block_by_index(md, 1).as_deref(), Some("print(2)\n"));
        assert_eq!(extract_code_block_by_index(md, 2), None);
    }
}
