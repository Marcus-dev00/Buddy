//! M4 AI Assistant core: hot-reloaded Markdown prompt system, thinking-tag stream
//! splitter, DuckDuckGo web search, and multi-protocol SSE streaming.

pub mod history;
pub mod markdown;
pub mod prompts;
pub mod protocols;
pub mod thinking;
pub mod web;

pub use history::{clear_chat_history, load_chat_history, save_chat_history};
pub use markdown::{
    extract_code_block_by_index, parse_markdown, InlineStyle, MdBlock, StyledText,
};
pub use prompts::{
    append_memory_entry, compose_chat_system_prompt, ensure_default_prompts, list_skills,
    parse_slash_command, prompts_dir, SlashCommand,
};
pub use protocols::{one_shot_prompt, stream_chat_turn, test_connection, ChatMessage};
