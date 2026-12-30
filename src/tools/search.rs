//! `Alt+Space` centered frosted Quick Search bar (`Windows.UI.Composition` Acrylic + Direct2D).
//! Searches installed Start Menu apps, 7-day SQLite Memory (FTS5/LIKE), Shelf items,
//! local Desktop/Documents/Downloads/Pictures files, and offers instant Ask-AI dispatch.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use windows::Foundation::TimeSpan;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBitmapInterpolationMode, CompositionBrush, CompositionColorBrush,
    CompositionDrawingSurface, CompositionGeometricClip, CompositionRoundedRectangleGeometry,
    CompositionStretch, ContainerVisual, SpriteVisual,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_HOSTBACKDROPBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP, VK_BACK, VK_DELETE,
    VK_END, VK_HOME, VK_LEFT, VK_RIGHT,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW,
    KillTimer, LoadCursorW, RegisterClassW, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    ShowWindow, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, IDC_ARROW, SW_SHOW, SW_SHOWNORMAL,
    WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_DESTROY, WM_IME_STARTCOMPOSITION, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_TIMER, WNDCLASSW, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows_core::{h, w, Interface, PCWSTR};
use windows_numerics::{Vector2, Vector3};

use crate::config::{Config, MotionProfile, Rgba, Theme};
use crate::events::{AppEvent, EventBus};
use crate::i18n;
use crate::memory::db::{MemoryDb, MemoryFilter};
use crate::memory::media::{write_text_to_clipboard, SelfCopyGuard};
use crate::osd::OsdKind;
use crate::presence::{primary_monitor_metrics, RectF};
use crate::render::device::{to_winrt_color, RenderDevice};
use crate::shelf::ShelfItem;
use crate::ui::{Painter, TextAlign, TextField};
use crate::window::update_ime_position;

const WIN_W_DIP: f32 = 620.0;
const WIN_H_DIP: f32 = 416.0;
const SEARCH_CLASS: PCWSTR = w!("BuddyV2QuickSearchClass");
const TIMER_CARET: usize = 1;

#[derive(Clone, Debug)]
pub struct AppEntry {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Clone, Default)]
pub struct AppIndex {
    entries: Arc<Mutex<Vec<AppEntry>>>,
}

impl AppIndex {
    pub fn build_async(&self) {
        let store = self.entries.clone();
        std::thread::spawn(move || {
            let mut roots = Vec::new();
            if let Some(pd) = std::env::var_os("ProgramData") {
                roots.push(PathBuf::from(pd).join(r"Microsoft\Windows\Start Menu\Programs"));
            }
            if let Some(ad) = std::env::var_os("APPDATA") {
                roots.push(PathBuf::from(ad).join(r"Microsoft\Windows\Start Menu\Programs"));
            }
            let mut seen = HashSet::new();
            let mut out = Vec::new();
            for root in roots {
                scan_dir_apps(&root, 0, 3, &mut seen, &mut out);
            }
            out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            if let Ok(mut g) = store.lock() {
                *g = out;
            }
        });
    }

    pub fn search(&self, query: &str, limit: usize) -> Vec<AppEntry> {
        let Ok(g) = self.entries.lock() else {
            return Vec::new();
        };
        if query.trim().is_empty() {
            return g.iter().take(limit).cloned().collect();
        }
        let mut scored: Vec<(i32, &AppEntry)> = g
            .iter()
            .filter_map(|e| score_search_match(query, &e.name).map(|s| (s, e)))
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        scored.into_iter().take(limit).map(|(_, e)| e.clone()).collect()
    }
}

fn scan_dir_apps(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    seen: &mut HashSet<String>,
    out: &mut Vec<AppEntry>,
) {
    if depth > max_depth {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let path = ent.path();
        if path.is_dir() {
            scan_dir_apps(&path, depth + 1, max_depth, seen, out);
            continue;
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "lnk" | "url" | "exe") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = stem.to_lowercase();
        if lower.contains("uninstall") || lower.contains("卸载") || !seen.insert(lower) {
            continue;
        }
        out.push(AppEntry {
            name: stem.to_string(),
            path,
        });
    }
}

