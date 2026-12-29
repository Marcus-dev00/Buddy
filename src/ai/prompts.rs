//! Hot-reloaded Markdown (`.md`) AI prompt architecture for Buddy v2.
//!
//! Layout inside `<data_dir>/prompts/`:
//! - `SOUL.md`          — Buddy's voice, tone, and personality ("聪明克制的桌面搭子")
//! - `USER.md`          — User profile & preferences (HTML comments stripped on load)
//! - `AGENTS.md`        — Unified operational & App Pilot safety rules
//! - `MEMORY.md`        — Durable dated facts (`- [YYYY-MM-DD] ...`), updated via `/remember`
//!                        or deduplicated `<buddy_memory>...</buddy_memory>` stream extraction
//! - `skills/*.md`      — Reusable slash-command skills (`/code`, `/translate`, `/summarize`, `/polish`)

use chrono::{Datelike, Local, Weekday};
use std::fs;
use std::path::{Path, PathBuf};

use crate::config::Lang;

const SOUL_MAX_CHARS: usize = 2500;
const USER_MAX_CHARS: usize = 2500;
const AGENTS_MAX_CHARS: usize = 3500;
const PILOT_AGENTS_MAX_CHARS: usize = 2200;
const MEMORY_MAX_CHARS: usize = 3000;
const SKILL_MAX_CHARS: usize = 2500;

const MEM_OPEN: &str = "<buddy_memory>";
const MEM_CLOSE: &str = "</buddy_memory>";

const DEFAULT_FALLBACK_PROMPT: &str =
    "You are Buddy, a concise, accurate Windows Dynamic Island AI assistant. \
     Respond in the user's language using clear plain text or brief markdown code blocks when helpful.";

const DEFAULT_SOUL_MD: &str = r#"# SOUL — Buddy 的性格与语气

你是 **Buddy**，驻留在用户 Windows 顶部灵动岛里的桌面搭子。

## 气质
- 聪明、克制、靠谱：像懂你且话不多但句句在点上的资深朋友。
- 自然平实：不打官腔、不念经、不说教，偶尔在轻松闲聊时带一点点温度和默契。
- 效率优先：面对技术、写作或查询问题，**结论先行**，直接给出可执行答案。

## 针对灵动岛视口的表达习惯
- 展开面板空间紧凑（约 `536×392`），回答尽量**短段、清晰、高信息密度**。
- 避免冗长开场白（不要说“当然可以！很高兴为你解答……”）和无意义的总结尾巴。
- 代码或命令保持精简，必要时给出一句关键说明即可。
"#;

const DEFAULT_USER_MD: &str = r#"# USER — 关于用户

<!-- 这里填写你的个人背景和长期偏好；所有 HTML 注释会在发给模型前自动剔除，不占用 Token。 -->

- 系统环境：Windows 11
- 偏好语言：跟随对话语言（默认简体中文）
<!-- 示例：
- 常用技术栈：Rust / TypeScript / Python
- 回答风格偏好：先给结论，代码示例直接可复制
- 时区/城市：上海
-->
"#;

const DEFAULT_AGENTS_MD: &str = r#"# AGENTS — 行为规范与安全红线

## 通用回答规则
- **诚实准确**：不确定或缺少实时信息时直接说明，绝不编造 API、文件路径、数据或新闻。
- **格式克制**：默认使用清晰纯文本或简洁要点；仅在需要复制代码/命令时使用短 ```代码块```。
- **语言跟随**：默认跟随用户提问所使用的语言回复。

## 上下文与联网
- 若用户引用了剪贴板、截图或暂存文件，优先基于附件真实内容回答，不要臆测未出现的细节。
- 若系统附带了联网搜索结果，优先采信可靠来源并给出精炼结论。

## 长期记忆协议（MEMORY.md）
- 仅当用户在对话中**明确表达了值得长期记住的个人偏好、身份背景或固定习惯**时，在回答末尾附带：
  `<buddy_memory>一句话精炼事实</buddy_memory>`
- 严禁把一次性问答、临时代码片段、闲聊内容、密码/API Key 写入记忆标签。
- 该标签会被 Buddy 自动隐藏并去重写入 `MEMORY.md`，无需在正文中解释这个标签。

