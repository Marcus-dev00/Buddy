# Buddy v2

[![Official Website](https://img.shields.io/badge/Website-buddy--companion.workers.dev-38bdf8?style=flat-square)](https://buddy-companion.expense-app.workers.dev)
[![Release](https://img.shields.io/badge/Release-v2.0.3-ffffff?style=flat-square)](https://github.com/Marcus-dev00/Buddy/releases/latest)
[![Platform](https://img.shields.io/badge/Windows-11%20%26%2010-0078d4?style=flat-square)](#build--package)
[![Rust](https://img.shields.io/badge/100%25%20Pure%20Rust-Zero%20WebView2-dea584?style=flat-square)](#highlights)
[![License: MIT](https://img.shields.io/badge/License-MIT-green?style=flat-square)](LICENSE)

**English** | [简体中文](README.zh-CN.md) · [Official Website](https://buddy-companion.expense-app.workers.dev) · [Download v2.0.3](https://github.com/Marcus-dev00/Buddy/releases/latest) · [Changelog](CHANGELOG.md)

A lightweight, **100% pure-Rust native Dynamic Island for Windows 11 & 10** — built directly on `Direct2D`, `DirectWrite`, `Windows.UI.Composition`, and Win32/WinRT APIs (zero WebView2, zero Electron, zero Node/JS runtime).

> The previous Tauri + React v1 codebase is preserved intact on branch [`legacy/v1-tauri`](https://github.com/Marcus-dev00/Buddy/tree/legacy/v1-tauri).

## Highlights

- **Ultra-light native footprint**: single **~2.23 MB** executable (**~1.22 MB** portable ZIP), **~31.5 MB** idle private RAM, automatic DXGI trim when idle, and **~0% idle CPU** when animations settle.
- **Unified Frosted-Glass Concave-Ear Notch**: seamless concave-ear bezel curves with a top-dissolving vertical gradient glass border, unified translucency across `Collapsed`, `OSD`, `Timer Bar`, and `Expanded` modes, Windows 11 native Acrylic with graceful Windows 10 dark translucent fallback, and Direct2D alpha-gradient masks for clean marquee fades.
- **180 Hz GPU Motion Engine** (`src/anim.rs` + `src/render/island.rs`): second-order spring physics, variable-width GPU sliding pills, directional tab & filter transitions, smooth scroll interpolation, and 3 motion profiles (`Bouncy` / `Smooth` / `Reduced`).
- **Dual Idle Faces & Live Activities**:
  - **Tool Pill**: **4 clock fonts** (`Clean` / `Rounded` / `Mono` / `Serif`) and **5 micro-widgets** (`Weather`, `CPU/RAM`, `Battery`, `Date`, `Minimal`).
  - **Buddy Glowing Eyes**: cursor-tracking parallax eyes, organic spring blinks, idle nap `◡ ◡` + floating `zZ`, and natural WASAPI AGC rhythm nod with flanking 5-bar EQ & ambient album glow.
  - **Live Lyrics × Focus Timer Coexistence**: real-time LRCLIB synced lyrics + album art + 5-bar equalizer sitting side-by-side with a Focus Timer circular progress ring & tabular countdown (`Right-click notch` or tray `Focus Timer…`, presets `15m / 25m / 45m / 60m` + custom, finish chime & breathing alert).
- **Game-Only Stealth & OLED Care**: hides only in fullscreen games (ignores browsers/editors/Wallpaper Engine), Slim-on-Maximize top line, and optional OLED auto-hide.

## 5 Streamlined Core Tabs + Embedded Settings

1. **Home (`主页`)**: Compact SMTC Music Strip (album art, multi-player switcher, real-time seek bar, `AA` expandable 3-line lyrics stage, live equalizer) paired with low-latency Master Volume & DDC/CI Display Brightness capsule sliders, built-in **audio output/input device switcher**, and 6 quick tiles (`Wi-Fi`, `Bluetooth`, `Night Light`, `Do Not Disturb`, `Keep Awake`, `Region Snip`).
2. **Notifications (`通知`)**: Native Windows Notification Center watcher (`wpndatabase.db`) with grouped translucent frosted-glass cards, app icon extraction & monogram fallback, anchored stack expand/collapse, clear-all, reversible Focus Assist (`Alarms Only`) toast takeover with 2-line Dynamic Island banners, and whisper-soft chime.
3. **AI + App Pilot**: Multi-protocol SSE streaming (**OpenAI-compatible / Anthropic Claude / Google Gemini / Ollama**), **6 all-free one-click presets** (Zhipu `glm-4.7-flash`, SiliconFlow, ModelScope `Qwen/Qwen3.5-27B`, Gemini `gemini-3.8-flash`, OpenRouter `openrouter/free`, Local Ollama with auto-detect & 1-click connect) plus direct **Get Free Key ↗** links for 30-second setup, streaming-safe **Markdown rendering**, **hot-reloaded `.md` prompt system** (`SOUL.md`, `USER.md`, `AGENTS.md`, `MEMORY.md`, `skills/*.md`), floating **`/` Slash Skill Autocomplete**, local history persistence (`chat_history.json`), DuckDuckGo web search, one-click context attach, and **App Pilot** with instant `Esc`/mouse-move E-Stop.
4. **Memory (`记忆`)**: 7-day SQLite FTS5 clipboard & screenshot vault with animated `All / Text / Image / Starred` filters, CJK substring search fallback, offline `Windows.Media.Ocr`, Pin-to-Screen, password-manager exclusion, starring, and automatic 7-day cleanup.
5. **Shelf (`暂存`)**: Zero-copy path-only file staging shelf supporting OLE drag-and-drop in **Copy** or **Move** mode, Drag All, and Send-to-AI.
- **Embedded Settings & Self-Updater**: Inline `General` & `AI Model` tabs directly inside the island (no separate window, animated variable-width sliding pill), including **Island Size** (`Compact / Normal / Large`), notification takeover & chime toggles, and a **Version & Updates** card with current version badge, **Check Updates**, live download progress bar, and one-click install (portable builds open the Releases page).

## Seamless Upgrade from Buddy v0.x

Existing Tauri v0.x installations automatically detect **Buddy v2.x** via the signed `latest.json` manifest and upgrade cleanly using the per-user NSIS installer (`Buddy_2.0.3_x64-setup.exe`), preserving all local data in `%LOCALAPPDATA%\Buddy`. Portable ZIP builds (`Buddy-v2.0.3-win64-portable.zip`) remain available on every release.

## 4 Desktop Capabilities

- **System OSD Popups**: Volume, mute, brightness, mic mute, Caps Lock, Bluetooth connect/disconnect, and App Pilot/OCR toast capsules.
- **Region Snip (`Alt+Shift+S`) + Pin to Screen + Offline OCR**: Native multi-monitor freeze overlay with Copy / Pin / OCR / Save / Cancel toolbar and `WS_EX_LAYERED` zoomable/opacity-adjustable pin windows.
- **`Alt+Space` Quick Search**: Frosted Acrylic centered bar searching Start Menu apps, 7-day memory, shelf, local files, and direct Ask-Buddy-AI dispatch (`Ctrl+Enter`).
- **Explorer Spacebar QuickLook**: Lightweight `WH_KEYBOARD_LL` hook (only active on Explorer item views without a text caret); native Direct2D image preview, DirectWrite monospace code/text preview, and out-of-process `IPreviewHandler` for PDF/Office.

## Global Hotkeys & Triggers

| Shortcut / Trigger | Action |
| --- | --- |
| `Alt + Space` | Toggle Quick Search |
| `Alt + Shift + S` | Start Region Snip |
| `Ctrl + Alt + B` | Expand / Collapse Dynamic Island |
| `Right-click` collapsed notch | Open Focus Timer Bar (`15m / 25m / 45m / 60m` + custom) |
| `Space` (in File Explorer) | QuickLook Preview |
| `Esc` / Move Mouse (during App Pilot takeover) | Instant E-Stop |

## Measured Footprint (v2.0.3 Release)

Measured on Windows 11 Build 26300 (`x64` release build, `opt-level = "z"`, LTO, stripped):

| Metric | Measured Value |
| --- | --- |
| Executable (`buddy.exe`) | **~2.23 MB** |
| Portable archive (`.zip`) | **~1.22 MB** |
| Private Memory (idle) | **~31.5 MB** |
| Working Set (incl. D3D/D2D/WinRT DLLs) | **~54.7 MB** |
| Idle CPU | **~0%** (DXGI trim + zero busy loops) |

## Build & Package

Because this workspace lives inside OneDrive, build artifacts are redirected outside OneDrive (`%LOCALAPPDATA%\BuddyBuildTarget`):

```powershell
powershell -ExecutionPolicy Bypass -File scripts/cargo.ps1 test
powershell -ExecutionPolicy Bypass -File scripts/cargo.ps1 build --release
powershell -ExecutionPolicy Bypass -File scripts/package.ps1
```

To run in **portable mode** (stores `config.toml`, `buddy.db`, screenshots, prompts, and shelf data in `./data` beside `buddy.exe`), launch `START_PORTABLE.cmd` or pass `--portable`.

## Official Website

The official bilingual website lives under [`website/`](website/) and deploys to Cloudflare Workers at **https://buddy-companion.expense-app.workers.dev** (preserving the `/api/directory/*` KV endpoint for legacy BuddyMobile compatibility).

## License

MIT — see [LICENSE](LICENSE).
