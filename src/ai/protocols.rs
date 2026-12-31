//! Multi-protocol streaming AI transport (OpenAI-compatible / Ollama / Anthropic / Gemini)
//! built directly on WinHTTP SSE streaming.

use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

use crate::ai::prompts::MemoryTagFilter;
use crate::ai::thinking::ThoughtTagSplitter;
use crate::ai::web::{format_web_context, search_web};
use crate::config::{AiConfig, AiProvider};
use crate::events::{AppEvent, EventBus};
use crate::net::{http_get_url, http_post_json, http_post_json_stream};

#[derive(Clone, Debug)]
pub struct ChatMessage {
    pub role: String, // "user" | "assistant"
    pub text: String,
    pub thought: String,
    pub thought_expanded: bool,
    #[allow(dead_code)]
    pub attachment_label: Option<String>,
    pub image_jpeg_b64: Option<String>,
}

const DEFAULT_SYSTEM_PROMPT: &str =
    "You are Buddy, a concise, accurate Windows Dynamic Island AI assistant. \
     Respond in the user's language using clear plain text or brief markdown code blocks when helpful.";

fn normalize_base(cfg: &AiConfig) -> String {
    cfg.base_url.trim().trim_end_matches('/').to_string()
}

fn has_versioned_api_suffix(base: &str) -> bool {
    let last = base.rsplit('/').next().unwrap_or("");
    let mut chars = last.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if first != 'v' && first != 'V' {
        return false;
    }
    let rest: String = chars.collect();
    !rest.is_empty()
        && rest.starts_with(|c: char| c.is_ascii_digit())
        && rest.chars().all(|c| c.is_ascii_alphanumeric())
}

#[derive(Clone, Copy, Debug)]
pub struct AiPreset {
    pub id: u8,
    pub label_zh: &'static str,
    pub label_en: &'static str,
    pub badge_zh: &'static str,
    pub badge_en: &'static str,
    pub short_tag_zh: &'static str,
    pub short_tag_en: &'static str,
    pub is_free: bool,
    pub provider: AiProvider,
    pub base_url: &'static str,
    pub model: &'static str,
    pub key_url: &'static str,
    pub match_host: &'static str,
}

pub const AI_PRESETS: &[AiPreset] = &[
    AiPreset {
        id: 0,
        label_zh: "智谱 GLM",
        label_en: "Zhipu GLM",
        badge_zh: "免费·直连",
        badge_en: "Free",
        short_tag_zh: "免费",
        short_tag_en: "Free",
        is_free: true,
        provider: AiProvider::OpenAi,
        base_url: "https://open.bigmodel.cn/api/paas/v4",
        model: "glm-4.7-flash",
        key_url: "https://open.bigmodel.cn/usercenter/proj-mgmt/apikeys",
        match_host: "open.bigmodel.cn",
    },
    AiPreset {
        id: 1,
        label_zh: "硅基流动",
        label_en: "SiliconFlow",
        badge_zh: "免费·直连",
        badge_en: "Free",
        short_tag_zh: "免费",
        short_tag_en: "Free",
        is_free: true,
        provider: AiProvider::OpenAi,
        base_url: "https://api.siliconflow.cn/v1",
        model: "Qwen/Qwen2.5-7B-Instruct",
        key_url: "https://cloud.siliconflow.cn/account/ak",
        match_host: "api.siliconflow.cn",
    },
    AiPreset {
        id: 2,
        label_zh: "魔搭 ModelScope",
        label_en: "ModelScope",
        badge_zh: "免费·直连",
        badge_en: "Free",
        short_tag_zh: "免费",
        short_tag_en: "Free",
        is_free: true,
        provider: AiProvider::OpenAi,
        base_url: "https://api-inference.modelscope.cn/v1",
        model: "Qwen/Qwen3.5-27B",
        key_url: "https://modelscope.cn/my/myaccesstoken",
        match_host: "api-inference.modelscope.cn",
    },
    AiPreset {
        id: 3,
        label_zh: "Gemini",
        label_en: "Gemini",
        badge_zh: "免费·识图",
        badge_en: "Free",
        short_tag_zh: "免费",
        short_tag_en: "Free",
        is_free: true,
        provider: AiProvider::Gemini,
        base_url: "https://generativelanguage.googleapis.com",
        model: "gemini-3.8-flash",
        key_url: "https://aistudio.google.com/apikey",
        match_host: "generativelanguage.googleapis.com",
    },
    AiPreset {
        id: 4,
        label_zh: "OpenRouter",
        label_en: "OpenRouter",
        badge_zh: "免费·路由",
        badge_en: "Free",
        short_tag_zh: "免费",
        short_tag_en: "Free",
        is_free: true,
        provider: AiProvider::OpenAi,
        base_url: "https://openrouter.ai/api/v1",
        model: "openrouter/free",
        key_url: "https://openrouter.ai/keys",
        match_host: "openrouter.ai",
    },
    AiPreset {
        id: 5,
        label_zh: "本地 Ollama",
        label_en: "Local Ollama",
        badge_zh: "离线免Key",
        badge_en: "Offline",
        short_tag_zh: "离线",
        short_tag_en: "Local",
        is_free: true,
        provider: AiProvider::Ollama,
        base_url: "http://127.0.0.1:11434/v1",
        model: "qwen2.5:7b",
        key_url: "https://ollama.com/download",
        match_host: "127.0.0.1:11434",
    },
];