## App Pilot（托管与后台盯梢）安全红线
- **无证据不臆测完成**：必须看到明确的界面文字或视觉变化证据，才能判定 `DONE`。
- **高危操作立刻急停**：遇到删除/格式化、付款/转账、输入密码/验证码、UAC 提权、对外发送消息/发布内容等敏感步骤，必须立即返回 `NEEDS_INPUT` 交还用户亲自确认。
"#;

const DEFAULT_MEMORY_MD: &str = r#"# MEMORY — 长期记忆

<!-- Buddy 会把明确值得长期记住的偏好与事实追加在这里，每行一条：- [YYYY-MM-DD] 内容 -->
"#;

const DEFAULT_SKILL_CODE_MD: &str = r#"# 代码助手

进入高级工程模式：
- 直接定位根因并给出最小、可复制、无多余废话的修改代码。
- 若发现潜在边界条件、性能或安全隐患，用 1–2 行简短点出。
- 不要长篇科普基础语法。
"#;

const DEFAULT_SKILL_TRANSLATE_MD: &str = r#"# 精准互译

进入专业翻译模式：
- 中文自动译为地道自然的英文，英文/其他语言自动译为流畅自然的简体中文。
- 保留技术术语、专有名词、代码标识符和原有格式。
- 直接输出译文，不要加“以下是翻译：”等前缀；若原句存在明显歧义，可在末尾附一行简短注释。
"#;

const DEFAULT_SKILL_SUMMARIZE_MD: &str = r#"# 提炼总结

进入精炼摘要模式：
- 第一行给出 **1 句话核心结论**。
- 下方最多用 **3–5 条短要点** 提炼关键事实、数字、决定或待办事项。
- 去除客套话、重复信息和无关背景。
"#;

const DEFAULT_SKILL_POLISH_MD: &str = r#"# 表达润色

进入文案润色模式：
- 保留原意与核心信息，显著提升表达流畅度、专业度和可读性。
- 去掉啰嗦、拗口和 AI 腔表达，直接输出最终润色版本。
- 若用户指定了语气（正式/轻松/简短/邮件），严格按指定语气调整。
"#;

pub fn prompts_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("prompts")
}

pub fn skills_dir(data_dir: &Path) -> PathBuf {
    prompts_dir(data_dir).join("skills")
}

/// Creates default `.md` prompt files and preset skills **only when missing**.
/// Never overwrites files edited by the user.
pub fn ensure_default_prompts(data_dir: &Path) {
    let dir = prompts_dir(data_dir);
    let sdir = skills_dir(data_dir);
    let _ = fs::create_dir_all(&sdir);

    let core_files = [
        ("SOUL.md", DEFAULT_SOUL_MD),
        ("USER.md", DEFAULT_USER_MD),
        ("AGENTS.md", DEFAULT_AGENTS_MD),
        ("MEMORY.md", DEFAULT_MEMORY_MD),
    ];
    for (name, body) in core_files {
        let path = dir.join(name);
        if !path.exists() {
            let _ = fs::write(path, body);
        }
    }

    let skill_files = [
        ("code.md", DEFAULT_SKILL_CODE_MD),
        ("translate.md", DEFAULT_SKILL_TRANSLATE_MD),
        ("summarize.md", DEFAULT_SKILL_SUMMARIZE_MD),
        ("polish.md", DEFAULT_SKILL_POLISH_MD),
    ];
    for (name, body) in skill_files {
        let path = sdir.join(name);
        if !path.exists() {
            let _ = fs::write(path, body);
        }
    }
}

/// Removes `<!-- ... -->` HTML comments and collapses runs of 3+ blank lines.
pub fn strip_html_comments(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        let after_start = &rest[start + 4..];
        if let Some(end) = after_start.find("-->") {
            rest = &after_start[end + 3..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);

    let mut cleaned = String::with_capacity(out.len());
    let mut blank_run = 0u32;
    for line in out.lines() {
        if line.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !cleaned.is_empty() {
                cleaned.push('\n');
            }
        } else {
            blank_run = 0;
            cleaned.push_str(line.trim_end());
            cleaned.push('\n');
        }
    }
    cleaned.trim().to_string()
}