fn scan_local_files(query: &str, shelf: &[ShelfItem], limit: usize) -> Vec<AppEntry> {
    let q = query.trim();
    if q.is_empty() {
        return shelf
            .iter()
            .take(limit)
            .map(|it| AppEntry {
                name: it.name.clone(),
                path: it.path.clone(),
            })
            .collect();
    }

    let mut scored: Vec<(i32, AppEntry)> = Vec::new();
    let mut seen = HashSet::new();

    for it in shelf {
        if let Some(s) = score_search_match(q, &it.name) {
            if seen.insert(it.path.to_string_lossy().to_lowercase()) {
                scored.push((
                    s + 15,
                    AppEntry {
                        name: it.name.clone(),
                        path: it.path.clone(),
                    },
                ));
            }
        }
    }

    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        let mut budget = 600usize;
        for sub in ["Desktop", "Documents", "Downloads", "Pictures"] {
            let root = home.join(sub);
            scan_dir_files(&root, q, 0, 2, &mut budget, &mut seen, &mut scored);
        }
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    scored.into_iter().take(limit).map(|(_, e)| e).collect()
}

fn scan_dir_files(
    dir: &Path,
    query: &str,
    depth: usize,
    max_depth: usize,
    budget: &mut usize,
    seen: &mut HashSet<String>,
    out: &mut Vec<(i32, AppEntry)>,
) {
    if depth > max_depth || *budget == 0 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let path = ent.path();
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        if let Some(score) = score_search_match(query, name) {
            if seen.insert(path.to_string_lossy().to_lowercase()) {
                out.push((
                    score,
                    AppEntry {
                        name: name.to_string(),
                        path: path.clone(),
                    },
                ));
            }
        }
        if path.is_dir() && depth < max_depth {
            scan_dir_files(&path, query, depth + 1, max_depth, budget, seen, out);
        }
    }
}

/// Pure fuzzy/ranking score: exact > prefix > word-boundary > substring.
pub fn score_search_match(query: &str, candidate: &str) -> Option<i32> {
    let q = query.trim().to_lowercase();
    let c = candidate.to_lowercase();
    if q.is_empty() {
        return Some(1);
    }
    if c == q {
        return Some(100);
    }
    if c.starts_with(&q) {
        return Some(85);
    }
    if let Some(pos) = c.find(&q) {
        let is_word_start = c[..pos]
            .chars()
            .next_back()
            .map(|ch| !ch.is_alphanumeric())
            .unwrap_or(true);
        if is_word_start {
            return Some(70 - (pos.min(20) as i32));
        }
        return Some(45 - (pos.min(20) as i32));
    }
    None
}

#[derive(Clone, Debug)]
enum SearchResultKind {
    App(PathBuf),
    Memory { text: String, file_path: Option<String> },
    File(PathBuf),
    AskAi(String),
}

#[derive(Clone, Debug)]
struct SearchRow {
    group: &'static str,
    title: String,
    subtitle: String,
    kind: SearchResultKind,
}

struct SearchCtx {
    bus: EventBus,
    db: Arc<MemoryDb>,
    guard: Arc<SelfCopyGuard>,
    app_index: AppIndex,
    shelf_snapshot: Vec<ShelfItem>,
    cfg: Config,
    theme: Theme,
    device: RenderDevice,
    surface: CompositionDrawingSurface,
    scale: f32,
    input: TextField,
    caret_visible: bool,
    caret_rect: Option<RectF>,
    pending_surrogate: Option<u16>,
    rows: Vec<SearchRow>,
    row_rects: Vec<RectF>,
    selected: usize,
    closing: bool,
}

pub struct QuickSearchWindow {
    hwnd: HWND,
    _target: DesktopWindowTarget,
    _root: ContainerVisual,
    _backdrop: SpriteVisual,
    _tint: CompositionColorBrush,
    _ctx: Box<SearchCtx>,
}

