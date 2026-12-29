# Buddy v2 — Pure Rust Native Dynamic Island

> Branch `v2-native`. The previous Tauri + React implementation is archived intact on branch `legacy/v1-tauri`.

## Product Positioning
- **80% system efficiency Dynamic Island + 20% fast AI & App Pilot**
- **100% Pure Rust native**: Direct2D + DirectWrite + `Windows.UI.Composition` (zero WebView2, zero JS/Node runtime)
- **Target footprint**: ~4–6 MB single executable, ~25–45 MB idle memory, ~0% idle CPU
- **Dual idle faces** (switchable in Settings / Tray / Controls):
  - **Tool Pill (default)**: Live time/date, active media title/lyrics (M2), subtle App Pilot watch dot (M4)
  - **Buddy Glowing Eyes**: Signature cursor-tracking glowing eyes, natural blinks, idle nap (`◡ ◡` + `zZ`), music rhythm (M2)
- **Glass & fallback**: Windows 11 native Acrylic host backdrop blur (`CreateHostBackdropBrush`) with Wallpaper / Windows Accent / Cyan themes and adjustable opacity; graceful dark translucent fallback on Windows 10 or when transparency effects are disabled; OLED auto-hide, Slim-on-Maximize, and Game-only Stealth.
- **Expanded form**: Pure top-center Dynamic Island (`560 × 380` DIPs) + independent lightweight native Settings window (destroyed on close for zero idle RAM). No fullscreen window mode in V1.

## 5 Core Tabs
1. **Music**: SMTC playback control, seek bar, multi-player switcher, per-app volume/mute, LRCLIB synced lyrics, optional WASAPI rhythm
2. **AI**: Multi-model streaming chat (OpenAI-compatible / Anthropic / Gemini / Ollama), collapsible thinking, code-block copy, instant context attach (clipboard/screenshot/shelf/OCR), lightweight web search, plus **App Pilot**
3. **Memory**: Clipboard history + 7-day screenshot vault (SQLite + FTS5, pinning, password-manager exclusion, copy/OCR/Pin/Ask AI)
4. **Shelf**: File staging shelf (stores paths only; Copy/Move drag-out; send to AI/OCR)
5. **Controls**: Master & per-app volume, display brightness, Wi-Fi, Bluetooth, Night Light, Do Not Disturb, Keep Awake (+ quick appearance toggles from M1)

## 4 Desktop Capabilities (Outside the Island)
1. **System OSD Popups**: Volume, brightness, mic mute, Caps Lock, Bluetooth connect, and App Pilot watch alerts sliding from the top island
2. **Region Snip + Pin to Screen + Offline OCR**: Native overlay snip, Win32 Layered Window pin, `Windows.Media.Ocr`
3. **`Alt+Space` Quick Search**: Centered frosted bar searching apps, files, and 7-day memory (Enter to launch or ask AI)
4. **Explorer Spacebar QuickLook**: Images/text rendered natively; PDF/Office isolated via out-of-process `IPreviewHandler`

## App Pilot (Short Takeover + Silent Watch)
1. **Plan & 1-time confirmation**: e.g., open target app (such as Antigravity), start new chat, enter prompt, send, then monitor
2. **Short takeover (~2–5s) with E-stop**: UIA-first with vision-coordinate fallback + clipboard/`SendInput`; moving the mouse or pressing `Esc` immediately pauses/aborts; high-risk dialogs stop for user approval
3. **Silent background watch**: Captures target `HWND` via `Windows.Graphics.Capture` / `PrintWindow` without stealing focus/input; top island dot indicates watching and slides down an OSD alert when finished/blocked/awaiting input

## Explicit V1 Non-Goals & V2 Extensibility
- **Out of V1**: Voice chat, Windows Notification Center (avoids MSIX cert/admin prompt), Calendar/Todo/Notes, Wallpapers/Weather/Screen Time, heavy converters/Task Manager, MCP/Skills/built-in browser, Dock/Start/Alt+Tab replacement.
- **Extensibility**: All actions/updates flow through `AppCommand` / `AppEvent` (`src/events.rs`), keeping a clean seam to reconnect **BuddyMobile** in V2 and reuse the Composition layer for an optional Dock later.

## Build (Avoiding OneDrive Locks)
Because this workspace lives inside OneDrive, keep `CARGO_TARGET_DIR` outside OneDrive using the helper script:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/cargo.ps1 test
powershell -ExecutionPolicy Bypass -File scripts/cargo.ps1 build --release
```

## Milestones
- **M1 (Done)**: Pure Rust native foundation — Composition acrylic island, dual idle faces, 5-tab Direct2D UI shell, interactive Controls/Settings window, tray, config/backup, game/max/OLED presence, `AppCommand`/`AppEvent` bus, idle DXGI trim
- **M2 (Done)**: Music (SMTC + LRCLIB lyrics + WASAPI rhythm), Controls (system toggles/DDC/CI brightness/audio with drag coalescing), File Shelf (OLE drag-drop Copy/Move), OSD popups
- **M3 (Done)**: Memory (SQLite FTS5 + CJK fallback + clipboard/screenshot watchers + offline OCR), Region Snip + Pin, `Alt+Space` Quick Search, Explorer Spacebar QuickLook (`IPreviewHandler`)
- **M4 (Done)**: AI Assistant (OpenAI/Claude/Gemini/Ollama WinHTTP SSE streaming, thinking splitter, DuckDuckGo web search) + App Pilot (1-time approval, UIA/vision takeover with E-Stop, silent `PrintWindow` watch)
- **M5 (Done)**: Disney 12-Principles 60fps spring animation engine (`Bouncy` / `Smooth` / `Reduced`, 0% idle CPU), glass specular depth, Win10 fallback & i18n parity audits, live footprint benchmark, `README.md`, and portable packaging (`scripts/package.ps1`)
