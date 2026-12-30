//! Single-session AI chat history persistence (`%LOCALAPPDATA%\Buddy\chat_history.json`).
//! Intentionally omits heavy image base64 payloads so restarts stay fast and lightweight.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

use crate::ai::ChatMessage;

const HISTORY_FILE: &str = "chat_history.json";
const MAX_PERSISTED_MESSAGES: usize = 60;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PersistedMessage {
    role: String,
    text: String,
    #[serde(default)]
    thought: String,
    #[serde(default)]
    attachment_label: Option<String>,
}

pub fn load_chat_history(data_dir: &Path) -> Vec<ChatMessage> {
    let path = data_dir.join(HISTORY_FILE);
    let Ok(raw) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(items) = serde_json::from_str::<Vec<PersistedMessage>>(&raw) else {
        return Vec::new();
    };
    items
        .into_iter()
        .map(|m| ChatMessage {
            role: m.role,
            text: m.text,
            thought: m.thought,
            thought_expanded: false,
            attachment_label: m.attachment_label,
            image_jpeg_b64: None,
        })
        .collect()
}

pub fn save_chat_history(data_dir: &Path, messages: &[ChatMessage]) {
    let filtered: Vec<PersistedMessage> = messages
        .iter()
        .filter(|m| !m.text.trim().is_empty() || !m.thought.trim().is_empty())
        .map(|m| PersistedMessage {
            role: m.role.clone(),
            text: m.text.clone(),
            thought: m.thought.clone(),
            attachment_label: m.attachment_label.clone(),
        })
        .collect();
    let start = filtered.len().saturating_sub(MAX_PERSISTED_MESSAGES);
    let tail = &filtered[start..];

    let _ = fs::create_dir_all(data_dir);
    let path = data_dir.join(HISTORY_FILE);
    let tmp = data_dir.join("chat_history.json.tmp");
    if let Ok(json) = serde_json::to_string_pretty(tail) {
        if fs::write(&tmp, json).is_ok() {
            if path.exists() {
                let _ = fs::remove_file(&path);
            }
            let _ = fs::rename(&tmp, &path);
        }
    }
}

pub fn clear_chat_history(data_dir: &Path) {
    let _ = fs::remove_file(data_dir.join(HISTORY_FILE));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_history_roundtrip_truncates_and_clears() {
        let dir = std::env::temp_dir().join(format!("buddy_v2_hist_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut msgs = Vec::new();
        for i in 0..75 {
            msgs.push(ChatMessage {
                role: if i % 2 == 0 { "user" } else { "assistant" }.into(),
                text: format!("msg {i}"),
                thought: String::new(),
                thought_expanded: true,
                attachment_label: if i == 74 { Some("pic.png".into()) } else { None },
                image_jpeg_b64: Some("huge_base64".into()),
            });
        }
        // Empty message should be skipped
        msgs.push(ChatMessage {
            role: "assistant".into(),
            text: "   ".into(),
            thought: String::new(),
            thought_expanded: false,
            attachment_label: None,
            image_jpeg_b64: None,
        });

        save_chat_history(&dir, &msgs);
        let loaded = load_chat_history(&dir);
        assert_eq!(loaded.len(), MAX_PERSISTED_MESSAGES);
        assert_eq!(loaded[0].text, "msg 15");
        assert_eq!(loaded.last().unwrap().text, "msg 74");
        assert_eq!(loaded.last().unwrap().attachment_label.as_deref(), Some("pic.png"));
        assert!(loaded.last().unwrap().image_jpeg_b64.is_none());
        assert!(!loaded.last().unwrap().thought_expanded);

        clear_chat_history(&dir);
        assert!(load_chat_history(&dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
