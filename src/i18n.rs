//! Bilingual UI string table (`zh` / `en`), structured for easy future locales.

use crate::config::Lang;

#[derive(Clone, Copy, Debug)]
pub struct Strings {
    // Tabs
    pub tab_music: &'static str,
    pub tab_ai: &'static str,
    pub tab_memory: &'static str,
    pub tab_shelf: &'static str,
    pub tab_controls: &'static str,

    // Common / header
    pub switch_face_tool: &'static str,
    pub switch_face_eyes: &'static str,
    pub settings: &'static str,
    #[allow(dead_code)]
    pub collapse: &'static str,

    // M1 panel copy
    pub music_title: &'static str,
    pub music_subtitle: &'static str,
    pub music_empty_hint: &'static str,
    pub music_milestone: &'static str,

    pub ai_title: &'static str,
    pub ai_subtitle: &'static str,
    pub ai_input_placeholder: &'static str,
    pub ai_pilot_title: &'static str,
    pub ai_pilot_desc: &'static str,
    pub ai_milestone: &'static str,

    pub memory_title: &'static str,
    pub memory_subtitle: &'static str,
    pub memory_empty_hint: &'static str,
    pub memory_milestone: &'static str,

    pub shelf_title: &'static str,
    pub shelf_subtitle: &'static str,
    pub shelf_drop_hint: &'static str,
    pub shelf_milestone: &'static str,

    pub controls_title: &'static str,
    pub controls_appearance: &'static str,
    pub controls_system_hint: &'static str,

    // Tray
    pub tray_open: &'static str,
    pub tray_close: &'static str,
    pub tray_face_toggle: &'static str,
    pub tray_settings: &'static str,
    pub tray_data_dir: &'static str,
    pub tray_quit: &'static str,

    // Settings window
    pub settings_title: &'static str,
    pub settings_lang: &'static str,
    pub settings_idle_face: &'static str,
    pub face_tool: &'static str,
    pub face_eyes: &'static str,
    pub settings_backdrop: &'static str,
    pub backdrop_glass: &'static str,
    pub backdrop_solid: &'static str,
    pub settings_accent: &'static str,
    pub accent_cyan: &'static str,
    pub accent_wallpaper: &'static str,
    pub accent_windows: &'static str,
    pub settings_opacity: &'static str,
    pub settings_trigger: &'static str,
    pub trigger_hover: &'static str,
    pub trigger_click: &'static str,
    pub settings_show_date: &'static str,
    pub settings_oled_hide: &'static str,
    pub settings_slim_max: &'static str,
    pub settings_hide_games: &'static str,
    pub settings_autostart: &'static str,
    #[allow(dead_code)]
    pub settings_data_section: &'static str,
    pub settings_export: &'static str,
    pub settings_open_folder: &'static str,
    pub settings_backup_ok: &'static str,
    pub on: &'static str,
    pub off: &'static str,
}

const ZH: Strings = Strings {
    tab_music: "音乐",
    tab_ai: "AI",
    tab_memory: "记忆",
    tab_shelf: "暂存",
    tab_controls: "快捷",

    switch_face_tool: "工具胶囊",
    switch_face_eyes: "发光眼睛",
    settings: "设置",
    collapse: "收起",

    music_title: "音乐控台",
    music_subtitle: "SMTC 多播放器 · 同步歌词 · 可选律动",
    music_empty_hint: "当前未检测到播放中的媒体",
    music_milestone: "M2 阶段接入控制与歌词",

    ai_title: "AI 助手",
    ai_subtitle: "流式问答 · 上下文引用 · App Pilot",
    ai_input_placeholder: "输入问题，或交代 Buddy 帮你操作软件…",
    ai_pilot_title: "App Pilot 托管盯梢",
    ai_pilot_desc: "短暂接管操作目标软件（如 Antigravity）→ 后台静默盯梢进度 · Esc/动鼠标随时急停",
    ai_milestone: "M4 阶段接入多模型与 UIA/视觉盯梢",

    memory_title: "7 天记忆库",
    memory_subtitle: "剪贴板历史 · 截图库 · 离线 OCR · 贴图",
    memory_empty_hint: "剪贴板与截图记录将在 M3 阶段自动收录（SQLite FTS5）",
    memory_milestone: "M3 阶段迁移剪贴板监听与 OCR",

    shelf_title: "文件暂存架",
    shelf_subtitle: "仅记录文件路径 · 拖出支持复制 / 移动",
    shelf_drop_hint: "M2 阶段支持直接将文件拖入灵动岛暂存，并一键交给 AI",
    shelf_milestone: "M2 阶段接入 OLE 拖入与拖出",

    controls_title: "快捷控制",
    controls_appearance: "实时外观开关（M1 已可用）",
    controls_system_hint: "音量 / 分应用静音 / 亮度 / Wi-Fi / 蓝牙 / 夜间模式 / 勿扰将在 M2 阶段接入",

    tray_open: "展开灵动岛",
    tray_close: "收起灵动岛",
    tray_face_toggle: "切换收起形态（工具 / 眼睛）",
    tray_settings: "设置…",
    tray_data_dir: "打开数据目录",
    tray_quit: "退出 Buddy",

    settings_title: "Buddy 设置",
    settings_lang: "界面语言",
    settings_idle_face: "收起形态",
    face_tool: "工具胶囊",
    face_eyes: "发光眼睛",
    settings_backdrop: "玻璃材质",
    backdrop_glass: "毛玻璃",
    backdrop_solid: "纯黑",
    settings_accent: "强调色",
    accent_cyan: "青光",
    accent_wallpaper: "壁纸取色",
    accent_windows: "系统强调",
    settings_opacity: "透明度",
    settings_trigger: "展开方式",
    trigger_hover: "悬停展开",
    trigger_click: "点击展开",
    settings_show_date: "时钟显示日期",
    settings_oled_hide: "OLED 自动隐身（贴顶边唤醒）",
    settings_slim_max: "最大化窗口缩成细线",
    settings_hide_games: "全屏游戏自动隐藏",
    settings_autostart: "开机自动启动",
    settings_data_section: "数据与备份",
    settings_export: "导出配置备份",
    settings_open_folder: "打开数据目录",
    settings_backup_ok: "已导出 backup.json 到数据目录",
    on: "开",
    off: "关",
};

