# Buddy v2

A lightweight, **100% pure-Rust native Dynamic Island for Windows 11 & 10** — built directly on `Direct2D`, `DirectWrite`, `Windows.UI.Composition`, and Win32/WinRT APIs (zero WebView2, zero Electron, zero Node/JS runtime).

> The previous Tauri + React implementation is preserved intact on branch `legacy/v1-tauri`.

## Highlights

- **Ultra-light native footprint**: single ~2 MB executable, zero bundled browser runtime, automatic DXGI trim when idle, and **0.0% idle CPU** when animations settle.
- **Disney 12-Principles Motion Engine** (`src/anim.rs`):
  - Real-time 60 Hz second-order spring physics with **Squash & Stretch**, **Anticipation** (expand crouch / collapse gather / pre-blink widen), **Staging** & **Follow Through** (trailing content fade & parallax eye aura), **Liquid velocity-stretched Tab Pill**, **Curved Orbital Arcs** (eye tracking & sleeping `zZ`), **Secondary Action** (equalizer bars & pulsing App Pilot watch halo), **Exaggeration** (drag-hover excitement & Mute/Error micro-shake), **Solid Drawing** (glass specular rim & inner depth), and **3 Motion Profiles** (`Bouncy` / `Smooth` / `Reduced`).
- **Dual Idle Faces**: switch seamlessly between **Tool Pill** (clock/date, live song/lyrics, animated equalizer, App Pilot emerald watch dot) and **Buddy Glowing Eyes** (cursor-tracking parallax eyes, organic spring blinks, idle nap `◡ ◡` + floating `zZ`, WASAPI rhythm jelly bounce).
- **Windows 11 Native Acrylic + Graceful Win10 Fallback**: `CreateHostBackdropBrush` blur with Cyan / Wallpaper / Windows Accent themes; clean dark translucent fallback when transparency effects are off or on Windows 10.
- **Game-Only Stealth & OLED Care**: hides only in fullscreen games (ignores browsers/editors/Wallpaper Engine), Slim-on-Maximize line, and optional OLED auto-hide.

## 5 Core Tabs

1. **Music**: SMTC multi-player switcher, album art, seek bar, LRCLIB synced lyrics, live equalizer bars, and optional WASAPI rhythm bounce.
2. **AI + App Pilot**: Multi-protocol SSE streaming (**OpenAI-compatible / Anthropic Claude / Google Gemini / Ollama**), collapsible `<think>`/`<buddy_thought>` reasoning, DuckDuckGo lightweight web search, one-click context attach (Clipboard / Latest Screenshot / Shelf file), copy & copy-code buttons, and **App Pilot** (1-time approved short UIA/vision takeover with `Esc`/mouse-move E-Stop + silent background `PrintWindow` watching).
3. **Memory**: 7-day SQLite FTS5 clipboard & screenshot vault with CJK substring search fallback, offline `Windows.Media.Ocr`, Pin-to-Screen, password-manager exclusion, starring, and automatic 7-day file + row cleanup.
4. **Shelf**: Zero-copy path-only file staging shelf supporting OLE drag-and-drop in **Copy** or **Move** mode, Drag All, and Send-to-AI.
5. **Controls**: Low-latency master & per-app audio mixer, DDC/CI display brightness (with MStar/I2C settle protection & VCP `0x10` fallback), Wi-Fi, Bluetooth, Night Light, Do Not Disturb, and Keep Awake.

## 4 Desktop Capabilities

- **System OSD Popups**: Volume, mute, brightness, mic mute, Caps Lock, Bluetooth connect/disconnect, and App Pilot/OCR toast capsules.
- **Region Snip (`Alt+Shift+S`) + Pin to Screen + Offline OCR**: Native multi-monitor freeze overlay with Copy / Pin / OCR / Save / Cancel toolbar and `WS_EX_LAYERED` zoomable/opacity-adjustable pin windows.
- **`Alt+Space` Quick Search**: Frosted Acrylic centered bar searching Start Menu apps, 7-day memory, shelf, local files, and direct Ask-Buddy-AI dispatch (`Ctrl+Enter`).
- **Explorer Spacebar QuickLook**: Lightweight `WH_KEYBOARD_LL` hook (only active on Explorer item views without a text caret); native Direct2D image preview, DirectWrite monospace code/text preview, and out-of-process `IPreviewHandler` for PDF/Office.

## Global Hotkeys

| Shortcut | Action |
| --- | --- |
| `Alt + Space` | Toggle Quick Search |
| `Alt + Shift + S` | Start Region Snip |
| `Ctrl + Alt + B` | Expand / Collapse Dynamic Island |
| `Space` (in File Explorer) | QuickLook Preview |
| `Esc` / Move Mouse (during App Pilot takeover) | Instant E-Stop |

## Measured Footprint (M5 Live Benchmark)

Measured on Windows 11 Build 26300 (`x64` release build, LTO, stripped):

| Metric | Measured Value | Target |
| --- | --- | --- |
| Executable (`buddy.exe`) | **1.87 MB** (1,964,544 bytes) | ~4–6 MB |
| Portable archive (`.zip`) | **1.04 MB** (1,089,061 bytes) | — |
| Private Memory (idle) | **31.0 MB** | ~25–45 MB |
| Working Set (incl. D3D/D2D/WinRT DLLs) | **53.35 MB** | — |
| Idle CPU (4s window) | **0.0156 s** (~0.39% of 1 core) | ~0% |

## Build & Package

Because this workspace lives inside OneDrive, build artifacts are redirected outside OneDrive (`%LOCALAPPDATA%\BuddyBuildTarget`):

```powershell
powershell -ExecutionPolicy Bypass -File scripts/cargo.ps1 test
powershell -ExecutionPolicy Bypass -File scripts/cargo.ps1 build --release
powershell -ExecutionPolicy Bypass -File scripts/package.ps1
```

To run in **portable mode** (stores `config.toml`, `buddy.db`, screenshots, and shelf data in `./data` beside `buddy.exe`), launch `START_PORTABLE.cmd` or pass `--portable`.

## License

MIT — see [LICENSE](LICENSE).
