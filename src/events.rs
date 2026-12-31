//! Unified command & event bus for the UI thread.
//!
//! Keeps a clean seam so background workers (M2–M4) and future remote clients
//! (V2 BuddyMobile) drive the island identically without touching rendering internals.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::config::{AiConfig, Config};
use crate::controls::ControlsSnapshot;
use crate::memory::BgraImage;
use crate::music::{LyricLine, MusicSnapshot};
use crate::notifications::NotificationItem;
use crate::osd::OsdKind;
use crate::pilot::PilotStatus;
use crate::ui::PanelId;
use crate::updater::UpdateCheckOutcome;
use crate::vitals::WeatherSnapshot;

pub const WM_APP_EVENT: u32 = WM_APP + 10;
pub const WM_APP_TRAY: u32 = WM_APP + 11;

/// Actions sent to the UI thread from tray, Settings, hotkeys, or future V2 remote bridge.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum AppCommand {
    OpenIsland(Option<PanelId>),
    CloseIsland,
    ToggleIsland,
    SwitchTab(PanelId),
    ToggleIdleFace,
    OpenSettings,
    OpenSettingsAi,
    PreviewConfig(Config),
    ApplyConfig(Config),
    TestAiConnection(AiConfig),
    ExportBackup,
    OpenDataFolder,
    StartSnip,
    OpenTimerBar,
    ToggleQuickSearch,
    CloseQuickLook,
    Quit,
}

/// Notifications pushed from background workers back to the UI thread.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum AppEvent {
    Command(AppCommand),
    ThemeAccentUpdated { wallpaper: Option<(u8, u8, u8)>, windows: (u8, u8, u8) },
    MusicUpdated(Box<MusicSnapshot>),
    LyricsLoaded { key: String, lines: Vec<LyricLine> },
    RhythmLevel(f32),
    ControlsUpdated(ControlsSnapshot),
    Osd(OsdKind),
    NotificationsSynced {
        items: Vec<NotificationItem>,
        new_arrivals: Vec<NotificationItem>,
        icons: Vec<(String, Option<BgraImage>)>,
    },
    SnipFinished,
    DragHoverStart,
    FilesDropped(Vec<PathBuf>),
    MemoryUpdated,
    MemoryOcrDone { memory_id: Option<i64>, result: Result<String, String> },
    QuickSearchClosed,
    QuickSearchAskAi(String),
    QuickLookTrigger(isize),
    QuickLookToggle,
    QuickLookClosed,
    AiStreamDelta { stream_id: u64, thought: String, text: String },
    AiStreamDone { stream_id: u64, error: Option<String>, memories: Vec<String> },
    AiTestResult(Result<u64, String>),
    OllamaDetected(Vec<String>),
    PilotStatusChanged(PilotStatus),
    WeatherUpdated(Result<WeatherSnapshot, String>),
    UpdateChecked(Result<UpdateCheckOutcome, String>),
    UpdateDownloadProgress(u8),
    UpdateDownloadFinished(Result<PathBuf, String>),
}

#[derive(Clone)]
pub struct EventBus {
    inner: Arc<Mutex<(isize, VecDeque<AppEvent>)>>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self {
            inner: Arc::new(Mutex::new((0, VecDeque::new()))),
        }
    }
}

impl EventBus {
    pub fn bind_hwnd(&self, hwnd: HWND) {
        if let Ok(mut g) = self.inner.lock() {
            g.0 = hwnd.0 as isize;
        }
    }

    pub fn send(&self, event: AppEvent) {
        let hwnd_raw = if let Ok(mut g) = self.inner.lock() {
            g.1.push_back(event);
            g.0
        } else {
            return;
        };
        if hwnd_raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd_raw as *mut _)),
                    WM_APP_EVENT,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    pub fn send_cmd(&self, cmd: AppCommand) {
        self.send(AppEvent::Command(cmd));
    }

    pub fn drain(&self) -> Vec<AppEvent> {
        if let Ok(mut g) = self.inner.lock() {
            g.1.drain(..).collect()
        } else {
            Vec::new()
        }
    }
}