impl QuickSearchWindow {
    pub fn open(
        device: &RenderDevice,
        bus: EventBus,
        db: Arc<MemoryDb>,
        guard: Arc<SelfCopyGuard>,
        app_index: AppIndex,
        shelf_snapshot: Vec<ShelfItem>,
        cfg: Config,
        theme: Theme,
    ) -> windows_core::Result<Self> {
        let m = primary_monitor_metrics();
        let scale = m.scale();
        let w_px = (WIN_W_DIP * scale).round() as i32;
        let h_px = (WIN_H_DIP * scale).round() as i32;
        let x = m.work_x + ((m.work_w - w_px) / 2).max(0);
        let y = m.work_y + (m.work_h as f32 * 0.18).round() as i32;

        let hwnd = unsafe {
            let hinst = GetModuleHandleW(None)?;
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(search_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: SEARCH_CLASS,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                SEARCH_CLASS,
                w!("Buddy Quick Search"),
                WS_POPUP,
                x,
                y,
                w_px,
                h_px,
                None,
                None,
                Some(hinst.into()),
                None,
            )?
        };
        let use_host_backdrop: i32 = 1;
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                &use_host_backdrop as *const i32 as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            )
        };

        let actual_dpi = unsafe { GetDpiForWindow(hwnd).max(96) };
        let actual_scale = actual_dpi as f32 / 96.0;
        let mut cr = RECT::default();
        let _ = unsafe { GetClientRect(hwnd, &mut cr) };
        let surf_w = (cr.right - cr.left).max(1) as f32;
        let surf_h = (cr.bottom - cr.top).max(1) as f32;

        let c = &device.compositor;
        let interop: ICompositorDesktopInterop = c.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, true)? };
        let root = c.CreateContainerVisual()?;
        root.SetSize(Vector2 { X: surf_w, Y: surf_h })?;
        root.SetCenterPoint(Vector3 {
            X: surf_w * 0.5,
            Y: surf_h * 0.35,
            Z: 0.0,
        })?;
        target.SetRoot(&root)?;

        let clip_geom: CompositionRoundedRectangleGeometry = c.CreateRoundedRectangleGeometry()?;
        clip_geom.SetSize(Vector2 { X: surf_w, Y: surf_h })?;
        clip_geom.SetCornerRadius(Vector2 {
            X: 20.0 * actual_scale,
            Y: 20.0 * actual_scale,
        })?;
        let clip: CompositionGeometricClip = c.CreateGeometricClip()?;
        clip.SetGeometry(&clip_geom)?;
        root.SetClip(&clip)?;

        let full = Vector2 { X: 1.0, Y: 1.0 };
        let backdrop = c.CreateSpriteVisual()?;
        backdrop.SetRelativeSizeAdjustment(full)?;
        if theme.use_host_blur {
            let host_brush: CompositionBrush =
                crate::render::create_frosted_backdrop_brush(c, 26.0)?;
            backdrop.SetBrush(&host_brush)?;
        }

        let tint = c.CreateColorBrush()?;
        tint.SetColor(to_winrt_color(theme.tint.with_alpha((theme.tint.a + 0.14).min(0.96))))?;
        let tint_vis = c.CreateSpriteVisual()?;
        tint_vis.SetRelativeSizeAdjustment(full)?;
        tint_vis.SetBrush(&tint)?;

        let surface = device.create_surface(surf_w, surf_h)?;
        let content_brush = c.CreateSurfaceBrushWithSurface(&surface)?;
        content_brush.SetStretch(CompositionStretch::None)?;
        content_brush.SetBitmapInterpolationMode(CompositionBitmapInterpolationMode::Linear)?;
        let content_vis = c.CreateSpriteVisual()?;
        content_vis.SetSize(Vector2 { X: surf_w, Y: surf_h })?;
        content_vis.SetBrush(&content_brush)?;

        let kids = root.Children()?;
        kids.InsertAtTop(&backdrop)?;
        kids.InsertAtTop(&tint_vis)?;
        kids.InsertAtTop(&content_vis)?;

        let mut input = TextField::default();
        input.focused = true;
        let mut ctx = Box::new(SearchCtx {
            bus,
            db,
            guard,
            app_index,
            shelf_snapshot,
            cfg,
            theme,
            device: device.clone(),
            surface,
            scale: actual_scale,
            input,
            caret_visible: true,
            caret_rect: None,
            pending_surrogate: None,
            rows: Vec::new(),
            row_rects: Vec::new(),
            selected: 0,
            closing: false,
        });
        ctx.refresh_results();
        ctx.redraw();

        if ctx.cfg.motion != MotionProfile::Reduced {
            let ms = |m: i64| TimeSpan { Duration: m * 10_000 };
            let _ = root.SetOpacity(1.0);
            let _ = root.SetOffset(Vector3 { X: 0.0, Y: 0.0, Z: 0.0 });
            let _ = root.SetScale(Vector3 { X: 1.0, Y: 1.0, Z: 1.0 });
            if let Ok(ease) = c.CreateCubicBezierEasingFunction(
                Vector2 { X: 0.16, Y: 1.0 },
                Vector2 { X: 0.30, Y: 1.0 },
            ) {
                if let Ok(op) = c.CreateScalarKeyFrameAnimation() {
                    let _ = op.SetDuration(ms(170));
                    let _ = op.InsertKeyFrame(0.0, 0.0);
                    let _ = op.InsertKeyFrameWithEasingFunction(1.0, 1.0, &ease);
                    let _ = root.StartAnimation(h!("Opacity"), &op);
                }
                if let Ok(off) = c.CreateVector3KeyFrameAnimation() {
                    let _ = off.SetDuration(ms(220));
                    let _ = off.InsertKeyFrame(
                        0.0,
                        Vector3 {
                            X: 0.0,
                            Y: -10.0 * actual_scale,
                            Z: 0.0,
                        },
                    );
                    let _ = off.InsertKeyFrameWithEasingFunction(
                        1.0,
                        Vector3 { X: 0.0, Y: 0.0, Z: 0.0 },
                        &ease,
                    );
                    let _ = root.StartAnimation(h!("Offset"), &off);
                }
                if let Ok(sc) = c.CreateVector3KeyFrameAnimation() {
                    let is_bouncy = ctx.cfg.motion == MotionProfile::Bouncy;
                    let _ = sc.SetDuration(ms(if is_bouncy { 250 } else { 200 }));
                    let _ = sc.InsertKeyFrame(0.0, Vector3 { X: 0.94, Y: 0.94, Z: 1.0 });
                    if is_bouncy {
                        let _ = sc.InsertKeyFrameWithEasingFunction(
                            0.68,
                            Vector3 { X: 1.012, Y: 1.012, Z: 1.0 },
                            &ease,
                        );
                    }
                    let _ = sc.InsertKeyFrameWithEasingFunction(
                        1.0,
                        Vector3 { X: 1.0, Y: 1.0, Z: 1.0 },
                        &ease,
                    );
                    let _ = root.StartAnimation(h!("Scale"), &sc);
                }
            }
        }

        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut *ctx as *mut SearchCtx as isize);
            let _ = SetTimer(Some(hwnd), TIMER_CARET, 530, None);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }

        Ok(Self {
            hwnd,
            _target: target,
            _root: root,
            _backdrop: backdrop,
            _tint: tint,
            _ctx: ctx,
        })
    }
}