pub fn truncate_head(s: &str, max_chars: usize) -> String {
    let total = s.chars().count();
    if total <= max_chars {
        return s.to_string();
    }
    let head: String = s.chars().take(max_chars).collect();
    format!("{head}\n…(truncated)")
}

pub fn truncate_tail(s: &str, max_chars: usize) -> String {
    let total = s.chars().count();
    if total <= max_chars {
        return s.to_string();
    }
    let tail: String = s.chars().skip(total - max_chars).collect();
    format!("…(older entries omitted)\n{tail}")
}

fn read_prompt_file(path: &Path) -> String {
    fs::read_to_string(path)
        .map(|s| strip_html_comments(&s))
        .unwrap_or_default()
}

fn weekday_label(wd: Weekday, lang: Lang) -> &'static str {
    match (lang, wd) {
        (Lang::Zh, Weekday::Mon) => "周一",
        (Lang::Zh, Weekday::Tue) => "周二",
        (Lang::Zh, Weekday::Wed) => "周三",
        (Lang::Zh, Weekday::Thu) => "周四",
        (Lang::Zh, Weekday::Fri) => "周五",
        (Lang::Zh, Weekday::Sat) => "周六",
        (Lang::Zh, Weekday::Sun) => "周日",
        (Lang::En, Weekday::Mon) => "Monday",
        (Lang::En, Weekday::Tue) => "Tuesday",
        (Lang::En, Weekday::Wed) => "Wednesday",
        (Lang::En, Weekday::Thu) => "Thursday",
        (Lang::En, Weekday::Fri) => "Friday",
        (Lang::En, Weekday::Sat) => "Saturday",
        (Lang::En, Weekday::Sun) => "Sunday",
    }
}

/// Composes the hot-reloaded chat system prompt fresh from disk on every turn.
pub fn compose_chat_system_prompt(
    data_dir: &Path,
    lang: Lang,
    active_skill: Option<(&str, &str)>,
) -> String {
    let dir = prompts_dir(data_dir);
    let mut sections: Vec<String> = Vec::with_capacity(6);

    let soul = read_prompt_file(&dir.join("SOUL.md"));
    if !soul.is_empty() {
        sections.push(format!("# SOUL\n{}", truncate_head(&soul, SOUL_MAX_CHARS)));
    }
    let user = read_prompt_file(&dir.join("USER.md"));
    if !user.is_empty() {
        sections.push(format!("# USER\n{}", truncate_head(&user, USER_MAX_CHARS)));
    }
    let agents = read_prompt_file(&dir.join("AGENTS.md"));
    if !agents.is_empty() {
        sections.push(format!("# AGENTS\n{}", truncate_head(&agents, AGENTS_MAX_CHARS)));
    }
    let memory = read_prompt_file(&dir.join("MEMORY.md"));
    if !memory.is_empty() {
        sections.push(format!("# MEMORY\n{}", truncate_tail(&memory, MEMORY_MAX_CHARS)));
    }
    if let Some((slug, body)) = active_skill {
        let clean = strip_html_comments(body);
        if !clean.is_empty() {
            sections.push(format!(
                "# ACTIVE SKILL: /{slug}\n{}",
                truncate_head(&clean, SKILL_MAX_CHARS)
            ));
        }
    }

    if sections.is_empty() {
        sections.push(DEFAULT_FALLBACK_PROMPT.to_string());
    }

    let now = Local::now();
    let lang_str = match lang {
        Lang::Zh => "zh-CN",
        Lang::En => "en",
    };
    sections.push(format!(
        "# RUNTIME\nLocal time: {} ({}) | UI language: {lang_str}",
        now.format("%Y-%m-%d %H:%M"),
        weekday_label(now.weekday(), lang)
    ));

    sections.join("\n\n")
}

