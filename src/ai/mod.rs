//! M4 AI Assistant core: thinking-tag stream splitter, DuckDuckGo web search,
//! and multi-protocol SSE streaming (OpenAI-compatible / Anthropic / Gemini / Ollama).

pub mod protocols;
pub mod thinking;
pub mod web;

pub use protocols::{one_shot_prompt, stream_chat_turn, test_connection, ChatMessage};
pub use thinking::extract_first_code_block;