pub fn preset_by_id(id: u8) -> Option<&'static AiPreset> {
    AI_PRESETS.iter().find(|p| p.id == id)
}

pub fn match_preset(provider: AiProvider, base_url: &str) -> Option<&'static AiPreset> {
    let norm = base_url.trim().to_ascii_lowercase();
    AI_PRESETS
        .iter()
        .find(|p| p.provider == provider && norm.contains(p.match_host))
}

pub fn key_url_for(provider: AiProvider, base_url: &str) -> &'static str {
    if let Some(p) = match_preset(provider, base_url) {
        return p.key_url;
    }
    match provider {
        AiProvider::OpenAi => "https://platform.openai.com/api-keys",
        AiProvider::Anthropic => "https://console.anthropic.com/settings/keys",
        AiProvider::Gemini => "https://aistudio.google.com/apikey",
        AiProvider::Ollama => "https://ollama.com/download",
    }
}

pub fn parse_ollama_tags(body: &[u8]) -> Vec<String> {
    let Ok(val) = serde_json::from_slice::<Value>(body) else {
        return Vec::new();
    };
    val.get("models")
        .and_then(|m| m.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    item.get("name")
                        .and_then(|n| n.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn detect_ollama_async(bus: EventBus) {
    std::thread::spawn(move || {
        let models = match http_get_url("http://127.0.0.1:11434/api/tags", &[], 64 * 1024) {
            Ok((200, bytes)) => parse_ollama_tags(&bytes),
            _ => Vec::new(),
        };
        bus.send(AppEvent::OllamaDetected(models));
    });
}

fn chat_endpoint(cfg: &AiConfig) -> String {
    let base = normalize_base(cfg);
    match cfg.provider {
        AiProvider::OpenAi | AiProvider::Ollama => {
            if base.ends_with("/chat/completions") {
                base
            } else if has_versioned_api_suffix(&base) {
                format!("{base}/chat/completions")
            } else {
                format!("{base}/v1/chat/completions")
            }
        }
        AiProvider::Anthropic => {
            if base.ends_with("/messages") {
                base
            } else if base.ends_with("/v1") {
                format!("{base}/messages")
            } else {
                format!("{base}/v1/messages")
            }
        }
        AiProvider::Gemini => {
            let model = cfg.model.trim().trim_start_matches("models/");
            if base.ends_with("/v1beta") || base.ends_with("/v1") {
                format!("{base}/models/{model}:streamGenerateContent?alt=sse")
            } else {
                format!("{base}/v1beta/models/{model}:streamGenerateContent?alt=sse")
            }
        }
    }
}

fn build_auth_headers(cfg: &AiConfig) -> Vec<(String, String)> {
    let mut h = Vec::new();
    let key = cfg.api_key.trim();
    match cfg.provider {
        AiProvider::OpenAi | AiProvider::Ollama => {
            if !key.is_empty() {
                h.push(("Authorization".into(), format!("Bearer {key}")));
            }
        }
        AiProvider::Anthropic => {
            if !key.is_empty() {
                h.push(("x-api-key".into(), key.to_string()));
            }
            h.push(("anthropic-version".into(), "2023-06-01".into()));
        }
        AiProvider::Gemini => {
            if !key.is_empty() {
                h.push(("x-goog-api-key".into(), key.to_string()));
            }
        }
    }
    h
}

fn build_request_body(
    cfg: &AiConfig,
    history: &[ChatMessage],
    system_prompt: &str,
    stream: bool,
    with_native_thinking: bool,
) -> Value {
    match cfg.provider {
        AiProvider::OpenAi | AiProvider::Ollama => {
            let mut msgs = vec![json!({ "role": "system", "content": system_prompt })];
            for m in history {
                if m.role == "user" && m.image_jpeg_b64.is_some() {
                    let b64 = m.image_jpeg_b64.as_deref().unwrap_or("");
                    msgs.push(json!({
                        "role": "user",
                        "content": [
                            { "type": "text", "text": m.text },
                            {
                                "type": "image_url",
                                "image_url": { "url": format!("data:image/jpeg;base64,{b64}") }
                            }
                        ]
                    }));
                } else {
                    msgs.push(json!({ "role": m.role, "content": m.text }));
                }
            }
            json!({
                "model": cfg.model.trim(),
                "messages": msgs,
                "stream": stream,
            })
        }
        AiProvider::Anthropic => {
            let mut msgs = Vec::new();
            for m in history {
                if m.role == "user" && m.image_jpeg_b64.is_some() {
                    let b64 = m.image_jpeg_b64.as_deref().unwrap_or("");
                    msgs.push(json!({
                        "role": "user",
                        "content": [
                            {
                                "type": "image",
                                "source": {
                                    "type": "base64",
                                    "media_type": "image/jpeg",
                                    "data": b64
                                }
                            },
                            { "type": "text", "text": m.text }
                        ]
                    }));
                } else {
                    msgs.push(json!({ "role": m.role, "content": m.text }));
                }
            }
            let mut body = json!({
                "model": cfg.model.trim(),
                "max_tokens": if with_native_thinking { 4096 } else { 2048 },
                "system": system_prompt,
                "messages": msgs,
                "stream": stream,
            });
            if with_native_thinking {
                body["thinking"] = json!({ "type": "enabled", "budget_tokens": 1536 });
            }
            body
        }
        AiProvider::Gemini => {
            let mut contents = Vec::new();
            for m in history {
                let role = if m.role == "assistant" { "model" } else { "user" };
                let mut parts = vec![json!({ "text": m.text })];
                if m.role == "user" {
                    if let Some(b64) = &m.image_jpeg_b64 {
                        parts.push(json!({
                            "inline_data": {
                                "mime_type": "image/jpeg",
                                "data": b64
                            }
                        }));
                    }
                }
                contents.push(json!({ "role": role, "parts": parts }));
            }
            json!({
                "systemInstruction": { "parts": [{ "text": system_prompt }] },
                "contents": contents,
            })
        }
    }
}

/// Parses a single SSE JSON payload into `(thought_delta, text_delta)`.
pub fn parse_sse_delta(provider: AiProvider, data_json: &str) -> (String, String) {
    let trimmed = data_json.trim();
    if trimmed.is_empty() || trimmed == "[DONE]" {
        return (String::new(), String::new());
    }
    let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
        return (String::new(), String::new());
    };
    let mut thought = String::new();
    let mut text = String::new();

    match provider {
        AiProvider::OpenAi | AiProvider::Ollama => {
            if let Some(delta) = val
                .pointer("/choices/0/delta")
                .or_else(|| val.pointer("/choices/0/message"))
            {
                if let Some(r) = delta
                    .get("reasoning_content")
                    .or_else(|| delta.get("reasoning"))
                    .and_then(|v| v.as_str())
                {
                    thought.push_str(r);
                }
                if let Some(c) = delta.get("content").and_then(|v| v.as_str()) {
                    text.push_str(c);
                }
            }
        }
        AiProvider::Anthropic => {
            if let Some(delta) = val.get("delta") {
                match delta.get("type").and_then(|v| v.as_str()) {
                    Some("thinking_delta") => {
                        if let Some(t) = delta.get("thinking").and_then(|v| v.as_str()) {
                            thought.push_str(t);
                        }
                    }
                    Some("text_delta") => {
                        if let Some(t) = delta.get("text").and_then(|v| v.as_str()) {
                            text.push_str(t);
                        }
                    }
                    _ => {}
                }
            } else if let Some(arr) = val.get("content").and_then(|v| v.as_array()) {
                for b in arr {
                    if b.get("type").and_then(|v| v.as_str()) == Some("text") {
                        if let Some(t) = b.get("text").and_then(|v| v.as_str()) {
                            text.push_str(t);
                        }
                    }
                }
            }
        }
        AiProvider::Gemini => {
            if let Some(parts) = val
                .pointer("/candidates/0/content/parts")
                .and_then(|v| v.as_array())
            {
                for part in parts {
                    let is_thought = part.get("thought").and_then(|v| v.as_bool()).unwrap_or(false);
                    if let Some(t) = part.get("text").and_then(|v| v.as_str()) {
                        if is_thought {
                            thought.push_str(t);
                        } else {
                            text.push_str(t);
                        }
                    }
                }
            }
        }
    }
    (thought, text)
}

pub fn stream_chat_turn(
    cfg: AiConfig,
    system_prompt: String,
    history: Vec<ChatMessage>,
    do_web_search: bool,
    stream_id: u64,
    cancel: Arc<AtomicBool>,
    bus: EventBus,
) {
    std::thread::spawn(move || {
        let mut sys = if system_prompt.trim().is_empty() {
            DEFAULT_SYSTEM_PROMPT.to_string()
        } else {
            system_prompt
        };
        if do_web_search {
            if let Some(last_user) = history.iter().rev().find(|m| m.role == "user") {
                if let Ok(hits) = search_web(&last_user.text, 4) {
                    let ctx = format_web_context(&hits);
                    if !ctx.is_empty() {
                        sys.push_str("\n\n");
                        sys.push_str(&ctx);
                    }
                }
            }
        }

        let endpoint = chat_endpoint(&cfg);
        let auth_owned = build_auth_headers(&cfg);
        let auth_refs: Vec<(&str, &str)> = auth_owned
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();

        let try_native_think = cfg.provider == AiProvider::Anthropic && cfg.thinking_enabled;
        let run = |native_think: bool| -> Result<Vec<String>, String> {
            let body_val = build_request_body(&cfg, &history, &sys, true, native_think);
            let body_bytes = serde_json::to_vec(&body_val).map_err(|e| e.to_string())?;
            let mut line_buf = String::new();
            let mut byte_rem = Vec::new();
            let mut splitter = ThoughtTagSplitter::new(cfg.thinking_enabled);
            let mut mem_filter = MemoryTagFilter::new();

            http_post_json_stream(&endpoint, &auth_refs, &body_bytes, &cancel, &mut |chunk| {
                byte_rem.extend_from_slice(chunk);
                let valid_len = match std::str::from_utf8(&byte_rem) {
                    Ok(_) => byte_rem.len(),
                    Err(e) => e.valid_up_to(),
                };
                if valid_len == 0 {
                    return;
                }
                let txt = String::from_utf8_lossy(&byte_rem[..valid_len]).into_owned();
                byte_rem.drain(..valid_len);
                line_buf.push_str(&txt);

                while let Some(nl) = line_buf.find('\n') {
                    let line = line_buf[..nl].trim_end_matches('\r').to_string();
                    line_buf.drain(..=nl);
                    let Some(data) = line.strip_prefix("data:") else {
                        continue;
                    };
                    let (raw_t, raw_a) = parse_sse_delta(cfg.provider, data);
                    let mut out_t = raw_t;
                    let mut out_a = String::new();
                    if !raw_a.is_empty() {
                        let (st, sa) = splitter.push(&raw_a);
                        out_t.push_str(&st);
                        if !sa.is_empty() {
                            out_a.push_str(&mem_filter.push(&sa));
                        }
                    }
                    if !out_t.is_empty() || !out_a.is_empty() {
                        bus.send(AppEvent::AiStreamDelta {
                            stream_id,
                            thought: out_t,
                            text: out_a,
                        });
                    }
                }
            })?;

            let (ft, fa) = splitter.finish();
            let mut tail_a = if !fa.is_empty() {
                mem_filter.push(&fa)
            } else {
                String::new()
            };
            let (mem_tail, memories) = mem_filter.finish();
            tail_a.push_str(&mem_tail);
            if !ft.is_empty() || !tail_a.is_empty() {
                bus.send(AppEvent::AiStreamDelta {
                    stream_id,
                    thought: ft,
                    text: tail_a,
                });
            }
            Ok(memories)
        };

        let res = match run(try_native_think) {
            Err(e) if try_native_think && e.contains("HTTP 400") => run(false),
            other => other,
        };

        match res {
            Ok(memories) => bus.send(AppEvent::AiStreamDone {
                stream_id,
                error: None,
                memories,
            }),
            Err(e) => bus.send(AppEvent::AiStreamDone {
                stream_id,
                error: Some(e).filter(|s| s != "Cancelled"),
                memories: Vec::new(),
            }),
        }
    });
}

/// Non-streaming one-shot completion used by App Pilot vision/status checks.
pub fn one_shot_prompt(
    cfg: &AiConfig,
    system: &str,
    user_prompt: &str,
    image_jpeg_b64: Option<&str>,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let base = normalize_base(cfg);
    let endpoint = match cfg.provider {
        AiProvider::Gemini => {
            let model = cfg.model.trim().trim_start_matches("models/");
            if base.ends_with("/v1beta") || base.ends_with("/v1") {
                format!("{base}/models/{model}:generateContent")
            } else {
                format!("{base}/v1beta/models/{model}:generateContent")
            }
        }
        _ => chat_endpoint(cfg),
    };
    let auth_owned = build_auth_headers(cfg);
    let auth_refs: Vec<(&str, &str)> = auth_owned
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let msg = ChatMessage {
        role: "user".into(),
        text: user_prompt.into(),
        thought: String::new(),
        thought_expanded: false,
        attachment_label: None,
        image_jpeg_b64: image_jpeg_b64.map(|s| s.to_string()),
    };
    let body = build_request_body(cfg, &[msg], system, false, false);
    let body_bytes = serde_json::to_vec(&body).map_err(|e| e.to_string())?;
    let resp = http_post_json(&endpoint, &auth_refs, &body_bytes, cancel)?;
    let s = String::from_utf8_lossy(&resp);
    let (_, text) = parse_sse_delta(cfg.provider, &s);
    if text.is_empty() {
        Err("Empty model response".into())
    } else {
        Ok(text)
    }
}

/// Tests endpoint connectivity & API key, returning round-trip latency in ms.
pub fn test_connection(cfg: &AiConfig) -> Result<u64, String> {
    let base = normalize_base(cfg);
    if base.is_empty() {
        return Err("Base URL is empty".into());
    }
    if !cfg.is_local() && cfg.api_key.trim().is_empty() {
        return Err("API Key required".into());
    }
    let auth_owned = build_auth_headers(cfg);
    let auth_refs: Vec<(&str, &str)> = auth_owned
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();

    let started = Instant::now();
    let cancel = AtomicBool::new(false);
    match cfg.provider {
        AiProvider::Gemini => {
            let model = cfg.model.trim().trim_start_matches("models/");
            let url = if base.ends_with("/v1beta") || base.ends_with("/v1") {
                format!("{base}/models/{model}")
            } else {
                format!("{base}/v1beta/models/{model}")
            };
            let (st, body) = http_get_url(&url, &auth_refs, 8192)?;
            if st >= 400 {
                return Err(format!("HTTP {st}: {}", String::from_utf8_lossy(&body).chars().take(100).collect::<String>()));
            }
        }
        AiProvider::Anthropic => {
            let url = chat_endpoint(cfg);
            let body = serde_json::to_vec(&json!({
                "model": cfg.model.trim(),
                "max_tokens": 1,
                "messages": [{ "role": "user", "content": "hi" }]
            }))
            .map_err(|e| e.to_string())?;
            let _ = http_post_json(&url, &auth_refs, &body, &cancel)?;
        }
        AiProvider::OpenAi | AiProvider::Ollama => {
            let models_url = if has_versioned_api_suffix(&base) {
                format!("{base}/models")
            } else {
                format!("{base}/v1/models")
            };
            let (st, body) = http_get_url(&models_url, &auth_refs, 16_384)?;
            if st == 404 || st == 405 {
                let url = chat_endpoint(cfg);
                let req_body = serde_json::to_vec(&json!({
                    "model": cfg.model.trim(),
                    "max_tokens": 1,
                    "messages": [{ "role": "user", "content": "hi" }]
                }))
                .map_err(|e| e.to_string())?;
                let _ = http_post_json(&url, &auth_refs, &req_body, &cancel)?;
            } else if st >= 400 {
                return Err(format!("HTTP {st}: {}", String::from_utf8_lossy(&body).chars().take(100).collect::<String>()));
            }
        }
    }
    Ok(started.elapsed().as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sse_deltas_for_all_providers() {
        let oa = r#"{"choices":[{"delta":{"reasoning_content":"hmm","content":"hi"}}]}"#;
        assert_eq!(parse_sse_delta(AiProvider::OpenAi, oa), ("hmm".into(), "hi".into()));

        let an_t = r#"{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"step"}}"#;
        let an_a = r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"ok"}}"#;
        assert_eq!(parse_sse_delta(AiProvider::Anthropic, an_t), ("step".into(), "".into()));
        assert_eq!(parse_sse_delta(AiProvider::Anthropic, an_a), ("".into(), "ok".into()));

        let gm = r#"{"candidates":[{"content":{"parts":[{"text":"plan","thought":true},{"text":"done"}]}}]}"#;
        assert_eq!(parse_sse_delta(AiProvider::Gemini, gm), ("plan".into(), "done".into()));
    }

    #[test]
    fn versioned_base_urls_build_correct_endpoints() {
        let mk = |provider, base_url: &str, model: &str| AiConfig {
            provider,
            base_url: base_url.into(),
            api_key: "k".into(),
            model: model.into(),
            web_search: false,
            thinking_enabled: false,
        };
        assert_eq!(
            chat_endpoint(&mk(AiProvider::OpenAi, "https://open.bigmodel.cn/api/paas/v4", "glm-4.7-flash")),
            "https://open.bigmodel.cn/api/paas/v4/chat/completions"
        );
        assert_eq!(
            chat_endpoint(&mk(AiProvider::OpenAi, "https://api.siliconflow.cn/v1/", "Qwen/Qwen2.5-7B-Instruct")),
            "https://api.siliconflow.cn/v1/chat/completions"
        );
        assert_eq!(
            chat_endpoint(&mk(AiProvider::OpenAi, "https://api-inference.modelscope.cn/v1", "Qwen/Qwen3.5-27B")),
            "https://api-inference.modelscope.cn/v1/chat/completions"
        );
        assert_eq!(
            chat_endpoint(&mk(AiProvider::OpenAi, "https://openrouter.ai/api/v1", "openrouter/free")),
            "https://openrouter.ai/api/v1/chat/completions"
        );
        assert_eq!(
            chat_endpoint(&mk(AiProvider::OpenAi, "https://example.com", "m")),
            "https://example.com/v1/chat/completions"
        );
        assert_eq!(
            chat_endpoint(&mk(AiProvider::Gemini, "https://generativelanguage.googleapis.com", "gemini-3.8-flash")),
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.8-flash:streamGenerateContent?alt=sse"
        );
    }

    #[test]
    fn matches_curated_presets_and_key_urls() {
        assert_eq!(AI_PRESETS.len(), 6);
        assert!(AI_PRESETS.iter().all(|p| p.is_free));
        let zp = match_preset(AiProvider::OpenAi, "https://open.bigmodel.cn/api/paas/v4/").unwrap();
        assert_eq!(zp.id, 0);
        assert!(zp.is_free);
        assert_eq!(
            key_url_for(AiProvider::OpenAi, "https://open.bigmodel.cn/api/paas/v4"),
            "https://open.bigmodel.cn/usercenter/proj-mgmt/apikeys"
        );
        let ms = match_preset(AiProvider::OpenAi, "https://api-inference.modelscope.cn/v1").unwrap();
        assert_eq!(ms.id, 2);
        assert_eq!(
            key_url_for(AiProvider::OpenAi, "https://api-inference.modelscope.cn/v1"),
            "https://modelscope.cn/my/myaccesstoken"
        );
        let ol = match_preset(AiProvider::Ollama, "http://127.0.0.1:11434/v1").unwrap();
        assert_eq!(ol.id, 5);
        assert_eq!(
            key_url_for(AiProvider::Anthropic, "https://api.anthropic.com"),
            "https://console.anthropic.com/settings/keys"
        );
        assert!(match_preset(AiProvider::OpenAi, "https://custom.local/v1").is_none());
    }

    #[test]
    fn parses_ollama_tags_json() {
        let body = br#"{"models":[{"name":"qwen2.5:7b"},{"name":"llama3.2:3b"},{"name":""}]}"#;
        assert_eq!(parse_ollama_tags(body), vec!["qwen2.5:7b", "llama3.2:3b"]);
        assert!(parse_ollama_tags(b"invalid").is_empty());
    }
}