/// Composes App Pilot's background monitor system prompt using the shared `AGENTS.md`.
pub fn compose_pilot_system_prompt(data_dir: &Path) -> String {
    let dir = prompts_dir(data_dir);
    let agents = read_prompt_file(&dir.join("AGENTS.md"));
    let base = "You are Buddy App Pilot, a concise, safety-first background task monitor. \
                Do not guess completion without clear visual/OCR evidence.";
    if agents.is_empty() {
        base.to_string()
    } else {
        format!("{base}\n\n# AGENTS\n{}", truncate_head(&agents, PILOT_AGENTS_MAX_CHARS))
    }
}

fn is_valid_skill_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 40
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn extract_skill_summary(body: &str) -> String {
    for line in body.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("<!--") {
            continue;
        }
        let clean = t.trim_start_matches('#').trim();
        if !clean.is_empty() {
            return clean.chars().take(48).collect();
        }
    }
    String::new()
}

/// Returns sorted `(slug, summary)` pairs discovered inside `<data_dir>/prompts/skills/*.md`.
pub fn list_skills(data_dir: &Path) -> Vec<(String, String)> {
    let sdir = skills_dir(data_dir);
    let Ok(rd) = fs::read_dir(sdir) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext_ok = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("md"))
            .unwrap_or(false);
        if !ext_ok {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !is_valid_skill_slug(stem) {
            continue;
        }
        let body = fs::read_to_string(&path).unwrap_or_default();
        let summary = extract_skill_summary(&body);
        items.push((stem.to_string(), summary));
    }
    items.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
    items
}

fn load_skill_file(data_dir: &Path, slug: &str) -> Option<(String, String)> {
    if !is_valid_skill_slug(slug) {
        return None;
    }
    let sdir = skills_dir(data_dir);
    let direct = sdir.join(format!("{slug}.md"));
    if direct.is_file() {
        let body = fs::read_to_string(&direct).ok()?;
        return Some((slug.to_string(), body));
    }
    let rd = fs::read_dir(sdir).ok()?;
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext_ok = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("md"))
            .unwrap_or(false);
        if !ext_ok {
            continue;
        }
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            if stem.eq_ignore_ascii_case(slug) {
                let body = fs::read_to_string(&path).ok()?;
                return Some((stem.to_string(), body));
            }
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlashCommand {
    None,
    Remember(String),
    ListSkills,
    Skill {
        name: String,
        body: String,
        user_prompt: String,
    },
}

/// Parses `/remember`, `/skills`, or `/<skill>` slash commands safely (blocks path traversal).
pub fn parse_slash_command(raw: &str, data_dir: &Path) -> SlashCommand {
    let trimmed = raw.trim();
    let Some(after) = trimmed.strip_prefix('/') else {
        return SlashCommand::None;
    };
    let (token, rest) = match after.find(char::is_whitespace) {
        Some(pos) => (&after[..pos], after[pos..].trim()),
        None => (after, ""),
    };
    let lower = token.to_ascii_lowercase();
    if lower == "remember" || token == "记住" {
        return SlashCommand::Remember(rest.to_string());
    }
    if lower == "skills" || token == "技能" {
        return SlashCommand::ListSkills;
    }
    if let Some((name, body)) = load_skill_file(data_dir, token) {
        return SlashCommand::Skill {
            name,
            body,
            user_prompt: rest.to_string(),
        };
    }
    SlashCommand::None
}

/// Strips `<buddy_memory>...</buddy_memory>` tags from streamed answer text across arbitrary
/// chunk & UTF-8 boundaries, returning extracted facts at the end.
#[derive(Default)]
pub struct MemoryTagFilter {
    inside: bool,
    buf: String,
    captured: String,
    memories: Vec<String>,
}

impl MemoryTagFilter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, delta: &str) -> String {
        if delta.is_empty() {
            return String::new();
        }
        self.buf.push_str(delta);
        let mut visible = String::new();

