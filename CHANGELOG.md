# Changelog

All notable changes to **Buddy** are documented in this file.

## [2.0.3] - 2026-12-31

### Added
- **Native Notification Center (`Notifications` / `通知` Tab) & Dynamic Island Banner Takeover**: Real-time SQLite watcher on Windows Action Center (`wpndatabase.db`) with grouped translucent frosted-glass cards, native app icon extraction + monochrome monogram fallback, anchored stack expand/collapse, clear-all, reversible Windows Focus Assist (`Alarms Only`) native toast suppression (`notif_takeover` toggle, unconditionally restored on disable, exit, shutdown, or panic), whisper-soft native chime (`notif_sound` toggle), and 2-line Dynamic Island notification banners (`OsdKind::Notification`) while keeping the collapsed notch pure with zero badge clutter.
- **Immersive Lyrics & Expandable 3-Line Lyrics Stage**: Upgraded the collapsed live-media pill with ambient album-color glow, larger cover art, 5-bar equalizer, smooth vertical line roll + edge-fade horizontal marquee, and rising next-line preview; added an expandable Apple Music-style 3-line lyrics stage inside **Home** (`AA` toggle) featuring drifting album-color backdrop glows, dim previous line, crisp bold current line, intro breathing dots, and soft next-line preview.
- **In-Island Audio Device Switcher**: Built-in Windows Core Audio output & input endpoint enumeration and one-click switching directly inside **Home**.
- **Dynamic Island Size Setting**: Added `Compact / Normal / Large` (`小 / 标准 / 大`) size selector in **Settings → General**.

### Improved & Fixed
- **Natural Buddy Eyes Music Rhythm**: Upgraded WASAPI loopback reactivity with AGC + beat onset emphasis, multi-format (`Float32` / `PCM 16/24/32` + `WAVEFORMATEXTENSIBLE`) capture, and automatic default playback device rebinding; added flanking 5-bar EQ & ambient album glow in Eyes mode with natural uniform breathing scale and upright vertical nod.
- **100% Free-Tier AI Presets**: Replaced paid DeepSeek preset with **ModelScope (魔搭, `Qwen/Qwen3.5-27B`)**, upgraded Zhipu to **`glm-4.7-flash`** and Gemini to **`gemini-3.8-flash`**, so all 6 built-in presets are free-tier or local Ollama.
- **Direct2D Crisp Region Snip & Unified Slim Scrollbars**: Upgraded `Alt+Shift+S` Region Snip overlay with crisp Direct2D/DirectWrite rendering, frosted hint pill, dimension badge, and refined toolbar; unified 3px slim scrollbars across Settings, Memory, AI, and Notifications.

## [2.0.2] - 2026-12-30

### Fixed & Improved (Disney 12-Principles Motion Overhaul)
- **Eliminated `Expanded → Slim` hard-cut**: Unified collapse routing via `collapse_to_idle()` (checking live `maximized_fg` state to morph straight into `Slim` with zero double-step jump), fixed Frame-0 GPU material animation cancellation (`SetOpacity`/`SetColor` before `StartAnimation` with explicit `0.0 → prev` keyframes across `backdrop`, `border_visual`, and `tint_brush`), tuned `Slim` ear radius (`2.0`) and critically-damped height spring with continuous squash-stretch taper, and added smooth `120ms` content fade-out into the slim bezel bar.
- **Smooth mid-flight interruptions & choreography**: Added live morph interpolation (`live_shape()`), Buddy Eyes centered scale+opacity enter/exit with eased hover scale, directional `Offset.X` slide transitions across tabs/Settings/micro-widget wheel cycling, fade-in reveal for `tab_pill_visual`/`sub_pill_visual`, `PopOverlay` drop-in follow-through on OSD/TimerBar, and a 180 Hz GPU entrance animation for `Alt+Space` Quick Search.

### Added (Zero-Friction AI Beginner Onboarding)
- **Versioned API endpoints**: Fixed OpenAI-compatible path normalization to recognize `/v1`, `/v3`, `/v4`, etc. (e.g., Zhipu `/api/paas/v4` no longer doubles `/v1`).
- **6 Curated Free/Popular Presets + Local Ollama Auto-Detect**: Added one-click presets for Zhipu GLM-4-Flash (free), SiliconFlow Qwen2.5 (free), Gemini 2.5 Flash (free), OpenRouter `openrouter/free`, DeepSeek, and Local Ollama (`127.0.0.1:11434/api/tags` background probe with 1-click connect).
- **30-Second Quick Setup UI**: Upgraded the unconfigured AI empty state into a 2×2 free provider grid + Ollama quick-connect bar, and added a 2×3 preset pill bar, 3-step setup guide banner, and direct **`Get Free Key ↗`** / **`Detect Local`** buttons inside **Settings → AI Model**.