const EN: Strings = Strings {
    tab_music: "Music",
    tab_ai: "AI",
    tab_memory: "Memory",
    tab_shelf: "Shelf",
    tab_controls: "Controls",

    switch_face_tool: "Tool Pill",
    switch_face_eyes: "Buddy Eyes",
    settings: "Settings",
    collapse: "Collapse",

    music_title: "Now Playing",
    music_subtitle: "SMTC multi-player · Synced lyrics · Optional rhythm",
    music_empty_hint: "No active media session detected",
    music_milestone: "Playback controls & lyrics arrive in M2",

    ai_title: "AI Assistant",
    ai_subtitle: "Streaming chat · Context attach · App Pilot",
    ai_input_placeholder: "Ask anything, or delegate an app task…",
    ai_pilot_title: "App Pilot Takeover & Watch",
    ai_pilot_desc: "Brief UIA/vision takeover (e.g. Antigravity) → silent background watch · Esc or mouse move stops instantly",
    ai_milestone: "Multi-model chat & App Pilot arrive in M4",

    memory_title: "7-Day Memory",
    memory_subtitle: "Clipboard history · Screenshots · Offline OCR · Pin",
    memory_empty_hint: "Clipboard & screenshots will be indexed here in M3 (SQLite FTS5)",
    memory_milestone: "Watchers & OCR arrive in M3",

    shelf_title: "File Shelf",
    shelf_subtitle: "Paths only · Drag out as Copy or Move",
    shelf_drop_hint: "Drag files onto the island in M2 to stage and send to AI",
    shelf_milestone: "OLE drag-drop arrives in M2",

    controls_title: "Quick Controls",
    controls_appearance: "Live Appearance (Ready in M1)",
    controls_system_hint: "Volume / per-app mute / brightness / Wi-Fi / Bluetooth / Night Light / DND arrive in M2",

    tray_open: "Open Island",
    tray_close: "Collapse Island",
    tray_face_toggle: "Switch Idle Face (Tool / Eyes)",
    tray_settings: "Settings…",
    tray_data_dir: "Open Data Folder",
    tray_quit: "Quit Buddy",

    settings_title: "Buddy Settings",
    settings_lang: "Language",
    settings_idle_face: "Idle Face",
    face_tool: "Tool Pill",
    face_eyes: "Buddy Eyes",
    settings_backdrop: "Backdrop",
    backdrop_glass: "Acrylic",
    backdrop_solid: "Pure Black",
    settings_accent: "Accent",
    accent_cyan: "Cyan",
    accent_wallpaper: "Wallpaper",
    accent_windows: "Windows",
    settings_opacity: "Opacity",
    settings_trigger: "Open On",
    trigger_hover: "Hover",
    trigger_click: "Click",
    settings_show_date: "Show date beside clock",
    settings_oled_hide: "OLED auto-hide (touch top edge)",
    settings_slim_max: "Slim line over maximized windows",
    settings_hide_games: "Hide during fullscreen games",
    settings_autostart: "Launch at Windows startup",
    settings_data_section: "Data & Backup",
    settings_export: "Export Backup",
    settings_open_folder: "Open Data Folder",
    settings_backup_ok: "Saved backup.json in data folder",
    on: "On",
    off: "Off",
};

pub fn strings(lang: Lang) -> &'static Strings {
    match lang {
        Lang::Zh => &ZH,
        Lang::En => &EN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_locales_have_core_labels() {
        for lang in [Lang::Zh, Lang::En] {
            let s = strings(lang);
            assert!(!s.tab_music.is_empty());
            assert!(!s.tab_ai.is_empty());
            assert!(!s.tab_memory.is_empty());
            assert!(!s.tab_shelf.is_empty());
            assert!(!s.tab_controls.is_empty());
            assert!(!s.settings_title.is_empty());
        }
    }
}
