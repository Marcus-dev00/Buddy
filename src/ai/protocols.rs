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

fn chat_endpoint(cfg: &AiConfig) -> String {
    let base = normalize_base(cfg);
    match cfg.provider {
        AiProvider::OpenAi | AiProvider::Ollama => {
            if base.ends_with("/chat/completions") {
                base
            } else if base.ends_with("/v1") {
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
            let models_url = if base.ends_with("/v1") {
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
}