## [2.0.1] - 2026-12-30

### Added
- **Seamless v0.x → v2 Auto-Update Bridge**: Added Unicode per-user NSIS installer (`Buddy_2.0.1_x64-setup.exe`) supporting silent/passive upgrades (`/P /R`, `/UPDATE`), migrating Registry autostart entries, cleaning legacy v1 Tauri binaries while preserving all `%LOCALAPPDATA%\Buddy` user data, and publishing minisign-signed `latest.json` manifests via GitHub Actions.
- **Built-in Version Badge & Updater in Settings**: Added a clean **Version & Updates** card at the bottom of **Settings → General** showing the current version badge (`v2.0.1`), `Pure Rust` label, mode (`Installed` / `Portable`), **Releases** shortcut, **Check Updates**, and one-click download/install with live progress bar (plus GitHub Releases API fallback and PE/URL validation).

## [2.0.0] - 2026-12-30

### Complete Pure-Rust Rewrite (Zero WebView2 / Zero Node.js)
Rebuilt **Buddy** from the ground up in **100% pure Rust** using `Direct2D`, `DirectWrite`, `Windows.UI.Composition`, and native Win32/WinRT APIs. The previous Tauri + React v1 codebase is preserved intact on branch `legacy/v1-tauri`.

- **Footprint (Windows 11 x64 Release, LTO, stripped)**: **~2.03 MB** single `buddy.exe` (**~1.11 MB** portable ZIP), **~31.5 MB** idle private RAM (**~54.7 MB** working set), **~0% idle CPU** with automatic DXGI trim, and **78/78 passing unit tests**.

### Added
- **Unified Frosted-Glass Concave-Ear Notch**: Smooth concave-ear bezel geometry morphed in 180 Hz lockstep with a dedicated top-dissolving 4-stop vertical gradient glass border; unified glass tint & Win11 native Acrylic blur across Collapsed, OSD, Timer Bar, and Expanded modes (with graceful Win10 dark translucent fallback).
- **180 Hz GPU Motion Engine**: Second-order spring physics with variable-width GPU sliding pills, directional tab & filter transitions, smooth scroll interpolation, animated control tiles, and 3 motion profiles (`Bouncy` / `Smooth` / `Reduced`).
- **Dual Idle Faces & Clock Widgets**: Choose between **Buddy Glowing Eyes** (cursor parallax, organic blinks, nap `◡ ◡` + `zZ`, WASAPI rhythm bounce) and **Tool Pill** with **4 clock fonts** (`Clean` / `Rounded` / `Mono` / `Serif`) and **5 micro-widgets** (Weather, CPU/RAM, Battery, Date, Minimal).
- **Live Lyrics × Focus Timer Coexistence**:
  - Real-time SMTC media controls + LRCLIB synced lyrics + album art + 5-bar equalizer + Direct2D alpha-mask smooth marquee fades.
  - Native **Focus Timer** (`Right-click` collapsed notch or system tray `专注倒计时…`) with `15m / 25m / 45m / 60m` + custom presets, circular progress ring, tabular countdown, finish chime, breathing glow alert, and side-by-side coexistence with live lyrics.
- **Streamlined 4-Tab Layout + Embedded Settings**:
  - **Home**: Compact Music Strip + low-latency Master Volume & DDC/CI Display Brightness capsule sliders + 6 quick tiles (Wi-Fi, Bluetooth, Night Light, Do Not Disturb, Keep Awake, Region Snip).
  - **AI + App Pilot**: Multi-protocol SSE streaming (OpenAI-compatible / Anthropic Claude / Google Gemini / Ollama), streaming-safe **Markdown rendering** (headings, bold/italic, inline code pills, dark monospace fenced code cards with per-block Copy button), **hot-reloaded `.md` prompt system** (`SOUL.md`, `USER.md`, `AGENTS.md`, `MEMORY.md`, `skills/*.md`), floating **`/` slash skill autocomplete**, single-session local history persistence (`chat_history.json`), DuckDuckGo search, one-click context attach, and App Pilot with instant `Esc`/mouse E-Stop.
  - **Memory**: 7-day SQLite FTS5 clipboard & screenshot vault with animated `All / Text / Image / Starred` filters, CJK fallback search, offline `Windows.Media.Ocr`, Pin-to-Screen, password-manager exclusion, and auto-pruning.
  - **Shelf**: Zero-copy path-only staging shelf with OLE Copy/Move drag-out, Drag All, and Send-to-AI.
  - **Embedded Settings**: Inline `General` & `AI Model` tabs directly inside the island (no standalone window).
