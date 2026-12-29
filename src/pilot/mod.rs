//! M4 App Pilot: 1-time approved short takeover (UIA-first + vision fallback + E-Stop)
//! followed by silent background `PrintWindow` watching and Dynamic Island alerts.

pub mod capture;
pub mod engine;
pub mod input;
pub mod uia;

pub use capture::active_external_window;
pub use engine::{parse_pilot_request, PilotController, PilotStatus};