impl Drop for QuickSearchWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_CARET);
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

impl SearchCtx {
    fn refresh_results(&mut self) {
        let s = i18n::strings(self.cfg.language);
        let q = self.input.text.trim().to_string();
        self.rows.clear();

        let app_limit = if q.is_empty() { 4 } else { 4 };
        for app in self.app_index.search(&q, app_limit) {
            self.rows.push(SearchRow {
                group: s.search_apps,
                title: app.name,
                subtitle: app.path.to_string_lossy().to_string(),
                kind: SearchResultKind::App(app.path),
            });
        }

        let mem_limit = if q.is_empty() { 3 } else { 4 };
        if let Ok(items) = self.db.list_memories(Some(&q), MemoryFilter::All, mem_limit) {
            for it in items {
                let text = it
                    .content_text
                    .clone()
                    .unwrap_or_else(|| it.file_path.clone().unwrap_or_default());
                let preview: String = text.replace('\n', " ").chars().take(72).collect();
                self.rows.push(SearchRow {
                    group: s.search_memory,
                    title: preview,
                    subtitle: it.app_name,
                    kind: SearchResultKind::Memory {
                        text,
                        file_path: it.file_path,
                    },
                });
            }
        }

        if !q.is_empty() {
            for f in scan_local_files(&q, &self.shelf_snapshot, 3) {
                self.rows.push(SearchRow {
                    group: s.search_files,
                    title: f.name,
                    subtitle: f.path.to_string_lossy().to_string(),
                    kind: SearchResultKind::File(f.path),
                });
            }
            self.rows.push(SearchRow {
                group: "AI",
                title: format!("{}{q}", s.search_ask_ai),
                subtitle: "Enter / Ctrl+Enter".to_string(),
                kind: SearchResultKind::AskAi(q),
            });
        }

        if self.selected >= self.rows.len() {
            self.selected = 0;
        }
    }