- **4 Native Desktop Capabilities**: System OSD popups, `Alt+Shift+S` multi-monitor Region Snip + Pin + OCR, `Alt+Space` Quick Search, and Explorer Spacebar QuickLook.
- **Pure-Rust CI & Automated Release Workflows**: Replaced Node/Tauri GitHub Actions with pure-Rust `windows-latest` test/release pipelines producing `Buddy-v<ver>-win64-portable.zip`, standalone `buddy.exe`, and `SHA256SUMS.txt`.

## [0.3.2] - 2026-12-16

### Added
- **BuddyMobile Silk Transition Suite** (`versionCode` 4): bottom sliding capsule navigation, directional page transitions, springy popup entrances, and Buddy blink sync on the mobile companion.

## [0.3.1] - 2026-11-20

### Added
- **One-Time Post-Update "What's New" Card**: After upgrading Buddy to a newer version, Buddy stays quietly collapsed in the Dynamic Island on startup and shows a clean, one-time frosted dark **What's New** highlights card the first time you expand it (never interrupting brand-new installs). Supports both Compact Dynamic Island mode and Full Window / Fullscreen mode, plus `Esc` quick dismissal.
- **Anytime Release Notes Entry**: Added a **"What's New / 更新亮点"** button next to the version badge under **Settings → General → Updates** so you can revisit current release highlights anytime.

## [0.3.0] - 2026-11-20

### Added
- **BuddyMobile Companion (Android APK + Mobile Web PWA + Cloudflare Directory)**:
  - Built-in zero-dependency Desktop Mobile Bridge (`LAN` + `Tailscale` + one-click `cloudflared` HTTPS remote tunnel) with QR pairing, Bearer token auth, and SSE live event streaming.
  - Pure-black desktop-aligned **BuddyMobile** mobile interface (`对话` / `记忆` / `连接` 3-tab dock with sliding pill indicator, directional page transitions, frameless living blinking Buddy eyes, on-demand PC desktop screen peek, full-screen 7-day screenshot viewer, one-tap native Android clipboard copy, and built-in APK auto-update checker).
  - **Settings → Mobile** two-step QR guide (`① 下载手机端` / `② 扫码配对`) so first-time users can scan to download `BuddyMobile.apk` or launch the online mobile web app directly from the minimalist pure-black Buddy website.
- **Large Window & Fullscreen Mode (Replaces Pin Toggle)**:
  - Click the expand button on Buddy's expanded panel to enter a full desktop window (`1120×760` centered or maximized fullscreen) with smooth transition animations, Windows Taskbar / Alt+Tab visibility, and responsive desktop layouts across **Chat** (permanent history sidebar + centered `max-w-3xl` reading column), **7-Day Memory** (multi-column gallery + centered lightbox), **Plugins** (2-column `items-start` grid), and **Settings** (desktop left navigation rail).
  - Compact Dynamic Island mode stays always-on-top and auto-collapses smoothly on blur.
- **MCP Client (Stdio & HTTP) + Settings Integration**:
  - Full Model Context Protocol client (`stdio` & Streamable `HTTP`) with JSON import, per-server tool inspection, trust controls, and automatic reconnection, organized cleanly under **Settings → MCP**.
- **Persistent Scheduled Reminders**:
  - Natural relative/absolute reminders (`20m`, `18:30`, daily/weekdays/weekly repeats) synced across Desktop Dynamic Island capsules and BuddyMobile push notifications.
- **Cross-Device Conversation Sync & Source Badges**:
  - Real-time `buddy://conversations-changed` sync so mobile chats immediately appear on Desktop Buddy without restarting, tagged with `📱` (mobile) and `💻` (desktop) source icons and empty-draft filtering.
- **Chat Quality-of-Life Upgrades**:
  - Inline user message edit & resend, copy/retry actions, native multi-file attachment picker, full-content conversation search & rename, Markdown export, and automatic 7-day cleanup for temporary pasted images.

