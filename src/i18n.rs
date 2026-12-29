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

    // M1/M2 panel copy
    pub music_title: &'static str,
    #[allow(dead_code)]
    pub music_subtitle: &'static str,
    pub music_empty_hint: &'static str,
    pub music_no_lyrics: &'static str,
    pub music_lyrics_loading: &'static str,
    pub music_lyrics_on: &'static str,
    pub music_lyrics_off: &'static str,
    pub music_unknown_artist: &'static str,

    pub ai_title: &'static str,
    pub ai_subtitle: &'static str,
    pub ai_input_placeholder: &'static str,
    pub ai_pilot_title: &'static str,
    pub ai_pilot_desc: &'static str,
    pub ai_milestone: &'static str,
    pub ai_attached_file: &'static str,

    pub memory_title: &'static str,
    pub memory_subtitle: &'static str,
    pub memory_empty_hint: &'static str,
    pub memory_milestone: &'static str,

    pub shelf_title: &'static str,
    pub shelf_subtitle: &'static str,
    pub shelf_drop_hint: &'static str,
    pub shelf_copy: &'static str,
    pub shelf_move: &'static str,
    pub shelf_drag_all: &'static str,
    pub shelf_clear: &'static str,
    pub shelf_empty_title: &'static str,
    pub shelf_dir_label: &'static str,
    pub shelf_send_ai: &'static str,

    #[allow(dead_code)]
    pub controls_title: &'static str,
    pub controls_vol: &'static str,
    pub controls_brightness: &'static str,
    pub controls_brightness_na: &'static str,
    pub controls_wifi: &'static str,
    pub controls_bluetooth: &'static str,
    pub controls_night_light: &'static str,
    pub controls_dnd: &'static str,
    pub controls_keep_awake: &'static str,
    pub controls_mixer_title: &'static str,
    pub controls_mixer_empty: &'static str,
    pub controls_unavailable: &'static str,

    // OSD
    pub osd_volume: &'static str,
    pub osd_muted: &'static str,
    pub osd_brightness: &'static str,
    pub osd_mic_muted: &'static str,
    pub osd_mic_on: &'static str,
    pub osd_caps_on: &'static str,
    pub osd_caps_off: &'static str,
    pub osd_bt_connected: &'static str,
    pub osd_bt_disconnected: &'static str,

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
    pub settings_synced_lyrics: &'static str,
    pub settings_closed_lyrics: &'static str,
    pub settings_music_rhythm: &'static str,
    pub settings_osd_popups: &'static str,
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

    music_title: "正在播放",
    music_subtitle: "SMTC 多播放器 · 同步歌词 · 可选律动",
    music_empty_hint: "当前未检测到播放中的媒体",
    music_no_lyrics: "暂无同步歌词",
    music_lyrics_loading: "正在获取同步歌词…",
    music_lyrics_on: "词",
    music_lyrics_off: "词关",
    music_unknown_artist: "未知艺术家",

    ai_title: "AI 助手",
    ai_subtitle: "流式问答 · 上下文引用 · App Pilot",
    ai_input_placeholder: "输入问题，或交代 Buddy 帮你操作软件…",
    ai_pilot_title: "App Pilot 托管盯梢",
    ai_pilot_desc: "短暂接管操作目标软件（如 Antigravity）→ 后台静默盯梢进度 · Esc/动鼠标随时急停",
    ai_milestone: "M4 阶段接入多模型与 UIA/视觉盯梢",
    ai_attached_file: "已引用文件",

    memory_title: "7 天记忆库",
    memory_subtitle: "剪贴板历史 · 截图库 · 离线 OCR · 贴图",
    memory_empty_hint: "剪贴板与截图记录将在 M3 阶段自动收录（SQLite FTS5）",
    memory_milestone: "M3 阶段迁移剪贴板监听与 OCR",

    shelf_title: "文件暂存架",
    shelf_subtitle: "仅记录文件路径 · 绝不擅自改动原文件",
    shelf_drop_hint: "将任意文件或文件夹拖到顶部灵动岛即可暂存",
    shelf_copy: "复制拖出",
    shelf_move: "移动拖出",
    shelf_drag_all: "拖出全部",
    shelf_clear: "清空",
    shelf_empty_title: "暂存架是空的",
    shelf_dir_label: "文件夹",
    shelf_send_ai: "AI",

    controls_title: "快捷控制",
    controls_vol: "主音量",
    controls_brightness: "屏幕亮度",
    controls_brightness_na: "不支持 DDC/CI",
    controls_wifi: "Wi-Fi",
    controls_bluetooth: "蓝牙",
    controls_night_light: "夜间模式",
    controls_dnd: "勿扰模式",
    controls_keep_awake: "防休眠",
    controls_mixer_title: "应用音量",
    controls_mixer_empty: "当前无活跃音频应用",
    controls_unavailable: "不可用",

    osd_volume: "音量",
    osd_muted: "已静音",
    osd_brightness: "亮度",
    osd_mic_muted: "麦克风已静音",
    osd_mic_on: "麦克风已开启",
    osd_caps_on: "大写锁定已开",
    osd_caps_off: "大写锁定已关",
    osd_bt_connected: "已连接",
    osd_bt_disconnected: "已断开",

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
    settings_synced_lyrics: "获取在线同步歌词 (LRCLIB)",
    settings_closed_lyrics: "收起态显示歌名 / 歌词",
    settings_music_rhythm: "眼睛态音乐律动 (WASAPI)",
    settings_osd_popups: "系统 OSD 胶囊弹窗（音量/亮度/蓝牙等）",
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
    music_no_lyrics: "No synced lyrics",
    music_lyrics_loading: "Loading synced lyrics…",
    music_lyrics_on: "Lyrics",
    music_lyrics_off: "Off",
    music_unknown_artist: "Unknown Artist",

    ai_title: "AI Assistant",
    ai_subtitle: "Streaming chat · Context attach · App Pilot",
    ai_input_placeholder: "Ask anything, or delegate an app task…",
    ai_pilot_title: "App Pilot Takeover & Watch",
    ai_pilot_desc: "Brief UIA/vision takeover (e.g. Antigravity) → silent background watch · Esc or mouse move stops instantly",
    ai_milestone: "Multi-model chat & App Pilot arrive in M4",
    ai_attached_file: "Attached",

    memory_title: "7-Day Memory",
    memory_subtitle: "Clipboard history · Screenshots · Offline OCR · Pin",
    memory_empty_hint: "Clipboard & screenshots will be indexed here in M3 (SQLite FTS5)",
    memory_milestone: "Watchers & OCR arrive in M3",

    shelf_title: "File Shelf",
    shelf_subtitle: "Paths only · Originals are never touched",
    shelf_drop_hint: "Drag files or folders onto the top island to stage",
    shelf_copy: "Copy",
    shelf_move: "Move",
    shelf_drag_all: "Drag All",
    shelf_clear: "Clear",
    shelf_empty_title: "Shelf is empty",
    shelf_dir_label: "Folder",
    shelf_send_ai: "AI",

    controls_title: "Quick Controls",
    controls_vol: "Volume",
    controls_brightness: "Brightness",
    controls_brightness_na: "DDC/CI N/A",
    controls_wifi: "Wi-Fi",
    controls_bluetooth: "Bluetooth",
    controls_night_light: "Night Light",
    controls_dnd: "Do Not Disturb",
    controls_keep_awake: "Keep Awake",
    controls_mixer_title: "App Mixer",
    controls_mixer_empty: "No active app audio streams",
    controls_unavailable: "N/A",

    osd_volume: "Volume",
    osd_muted: "Muted",
    osd_brightness: "Brightness",
    osd_mic_muted: "Mic Muted",
    osd_mic_on: "Mic On",
    osd_caps_on: "Caps Lock On",
    osd_caps_off: "Caps Lock Off",
    osd_bt_connected: "Connected",
    osd_bt_disconnected: "Disconnected",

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
    settings_synced_lyrics: "Fetch synced lyrics (LRCLIB)",
    settings_closed_lyrics: "Show song / lyrics on closed pill",
    settings_music_rhythm: "Eyes music rhythm (WASAPI)",
    settings_osd_popups: "System OSD popups (vol/bright/BT)",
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