    fn execute_row(&mut self, hwnd: HWND, idx: usize) {
        let Some(row) = self.rows.get(idx).cloned() else {
            return;
        };
        let s = i18n::strings(self.cfg.language);
        self.closing = true;
        match row.kind {
            SearchResultKind::App(path) | SearchResultKind::File(path) => {
                let mut wide: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
                wide.push(0);
                unsafe {
                    let _ = ShellExecuteW(
                        Some(hwnd),
                        w!("open"),
                        PCWSTR(wide.as_ptr()),
                        None,
                        None,
                        SW_SHOWNORMAL,
                    );
                }
            }
            SearchResultKind::Memory { text, file_path } => {
                let copy_val = if !text.is_empty() {
                    text
                } else {
                    file_path.unwrap_or_default()
                };
                if !copy_val.is_empty() && write_text_to_clipboard(&copy_val, &self.guard).is_ok() {
                    self.bus.send(AppEvent::Osd(OsdKind::Toast {
                        title: s.memory_copy.to_string(),
                        subtitle: copy_val.chars().take(36).collect(),
                    }));
                }
            }
            SearchResultKind::AskAi(q) => {
                self.bus.send(AppEvent::QuickSearchAskAi(q));
            }
        }
        self.bus.send(AppEvent::QuickSearchClosed);
    }

