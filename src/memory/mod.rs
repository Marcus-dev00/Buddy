//! M3 Memory core: pure Win32 WIC media helpers, offline Windows OCR,
//! SQLite FTS5 7-day vault, clipboard listener, and screenshot folder watcher.

pub mod db;
pub mod media;
pub mod ocr;
pub mod watchers;

pub use db::{now_ms, MemoryDb, MemoryFilter, MemoryItem};
pub use media::{BgraImage, SelfCopyGuard};
pub use watchers::{start_clipboard_watcher, start_screenshot_folder_watcher};