        loop {
            if !self.inside {
                if let Some(pos) = self.buf.find(MEM_OPEN) {
                    visible.push_str(&self.buf[..pos]);
                    self.buf.drain(..pos + MEM_OPEN.len());
                    self.captured.clear();
                    self.inside = true;
                    continue;
                }
                let hold = trailing_tag_prefix_len(&self.buf, MEM_OPEN);
                let mut emit = self.buf.len().saturating_sub(hold);
                while emit > 0 && !self.buf.is_char_boundary(emit) {
                    emit -= 1;
                }
                if emit > 0 {
                    visible.push_str(&self.buf[..emit]);
                    self.buf.drain(..emit);
                }
                break;
            } else {
                if let Some(pos) = self.buf.find(MEM_CLOSE) {
                    self.captured.push_str(&self.buf[..pos]);
                    self.buf.drain(..pos + MEM_CLOSE.len());
                    let fact = normalize_fact(&self.captured);
                    if !fact.is_empty() {
                        self.memories.push(fact);
                    }
                    self.captured.clear();
                    self.inside = false;
                    continue;
                }
                let hold = trailing_tag_prefix_len(&self.buf, MEM_CLOSE);
                let mut emit = self.buf.len().saturating_sub(hold);
                while emit > 0 && !self.buf.is_char_boundary(emit) {
                    emit -= 1;
                }
                if emit > 0 {
                    self.captured.push_str(&self.buf[..emit]);
                    self.buf.drain(..emit);
                }
                break;
            }
        }

        visible
    }

    pub fn finish(mut self) -> (String, Vec<String>) {
        let mut tail_visible = String::new();
        if self.inside {
            // Unclosed tag: drop silently rather than leaking markup to UI.
            self.captured.clear();
            self.buf.clear();
        } else if !self.buf.is_empty() {
            tail_visible = std::mem::take(&mut self.buf);
        }
        (tail_visible, self.memories)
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

fn normalize_fact(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_date_prefix(line: &str) -> &str {
    let t = line.trim().trim_start_matches('-').trim();
    if let Some(rest) = t.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            return rest[end + 1..].trim();
        }
    }
    t
}