    fn redraw(&mut self) {
        let s = i18n::strings(self.cfg.language);
        let dpi = self.scale * 96.0;
        let theme = self.theme;
        let mut row_rects = Vec::with_capacity(self.rows.len());
        let mut caret_rect = None;

        let _ = self.device.draw_surface(&self.surface, dpi, |dc, _dw| {
            let mut p = Painter::new(dc, &self.device, self.scale, None);
            let outer = RectF::new(0.0, 0.0, WIN_W_DIP, WIN_H_DIP);
            p.stroke_round_rect(outer, 20.0, 1.0, theme.border);

            // Search input header
            let input_r = RectF::new(16.0, 14.0, WIN_W_DIP - 32.0, 44.0);
            p.fill_round_rect(input_r, 14.0, Rgba::rgba8(255, 255, 255, 0.07));
            p.stroke_round_rect(input_r, 14.0, 1.0, theme.accent.with_alpha(0.45));

            p.text(
                RectF::new(input_r.x + 12.0, input_r.y, 24.0, input_r.h),
                "⌕",
                17.0,
                500,
                theme.accent,
                TextAlign::Center,
            );

            let tx = input_r.x + 40.0;
            let tw = input_r.w - 54.0;
            if self.input.text.is_empty() {
                p.text(
                    RectF::new(tx, input_r.y, tw, input_r.h),
                    s.search_placeholder,
                    14.5,
                    450,
                    theme.text_muted,
                    TextAlign::Left,
                );
                if self.caret_visible {
                    p.text_cursor(tx, input_r.y + 12.0, 20.0, theme.accent);
                }
            } else {
                p.push_clip(RectF::new(tx, input_r.y, tw, input_r.h));
                p.text(
                    RectF::new(tx, input_r.y, tw, input_r.h),
                    &self.input.text,
                    14.5,
                    500,
                    theme.text_primary,
                    TextAlign::Left,
                );
                if self.caret_visible {
                    let prefix = self.input.before_cursor();
                    let cw = p.measure_text_width(prefix, 14.5, 500);
                    p.text_cursor(tx + cw, input_r.y + 12.0, 20.0, theme.accent);
                }
                p.pop_clip();
            }

            // Results list
            let mut ry = 68.0;
            let max_y = WIN_H_DIP - 34.0;
            if self.rows.is_empty() {
                p.text(
                    RectF::new(24.0, 120.0, WIN_W_DIP - 48.0, 100.0),
                    s.search_empty,
                    13.0,
                    450,
                    theme.text_muted,
                    TextAlign::Center,
                );
            } else {
                for (i, row) in self.rows.iter().take(9).enumerate() {
                    if ry + 34.0 > max_y {
                        break;
                    }
                    let rr = RectF::new(16.0, ry, WIN_W_DIP - 32.0, 33.0);
                    let active = i == self.selected;
                    if active {
                        p.fill_round_rect(rr, 10.0, theme.accent_soft);
                        p.stroke_round_rect(rr, 10.0, 1.0, theme.accent.with_alpha(0.45));
                    } else {
                        p.fill_round_rect(rr, 10.0, Rgba::rgba8(255, 255, 255, 0.025));
                    }

                    // Group pill
                    let gp = RectF::new(rr.x + 8.0, rr.y + 7.5, 44.0, 18.0);
                    p.fill_round_rect(gp, 9.0, Rgba::rgba8(255, 255, 255, 0.08));
                    p.text(gp, row.group, 9.5, 600, theme.accent, TextAlign::Center);

                    p.text(
                        RectF::new(rr.x + 60.0, rr.y, rr.w - 208.0, rr.h),
                        &row.title,
                        12.5,
                        if active { 600 } else { 500 },
                        theme.text_primary,
                        TextAlign::Left,
                    );
                    p.text(
                        RectF::new(rr.x + rr.w - 142.0, rr.y, 132.0, rr.h),
                        &row.subtitle,
                        10.5,
                        450,
                        theme.text_muted,
                        TextAlign::Right,
                    );
                    row_rects.push(rr);
                    ry += 35.0;
                }
            }

            // Footer hint
            p.line(16.0, WIN_H_DIP - 30.0, WIN_W_DIP - 16.0, WIN_H_DIP - 30.0, 1.0, Rgba::rgba8(255, 255, 255, 0.08));
            p.text(
                RectF::new(18.0, WIN_H_DIP - 26.0, WIN_W_DIP - 36.0, 20.0),
                s.search_hint,
                10.5,
                450,
                theme.text_muted,
                TextAlign::Center,
            );

            let (_, c_opt) = p.take_hits();
            caret_rect = c_opt;
        });

        self.row_rects = row_rects;
        self.caret_rect = caret_rect;
    }
}