### Improved & Fixed
- **Streamlined Chat Workspace**: Moved the 3-tier Agent Permission Switcher (`Ask / Default / Auto`) directly into the Chat top bar, moved Thinking Effort controls into **Settings → General**, and removed the manual built-in browser launcher button (while preserving autonomous Agent browser capabilities).
- **Autonomous Long-Term Facts**: Kept Buddy's background `save_memory_fact` preference memory active while removing the manual Facts tab from both Desktop and Mobile Memory views for a cleaner 7-Day Memory & Reminders experience.
- **Modular Codebase Refactor**: Split `agent_tools`, `plugins`, `screen_share`, `win32_sensors`, `commands`, `browser`, `mcp`, and `mobile_bridge` into focused submodules with full Rust & UI unit test coverage.

## [0.2.4] - 2026-11-19

### Added
- **Three-Tier Agent Permission Slider (`Ask | Default | Auto`)**: Added a gliding matte-glass `PermissionSlider` above the chat input bar (Cyan for `Ask`, Blue for `Default`, Red for `Auto`, matching `ThinkingSlider`'s `200ms` transition) backed by persistent `agent_permission_mode` in `config.json`.
  - **Ask**: Confirms every mutating write, download, Skill install, deletion, and shell command individually (disables per-turn approve-all).
  - **Default**: Confirms reversible edits and safe shell commands once per turn with `Approve All`, while downloads, Skill installs, overwrites, deletions, and risky shell commands still ask individually.
  - **Auto**: Runs non-destructive writes, downloads, Skill installs, and safe inspection/build shell commands automatically, while `delete_path`, `write_file(overwrite=true)`, overwriting `copy_file`, and destructive/dangerous `run_shell` commands (`rm`/`del`/`Remove-Item`, `Stop-Process`/`taskkill`, `reg`, `git reset --hard`/`git push`/`git clean`, `-Force`, etc.) still require explicit approval.
- **Fresh Conversation on App Launch**: Added `ensure_fresh_startup_conversation` so rebooting or restarting Buddy opens a clean new conversation while keeping all prior non-empty conversations accessible in the top-left History drawer (reusing unused 0-message drafts and hiding empty drafts from History).

### Improved & Fixed
- **Stronger Native Thinking Language Localization**: Localized `build_thinking_appendix_for_lang` into natural Simplified Chinese (`LOW` / `MEDIUM` / `HIGH` / `MAX`), sandwiched English system instructions with a top-of-prompt and per-turn Chinese reasoning anchor (without polluting saved chat history), and fixed `"Analyze attached item"` / bare-URL / bare-path fallbacks so native reasoning models (`mimo-v2.6-flash`, DeepSeek, Gemini, Claude) reliably think in the user's language.
- **Wallpaper Engine UI Exclusion**: Excluded `wallpaperui.exe`, `ui32.exe`, and `webwallpaper32.exe` in `is_non_game_exe` so Wallpaper Engine windows do not trigger stealth auto-hide.

## [0.2.3] - 2026-11-18

### Added
- **Pinned Expanded Panel by Default (`Pin` / `PinOff` Toggle)**: Expanded Buddy now stays open across focus switches until explicitly closed via the `X` button, `Esc`, or `Ctrl + Alt + B`—making it effortless to copy API keys, base URLs, and text from other windows without losing your place. Click the new Pin toggle next to `X` anytime to switch back to auto-collapse on blur (preserving unsaved Settings drafts).

### Fixed
- **Prevented False Auto-Hide on Non-Game Fullscreen Apps**: Removed the overly broad `covers_screen && !has_caption` catch-all in game detection, added window-class guards (`is_non_game_window_class` for Chromium/Electron/Mozilla/UWP/Terminal/Explorer/Qt/WPF) and expanded non-game app & game-launcher exclusions so F11/fullscreen browsers, video players, UWP apps, and elevated tools no longer trigger stealth hide even when Auto-Hide During Games is enabled; added exact detection metadata to `buddy.log`.

## [0.2.2] - 2026-11-18

### Added
- **5-Second Collapsed Reply Bubble Notifications**: When you send a message and collapse Buddy back to your desktop, a compact translucent floating bubble now notifies you for 5 seconds when Buddy finishes replying, hits an error, or waits for Agent tool approval—click **View** (or the bubble) to jump right back into the chat.
- **Thinking Process Language Mirroring & Natural Companion Tone**: Updated `rules.md`, `personality.md`, and thinking prompts so Buddy thinks (`<buddy_thought>` and native reasoning blocks) in your own language with grounded, natural everyday phrasing and apt idioms while preserving unmodified vs. user-edited `.md` prompts cleanly.

### Fixed
- **Goal-Anchored Screen Share Co-Working**: Fixed Screen Watch ignoring the user's active goal and merely describing what is on screen—now binds `USER'S ACTIVE GOAL` directly into both system and user vision prompts, forbids passive screen narration, replies in the goal's language, and syncs live goal edits immediately on `Enter` or debounce.
- **Floating Bubble Polish & Off-Screen Scroll Fix**: Removed status dots, added directional fade/slide enter-exit transitions (`200ms`) and semi-transparent frosted dark glass (`backdrop-blur-md`) for both reply bubbles and screen-share whispers, and replaced `scrollIntoView()` in Chat with container-scoped `scrollTo()` + `overflow-hidden` so background replies never push Buddy's collapsed capsule off-screen.

## [0.2.1] - 2026-11-18

### Added
- **Dynamic Per-LLM Thinking Adaptation**: Automatically adapts available thinking tiers and UI controls to the active model (`Gemini 3 / 3.5` `thinkingLevel`, `Gemini 2.5` `thinkingBudget`, `Claude 3.7–4.6` `budget_tokens`, `Claude 4.7+ / 5.x` `adaptive` + `effort`, `OpenAI` `o1/o3/o4-mini/GPT-5` `reasoning_effort`, `DeepSeek` & `Xiaomi MiMo` toggles, plus `Prompt` mode for non-reasoning/custom models), clamping saved preferences safely when switching models.
- **Manual Thinking Mode Override & Gemini 3.5 Presets**: Added per-profile **Thinking Mode** override (`Auto Detect` / `Force Native` / `Prompt Only`) in Settings alongside `Gemini 3.5 Flash Lite` and `Gemini 3.5 Flash` presets.
- **Multi-Turn Tool Thinking Continuity**: Preserved Anthropic `thinking` / `signature` / `redacted_thinking` blocks and DeepSeek/MiMo `reasoning_content` across multi-step Agent tool loops.

### Improved
- **Transient Error Resilience & Safe Downgrade**: Added exponential backoff auto-retry (`429 / 500 / 502 / 503 / 504`, timeout/connect spikes, respecting `Retry-After` and user cancellation) across streaming chat and background watch/compaction requests, plus automatic one-shot stripping/downgrade if a proxy rejects native thinking parameters (`400/422`).
- **Frontend Tab Code Splitting & Release Workflow**: Lazy-loaded `MemoryTab`, `PluginsTab`, and `SettingsTab` to bring the initial JS bundle under 500 kB, updated bilingual READMEs, upgraded GitHub Actions checkout/setup-node to Node 24 runtimes, and automated `CHANGELOG.md` extraction for GitHub Release notes.

## [0.2.0] - 2026-11-17

### Added
- **Live Screen Share Co-Working (`Alt + Shift + P` / Window & Monitor Sync)**: Added live window/monitor sharing with low-noise luma diff cadence (`Quiet`, `Balanced`, `Active`), a hollow feathered perimeter border overlay synced at 144Hz adaptive rate, quiet whisper bubbles, and automatic multimodal context when chatting (plus vision-to-text summary fallback for text-only chat models).
- **Four-Edge Magnetic Window Docking & Dedicated Role Models**: Drag Buddy onto any desktop screen edge or target window edge with automatic head orientation, plus independent Chat Model vs. Screen Watch Model selection and `model_profiles` migration.
- **Media Downloader Plugin (yt-dlp + FFmpeg)**: Added optional on-demand downloader supporting `audio_best` / `audio_flac` / `mp4_lossless` (stream copy without secondary lossy compression) and `audio_mp3` (`320kbps`), plus chat link detection and `download_media` agent tool.
- **Global Quick Toggle (`Ctrl + Alt + B`)**: Show/expand or collapse Buddy from anywhere via Win32 `RegisterHotKey` (automatically skipped while an active game triggers stealth), waking sleep mode and focusing the chat input box.
- **Native Windows File & Folder Pickers**: Added COM `IFileOpenDialog` pickers across **Settings** (Agent workspace folder) and **Plugins** (Offline OCR, Pin to Screen, Image Optimizer, PDF Suite, Media GIF, Media Downloader output folder) while preventing focus-loss auto-collapse during modal selection.
- **Rolling Diagnostic Logger**: Added sanitized operational logging (`%LOCALAPPDATA%\Buddy\logs\buddy.log`, rotating at 2 MB to `buddy.prev.log`) that automatically redacts API keys and `Bearer` tokens, plus an **Open Logs** button in Settings.
- **Durable User Memory Facts (`Fact`)**: Added permanent starred `fact` memories (exempt from 7-day automatic cleanup) with FTS5 full-text search, automatic injection of recent facts into chat context, `Fact` display/management in the Memory tab, and `save_memory_fact` / `search_memories` agent tools.
- **Rolling Conversation Summary Compaction**: Added `conversations.summary_text` and `summarized_up_to_id` schema migration plus background summarization when uncompacted turns grow long, pairing `[Earlier Conversation Summary]` with recent verbatim turns.
- **Built-in Read-Only Web Tools**: Added `web_search` and `fetch_web_page` agent tools with SSRF protection (blocking `localhost`, private/loopback/link-local IPs, metadata endpoints, internal hostnames, non-HTTP schemes, and unsafe redirects).
- **UI Polish**: Added a language header and one-click Copy button to Markdown fenced code blocks in Chat, and clarified built-in conversion vs. optional QPDF engine capabilities on the Document & PDF Suite plugin card.

### Improved
- **Strict Capsule Hitbox & Click-Through**: Fixed `WS_EX_TRANSPARENT | WS_EX_LAYERED` click-through switching without triggering `tao` frame redraw flashes, and scoped collapsed pointer handlers to `clipBoxRef` + `pillRectRef` capsule bounds so clicking transparent dialog space below the capsule passes cleanly to underlying windows instead of expanding Buddy.
- **Game-Only Stealth & Always-On-Top Elsewhere**: Removed non-game meeting/mic auto-hide triggers, excluded launchers and overlays (Steam, Wallpaper Engine, Epic Games Launcher, Riot Client, OBS, Discord, etc.) from game detection, and actively maintained `HWND_TOPMOST` in all non-game situations.
- **High-DPI Vision Clarity**: Upgraded image scaling to `FilterType::CatmullRom`, increased capture/upload quality (`2048px / q86` for captures/watch frames and `2304px / q88` for live chat frames), enabled OpenAI `"detail": "high"` image requests, and tightened screen-watch prompts to reference concrete on-screen elements.

### Known Limits & Technical Notes
- **Long-Term Memory & Conversation Compaction ("长聊天不失忆")**:
  - **Lossy Rolling Summary**: Each turn injects the rolling summary plus up to **20** recent uncompacted messages. Once uncompacted turns exceed **22**, older turns are summarized asynchronously (approx. 220-word target) while keeping the newest **12** messages verbatim. Summarization preserves key goals, paths, and decisions, rather than keeping every earlier word verbatim in LLM context (full raw messages remain viewable in the UI/SQLite DB).
  - **Model & Online Dependency**: Background compaction calls your configured Chat model after a completed turn; if the endpoint is offline, misconfigured, or returns an error, compaction is skipped safely until a later turn succeeds.
  - **Fact Injection Cap & Scope**: System prompts automatically inject the **8** most recently updated permanent `fact` entries; older facts can still be retrieved on demand via `search_memories` when **Desktop Agent Mode** is enabled. `search_memories` queries the `memories` store (Facts, Clipboard items, Screenshots), not full cross-conversation `chat_messages` transcripts.
- **Built-in Web Search & Page Fetch ("内置上网查资料")**:
  - **Agent Mode & Search Provider**: `web_search` and `fetch_web_page` require **Desktop Agent Mode** to be enabled and rely on model tool calling. `web_search` currently queries the public DuckDuckGo HTML endpoint (returning up to 5–8 results), which depends on direct network reachability to DuckDuckGo.
  - **No JavaScript Rendering or Login State**: `fetch_web_page` uses lightweight HTTP requests + HTML text extraction without a headless browser, so client-side JS/SPA pages, anti-bot gates, login-walled pages, or binary documents (e.g., direct PDF URLs) cannot be rendered or read.
  - **Size Caps & SSRF Restrictions**: Page downloads cap at **1.5 MB** raw bytes and return up to **8,000** characters by default (**16,000** max) after HTML stripping. For security, only public `http://` / `https://` targets are allowed (following at most **3** validated redirects); `localhost`, `.local`/`.internal`/`.lan`, single-label hosts, and private/loopback/link-local IPv4/IPv6 addresses are blocked.
