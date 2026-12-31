//! Music subsystem: SMTC multi-player control, LRCLIB synced lyrics, and optional WASAPI rhythm.

pub mod lyrics;
pub mod rhythm;
pub mod smtc;

pub use lyrics::{active_lyric_index, compute_lyric_context, fetch_lrclib_async, LyricLine};
pub use rhythm::start_rhythm_worker;
pub use smtc::{MusicAction, MusicController, MusicSnapshot};