unsafe extern "system" fn search_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut SearchCtx;
    if !ptr.is_null() {
        let ctx = unsafe { &mut *ptr };
        match msg {
            WM_TIMER => {
                if wparam.0 == TIMER_CARET {
                    ctx.caret_visible = !ctx.caret_visible;
                    ctx.redraw();
                }
                return LRESULT(0);
            }
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) == WA_INACTIVE as usize && !ctx.closing {
                    ctx.closing = true;
                    ctx.bus.send(AppEvent::QuickSearchClosed);
                }
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / ctx.scale;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / ctx.scale;
                if let Some(idx) = ctx.row_rects.iter().position(|r| r.contains(x, y)) {
                    if idx != ctx.selected {
                        ctx.selected = idx;
                        ctx.redraw();
                    }
                }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / ctx.scale;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / ctx.scale;
                if let Some(idx) = ctx.row_rects.iter().position(|r| r.contains(x, y)) {
                    ctx.execute_row(hwnd, idx);
                }
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                let vk = wparam.0 as u32;
                if vk == VK_ESCAPE.0 as u32 {
                    ctx.closing = true;
                    ctx.bus.send(AppEvent::QuickSearchClosed);
                    return LRESULT(0);
                }
                if vk == VK_RETURN.0 as u32 {
                    let ctrl = unsafe { (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };
                    let q = ctx.input.text.trim().to_string();
                    if ctrl && !q.is_empty() {
                        ctx.closing = true;
                        ctx.bus.send(AppEvent::QuickSearchAskAi(q));
                        ctx.bus.send(AppEvent::QuickSearchClosed);
                        return LRESULT(0);
                    }
                    ctx.execute_row(hwnd, ctx.selected);
                    return LRESULT(0);
                }
                if vk == VK_DOWN.0 as u32 {
                    if !ctx.rows.is_empty() {
                        ctx.selected = (ctx.selected + 1) % ctx.rows.len().min(9);
                        ctx.redraw();
                    }
                    return LRESULT(0);
                }
                if vk == VK_UP.0 as u32 {
                    if !ctx.rows.is_empty() {
                        let n = ctx.rows.len().min(9);
                        ctx.selected = (ctx.selected + n - 1) % n;
                        ctx.redraw();
                    }
                    return LRESULT(0);
                }
                let mut edited = true;
                match vk {
                    x if x == VK_BACK.0 as u32 => ctx.input.backspace(),
                    x if x == VK_DELETE.0 as u32 => ctx.input.delete(),
                    x if x == VK_LEFT.0 as u32 => {
                        ctx.input.move_left();
                        edited = false;
                    }
                    x if x == VK_RIGHT.0 as u32 => {
                        ctx.input.move_right();
                        edited = false;
                    }
                    x if x == VK_HOME.0 as u32 => {
                        ctx.input.home();
                        edited = false;
                    }
                    x if x == VK_END.0 as u32 => {
                        ctx.input.end();
                        edited = false;
                    }
                    _ => return LRESULT(0),
                }
                if edited {
                    ctx.refresh_results();
                }
                ctx.caret_visible = true;
                ctx.redraw();
                return LRESULT(0);
            }
            WM_CHAR => {
                let unit = wparam.0 as u16;
                if (0xD800..=0xDBFF).contains(&unit) {
                    ctx.pending_surrogate = Some(unit);
                    return LRESULT(0);
                }
                let ch = if (0xDC00..=0xDFFF).contains(&unit) {
                    if let Some(hi) = ctx.pending_surrogate.take() {
                        char::decode_utf16([hi, unit]).next().and_then(|r| r.ok())
                    } else {
                        None
                    }
                } else {
                    ctx.pending_surrogate = None;
                    char::from_u32(unit as u32)
                };
                if let Some(c) = ch {
                    if !c.is_control() {
                        ctx.input.insert_char(c);
                        ctx.refresh_results();
                        ctx.caret_visible = true;
                        ctx.redraw();
                        update_ime_position(hwnd, ctx.caret_rect, ctx.scale);
                    }
                }
                return LRESULT(0);
            }
            WM_IME_STARTCOMPOSITION => {
                update_ime_position(hwnd, ctx.caret_rect, ctx.scale);
            }
            WM_DESTROY => {
                return LRESULT(0);
            }
            _ => {}
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_ranking_prefers_exact_and_prefix() {
        let exact = score_search_match("code", "Code").unwrap();
        let prefix = score_search_match("code", "Code Insiders").unwrap();
        let boundary = score_search_match("code", "VS Code").unwrap();
        let sub = score_search_match("code", "unicode_helper").unwrap();
        assert!(exact > prefix);
        assert!(prefix > boundary);
        assert!(boundary > sub);
        assert!(score_search_match("zzz", "Buddy").is_none());
    }
}
