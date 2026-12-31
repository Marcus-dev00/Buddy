# Buddy v2

[![官网](https://img.shields.io/badge/官网-buddy--companion.workers.dev-38bdf8?style=flat-square)](https://buddy-companion.expense-app.workers.dev)
[![Release](https://img.shields.io/badge/Release-v2.0.3-ffffff?style=flat-square)](https://github.com/Marcus-dev00/Buddy/releases/latest)
[![平台](https://img.shields.io/badge/Windows-11%20%26%2010-0078d4?style=flat-square)](#编译与打包)
[![Rust](https://img.shields.io/badge/100%25%20纯%20Rust-零%20WebView2-dea584?style=flat-square)](#核心亮点)
[![License: MIT](https://img.shields.io/badge/License-MIT-green?style=flat-square)](LICENSE)

[English](README.md) | **简体中文** · [官方网站](https://buddy-companion.expense-app.workers.dev) · [下载 v2.0.3](https://github.com/Marcus-dev00/Buddy/releases/latest) · [更新日志](CHANGELOG.md)

轻量级 **100% 纯 Rust 原生 Windows 顶吸毛玻璃灵动岛**（支持 Windows 11 & 10）—— 基于 `Direct2D`、`DirectWrite`、`Windows.UI.Composition` 与 Win32/WinRT 原生 API 构建，**零 WebView2、零 Electron、零 Node/JS 运行时**。

> 此前的 Tauri + React v1 代码已完整归档在 [`legacy/v1-tauri`](https://github.com/Marcus-dev00/Buddy/tree/legacy/v1-tauri) 分支。

## 核心亮点

- **极致轻量的原生体量**：单文件可执行程序 **~2.23 MB**（便携包 `.zip` **~1.22 MB**），空闲私有内存 **~31.5 MB**，空闲自动触发 DXGI 显存回收，静止时 CPU 占用接近 **0%**。
- **统一毛玻璃凹耳顶吸刘海**：自然平滑的凹耳过渡曲线与顶部渐变消隐边框；收起态、OSD、专注计时条与展开面板共享统一的毛玻璃透明度；Windows 11 原生 Acrylic 模糊，Windows 10 自动降级为深色半透明磨砂；字幕/歌词边缘使用 Direct2D Alpha 渐变遮罩，绝不透底或出现白点。
- **180 Hz GPU 动效引擎**（`src/anim.rs` + `src/render/island.rs`）：二阶弹簧物理、可变宽 GPU 滑动胶囊、方向性 Tab/筛选切换、平滑滚轮插值，内置 3 档动效风格（`Q弹` / `顺滑` / `精简`）。
- **双待机外观与双 Live Activities 共存**：
  - **工具胶囊**：支持 **4 套时钟字体**（`清晰` / `圆润` / `等宽` / `衬线`）与 **5 种微组件**（天气、CPU/内存、电量、日期、极简）。
  - **Buddy 发光眼睛**：跟随鼠标视差凝视、自然眨眼、挂机打盹 `◡ ◡` + 飘浮 `zZ`，以及 WASAPI AGC 自然节奏律动、专辑氛围微光与两侧 5 柱频谱。
  - **实时歌词 × 专注倒计时共存**：LRCLIB 实时同步歌词 + 专辑封面 + 5 柱频谱动画，可与专注倒计时圆环进度条及等宽数字并排常驻（右键收起态刘海或托盘 `专注倒计时…` 打开，预设 `15m / 25m / 45m / 60m` 与自定义时长，结束播放提示音并呼吸提醒）。
- **仅游戏隐身与 OLED 护屏**：仅在全屏游戏中自动隐藏（忽略浏览器、编辑器与 Wallpaper Engine），窗口最大化自动收束为顶部细线，支持可选 OLED 自动隐身。

## 5 大精简核心页 + 内嵌设置

1. **主页（Home）**：紧凑 SMTC 音乐条（专辑封面、多播放器切换、实时进度拖拽、`AA` 可展开 3 行沉浸歌词舞台、动态频谱）+ 低延迟主音量 / DDC/CI 屏幕亮度胶囊滑块、内置**音频输出/输入设备切换**与 6 个快捷磁贴（Wi-Fi、蓝牙、夜间模式、勿扰模式、防休眠、区域截图）。
2. **通知（Notifications）**：原生监听 Windows 通知中心（`wpndatabase.db`），分组半透明毛玻璃卡片、原生应用图标提取与单色首字母兜底、锚定展开/收起、一键清空、可逆专注模式（仅闹钟）系统弹窗接管与 2 行灵动岛横幅，搭配轻柔原生提示音。
3. **AI + App Pilot**：多协议 SSE 流式对话（**OpenAI 兼容 / Anthropic Claude / Google Gemini / Ollama**），内置 **6 个全免费一键预设**（智谱 `glm-4.7-flash`、硅基流动、魔搭 `Qwen/Qwen3.5-27B`、Gemini `gemini-3.8-flash`、OpenRouter `openrouter/free`、本地 Ollama 自动探测与一键连接）及 **`获取免费 Key ↗`** 直达引导，新手 30 秒即可上手；流式安全 **Markdown 渲染**、**热重载 `.md` 提示词体系**（`SOUL.md`、`USER.md`、`AGENTS.md`、`MEMORY.md`、`skills/*.md`）、输入框 **`/` 斜杠技能自动补全**、本地会话持久化（`chat_history.json`）、DuckDuckGo 轻量联网检索、一键引用剪贴板/截图/暂存文件，以及 **App Pilot**（`Esc`/移动鼠标秒级急停）。
4. **记忆（Memory）**：7 天 SQLite FTS5 剪贴板与截图仓库，带 GPU 滑动胶囊动画的 `全部 / 文本 / 图片 / 收藏` 筛选、中文子串搜索兜底、离线 `Windows.Media.Ocr`、贴图置顶、密码管理器自动过滤与过期自动清理。
5. **暂存（Shelf）**：零拷贝纯路径文件暂存架，支持 OLE 拖拽的**复制拖出 / 移动拖出**、全部拖出与一键发送到 AI。
- **内嵌设置与自动更新**：`常规` 与 `AI 模型` 设置直接内嵌在灵动岛面板中（不再弹出独立设置窗口），带平滑自适应宽度胶囊切换动效，内置**灵动岛大小**（`小 / 标准 / 大`）、通知接管与提示音开关；底部内置 **版本与更新** 卡片，显示当前版本号、`Check Updates` 检查更新、下载进度条与一键安装（便携版自动打开发行页）。

## 从旧版 Buddy v0.x 无缝升级

正在使用旧版 Tauri v0.x 的用户会通过已签名的 `latest.json` 清单自动收到 **Buddy v2.x** 更新提示，点击更新即可通过 NSIS 安装包（`Buddy_2.0.3_x64-setup.exe`）无感覆盖并迁移开机自启，完整保留 `%LOCALAPPDATA%\Buddy` 中的所有本地数据。每个版本同时继续提供免安装便携包（`Buddy-v2.0.3-win64-portable.zip`）。

## 4 项桌面级效率工具

- **系统 OSD 胶囊提示**：音量、静音、亮度、麦克风静音、大写锁定、蓝牙连接/断开及 App Pilot/OCR 通知。
- **区域截图（`Alt+Shift+S`）+ 贴图置顶 + 离线 OCR**：原生多屏冻结截图遮罩，支持复制 / 贴图 / OCR / 保存 / 取消，以及支持缩放与透明度调节的置顶贴图窗口。
- **`Alt+Space` 全局快搜**：毛玻璃居中搜索条，检索开始菜单应用、7 天记忆、暂存架与本地文件，按 `Ctrl+Enter` 直接交由 Buddy AI 处理。
- **资源管理器空格 QuickLook**：轻量级 `WH_KEYBOARD_LL` 钩子（仅在资源管理器列表视图且非编辑状态生效）；支持原生 Direct2D 图片预览、DirectWrite 等宽文本/代码预览及 PDF/Office 进程外 `IPreviewHandler`。

## 全局快捷键与触发方式

| 快捷键 / 操作 | 功能 |
| --- | --- |
| `Alt + Space` | 打开 / 关闭全局快搜 |
| `Alt + Shift + S` | 启动区域截图 |
| `Ctrl + Alt + B` | 展开 / 收起灵动岛 |
| `右键` 点击收起态刘海 | 打开专注倒计时栏（`15m / 25m / 45m / 60m` 与自定义） |
| `Space`（资源管理器内） | QuickLook 文件快速预览 |
| `Esc` / 移动鼠标（App Pilot 接管中） | 立即急停 |

## 实测体量（v2.0.3 Release）

Windows 11 Build 26300（`x64` Release，`opt-level = "z"`，LTO，已剥离符号）：

| 指标 | 实测值 |
| --- | --- |
| 主程序 (`buddy.exe`) | **~2.23 MB** |
| 便携压缩包 (`.zip`) | **~1.22 MB** |
| 空闲私有内存 | **~31.5 MB** |
| 工作集（含 D3D/D2D/WinRT DLL） | **~54.7 MB** |
| 空闲 CPU | **~0%**（DXGI Trim + 零忙等） |

## 编译与打包

由于当前仓库位于 OneDrive 内，构建产物自动重定向至 OneDrive 外部（`%LOCALAPPDATA%\BuddyBuildTarget`）：

```powershell
powershell -ExecutionPolicy Bypass -File scripts/cargo.ps1 test
powershell -ExecutionPolicy Bypass -File scripts/cargo.ps1 build --release
powershell -ExecutionPolicy Bypass -File scripts/package.ps1
```

如需**便携模式**（将 `config.toml`、`buddy.db`、截图、提示词与暂存数据保存在 `buddy.exe` 同级 `./data` 目录），运行 `START_PORTABLE.cmd` 或添加 `--portable` 参数启动。

## 官方网站

中英双语官网位于 [`website/`](website/)，部署于 Cloudflare Workers：**https://buddy-companion.expense-app.workers.dev**（保留 `/api/directory/*` KV 接口以兼容旧版 BuddyMobile）。

## 开源协议

MIT — 详见 [LICENSE](LICENSE)。