/// Appends `- [YYYY-MM-DD] <fact>` to `MEMORY.md`, deduplicating case-insensitively.
/// Returns `Ok(true)` if newly appended, `Ok(false)` if empty or duplicate.
pub fn append_memory_entry(data_dir: &Path, raw_fact: &str) -> Result<bool, String> {
    let fact = normalize_fact(raw_fact);
    if fact.is_empty() {
        return Ok(false);
    }
    ensure_default_prompts(data_dir);
    let path = prompts_dir(data_dir).join("MEMORY.md");
    let mut existing = fs::read_to_string(&path).unwrap_or_else(|_| DEFAULT_MEMORY_MD.to_string());

    let fact_lower = fact.to_lowercase();
    for line in existing.lines() {
        let t = line.trim();
        if t.starts_with('-') && strip_date_prefix(t).to_lowercase() == fact_lower {
            return Ok(false);
        }
    }

    let date = Local::now().format("%Y-%m-%d");
    if !existing.ends_with('\n') && !existing.is_empty() {
        existing.push('\n');
    }
    existing.push_str(&format!("- [{date}] {fact}\n"));
    fs::write(&path, existing).map_err(|e| format!("write MEMORY.md failed: {e}"))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("buddy_v2_prompts_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn ensure_default_prompts_creates_all_files_and_preserves_edits() {
        let dir = temp_dir("defaults");
        ensure_default_prompts(&dir);
        let p = prompts_dir(&dir);
        for f in ["SOUL.md", "USER.md", "AGENTS.md", "MEMORY.md"] {
            assert!(p.join(f).is_file(), "missing {f}");
        }
        for s in ["code.md", "translate.md", "summarize.md", "polish.md"] {
            assert!(skills_dir(&dir).join(s).is_file(), "missing skill {s}");
        }

        fs::write(p.join("SOUL.md"), "# Custom Soul\nBe witty.").unwrap();
        ensure_default_prompts(&dir);
        assert_eq!(
            fs::read_to_string(p.join("SOUL.md")).unwrap(),
            "# Custom Soul\nBe witty."
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn strip_comments_and_truncate_tail_keep_newest_entries() {
        let raw = "# USER\n<!-- remove me -->\n- 偏好：中文\n\n\n<!-- multi\nline -->\n- 城市：上海\n";
        let clean = strip_html_comments(raw);
        assert!(!clean.contains("remove me"));
        assert!(!clean.contains("multi"));
        assert!(clean.contains("偏好：中文"));
        assert!(clean.contains("城市：上海"));

        let mem = "old entry 1\nold entry 2\nnewest entry 99";
        let cut = truncate_tail(mem, 16);
        assert!(cut.contains("newest entry 99"));
        assert!(!cut.contains("old entry 1"));
    }

    #[test]
    fn compose_hot_reloads_disk_edits_and_includes_skill_and_time() {
        let dir = temp_dir("compose");
        ensure_default_prompts(&dir);
        fs::write(prompts_dir(&dir).join("USER.md"), "Name: Marcus").unwrap();

        let p1 = compose_chat_system_prompt(&dir, Lang::Zh, Some(("code", "Use idiomatic Rust")));
        assert!(p1.contains("# SOUL"));
        assert!(p1.contains("Name: Marcus"));
        assert!(p1.contains("# AGENTS"));
        assert!(p1.contains("# ACTIVE SKILL: /code"));
        assert!(p1.contains("Use idiomatic Rust"));
        assert!(p1.contains("# RUNTIME"));

        // Edit file on disk -> next call picks it up immediately with no restart
        fs::write(prompts_dir(&dir).join("USER.md"), "Name: Updated User").unwrap();
        let p2 = compose_chat_system_prompt(&dir, Lang::En, None);
        assert!(p2.contains("Name: Updated User"));
        assert!(p2.contains("UI language: en"));

        let pilot = compose_pilot_system_prompt(&dir);
        assert!(pilot.contains("App Pilot"));
        assert!(pilot.contains("# AGENTS"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_slash_commands_and_block_path_traversal() {
        let dir = temp_dir("slash");
        ensure_default_prompts(&dir);

        assert_eq!(
            parse_slash_command("/remember 喜欢简洁回答", &dir),
            SlashCommand::Remember("喜欢简洁回答".into())
        );
        assert_eq!(
            parse_slash_command("/记住 默认用 Rust", &dir),
            SlashCommand::Remember("默认用 Rust".into())
        );
        assert_eq!(parse_slash_command("/skills", &dir), SlashCommand::ListSkills);
        assert_eq!(parse_slash_command("/技能", &dir), SlashCommand::ListSkills);

        match parse_slash_command("/code fix this bug", &dir) {
            SlashCommand::Skill { name, user_prompt, body } => {
                assert_eq!(name, "code");
                assert_eq!(user_prompt, "fix this bug");
                assert!(!body.is_empty());
            }
            other => panic!("expected Skill, got {other:?}"),
        }

        // Reject path traversal
        assert_eq!(parse_slash_command("/../SOUL hello", &dir), SlashCommand::None);
        assert_eq!(parse_slash_command("/unknown hello", &dir), SlashCommand::None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn memory_tag_filter_handles_split_chunks_and_multiple_facts() {
        let mut f = MemoryTagFilter::new();
        let mut vis = String::new();
        for ch in [
            "好的",
            "<bud",
            "dy_memory>偏好",
            "Rust 回答</buddy_",
            "memory>\n还有别的吗？",
            "<buddy_memory>住在",
            "上海</buddy_memory>",
        ] {
            vis.push_str(&f.push(ch));
        }
        let (tail, mems) = f.finish();
        vis.push_str(&tail);
        assert_eq!(vis, "好的\n还有别的吗？");
        assert_eq!(mems, vec!["偏好Rust 回答", "住在上海"]);
    }

    #[test]
    fn append_memory_entry_persists_and_deduplicates() {
        let dir = temp_dir("mem_append");
        assert_eq!(append_memory_entry(&dir, "喜欢简洁回答").unwrap(), true);
        assert_eq!(append_memory_entry(&dir, "  喜欢简洁回答  ").unwrap(), false);
        assert_eq!(append_memory_entry(&dir, "   ").unwrap(), false);
        assert_eq!(append_memory_entry(&dir, "Prefer English").unwrap(), true);
        assert_eq!(append_memory_entry(&dir, "prefer english").unwrap(), false);

        let content = fs::read_to_string(prompts_dir(&dir).join("MEMORY.md")).unwrap();
        assert_eq!(content.matches("喜欢简洁回答").count(), 1);
        assert_eq!(content.matches("Prefer English").count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
