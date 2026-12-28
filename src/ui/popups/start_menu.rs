use crate::core::config::{normalize_path, AccentColor, PinnedApp, StartMenuConfig, SurfaceMode};
use crate::core::icons::IconCache;
use crate::core::layered::{trim_working_set, LayeredSurface};
use crate::core::win_utils::primary_monitor_rect;
use crate::system::apps_catalog::{
    launch_catalog_app, normalize_app_id, CatalogApp, SharedAppsCatalog,
};
use crate::system::lyrics::url_encode;
use crate::system::windows_tracker::launch_app;
use crate::ui::chrome::{draw_surface, global_surface_cfg, SurfaceSpec};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1DCRenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_ESCAPE, VK_LWIN,
    VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, KillTimer, LoadCursorW, PostMessageW,
    RegisterClassW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CREATESTRUCTW, GWLP_USERDATA, HWND_TOPMOST, IDC_HAND, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE,
    SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_CHAR, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCCREATE, WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

pub const WM_TOGGLE_START: u32 = WM_APP + 45;
pub const WM_START_MENU_ACTION: u32 = WM_APP + 46;
pub const WM_START_CATALOG_READY: u32 = WM_APP + 47;

const TIMER_LAZY_ICONS: usize = 1;
const SHADOW_PAD: i32 = 16;
const FOOTER_H: f32 = 54.0;
const ROW_H: f32 = 42.0;
const CTX_W: f32 = 216.0;
const CTX_ROW_H: f32 = 34.0;
const CTX_PAD: f32 = 6.0;

#[derive(Clone)]
pub enum StartMenuAction {
    TogglePin { name: String, target: String },
    HideApp { id: String },
}

#[derive(Clone)]
struct StartApp {
    id: String,
    name: String,
    path: String,
    args: String,
}

#[derive(Clone)]
struct ContextMenuState {
    rect: D2D_RECT_F,
    name: String,
    target: String,
    app_id: String,
    is_pinned: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StartHit {
    Pinned(usize),
    PinnedUnpin(usize),
    App(usize),
    AppPin(usize),
    AppMenu(usize),
    WebSearch,
    PowerBtn,
    PowerAction(usize), // 0=Lock, 1=Sleep, 2=Restart, 3=Shutdown
    CtxItem(usize),     // 0=TogglePin, 1=HideApp
}

pub struct StartMenuWindow {
    pub hwnd: HWND,
    owner_hwnd: HWND,
    rt: ID2D1DCRenderTarget,
    search_fmt: IDWriteTextFormat,
    section_fmt: IDWriteTextFormat,
    tile_fmt: IDWriteTextFormat,
    row_fmt: IDWriteTextFormat,
    user_fmt: IDWriteTextFormat,
    btn_fmt: IDWriteTextFormat,
    ctx_fmt: IDWriteTextFormat,
    surface: Option<LayeredSurface>,
    icon_cache: IconCache,
    bitmap_cache: HashMap<String, ID2D1Bitmap>,

    catalog: SharedAppsCatalog,
    cfg: StartMenuConfig,
    accent: AccentColor,
    pinned: Vec<StartApp>,
    all_apps: Vec<CatalogApp>,
    filtered: Vec<usize>, // indices into all_apps

    query: String,
    scroll_y: f32,
    hovered: Option<StartHit>,
    cursor_local: Option<(f32, f32)>,
    power_open: bool,
    ctx_menu: Option<ContextMenuState>,
    pending_action: Option<StartMenuAction>,
    lazy_timer_running: bool,
    brave_exe_path: Option<String>,
    username: String,

    visible: bool,
    pos_x: i32,
    pos_y: i32,
}

impl StartMenuWindow {
    pub fn new(
        hinstance: HINSTANCE,
        owner_hwnd: HWND,
        rt: ID2D1DCRenderTarget,
        dwrite: &IDWriteFactory,
        catalog: SharedAppsCatalog,
    ) -> windows::core::Result<Box<Self>> {
        let make_fmt = |size: f32, weight, align| unsafe {
            let f = dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("it-IT"),
            )?;
            let _ = f.SetTextAlignment(align);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            Ok::<_, windows::core::Error>(f)
        };

        let search_fmt = make_fmt(15.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let section_fmt =
            make_fmt(13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let tile_fmt = make_fmt(12.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let row_fmt = make_fmt(13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let user_fmt = make_fmt(13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let btn_fmt = make_fmt(12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let ctx_fmt = make_fmt(12.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;

        let username = std::env::var("USERNAME").unwrap_or_else(|_| "Utente".to_string());
        let cfg = StartMenuConfig::default();

        let mut sm = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            owner_hwnd,
            rt,
            search_fmt,
            section_fmt,
            tile_fmt,
            row_fmt,
            user_fmt,
            btn_fmt,
            ctx_fmt,
            surface: None,
            icon_cache: IconCache::new(),
            bitmap_cache: HashMap::new(),
            catalog,
            cfg: cfg.clone(),
            accent: AccentColor::Ice,
            pinned: Vec::new(),
            all_apps: Vec::new(),
            filtered: Vec::new(),
            query: String::new(),
            scroll_y: 0.0,
            hovered: None,
            cursor_local: None,
            power_open: false,
            ctx_menu: None,
            pending_action: None,
            lazy_timer_running: false,
            brave_exe_path: find_brave_exe().map(|p| p.to_string_lossy().to_string()),
            username,
            visible: false,
            pos_x: 0,
            pos_y: 0,
        });

        unsafe {
            let class_name = w!("PillDockStartMenuClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(start_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *sm as *mut StartMenuWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class_name,
                w!("PillStart"),
                WS_POPUP,
                0,
                0,
                cfg.width + SHADOW_PAD * 2,
                cfg.height + SHADOW_PAD * 2,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            sm.hwnd = hwnd;
        }

        Ok(sm)
    }

    #[allow(dead_code)]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn take_pending_action(&mut self) -> Option<StartMenuAction> {
        self.pending_action.take()
    }

    pub fn on_catalog_ready(&mut self) {
        self.all_apps = self.catalog.snapshot();
        self.rebuild_filter();
        if self.visible {
            self.render();
        }
    }

    pub fn sync_from_config(
        &mut self,
        cfg: &StartMenuConfig,
        accent: AccentColor,
        pinned: &[PinnedApp],
        dock_top_y: i32,
        monitor_rect: RECT,
    ) {
        self.cfg = cfg.clone();
        self.cfg.width = self.cfg.width.clamp(440, 720);
        self.cfg.height = self.cfg.height.clamp(440, 760);
        self.cfg.pinned_cols = self.cfg.pinned_cols.clamp(4, 6);
        self.accent = accent;
        self.pinned = pinned
            .iter()
            .map(|p| StartApp {
                id: normalize_app_id(&p.exe_path),
                name: p.name.clone(),
                path: p.exe_path.clone(),
                args: p.args.clone(),
            })
            .collect();
        self.rebuild_filter();
        if self.visible {
            let mon_w = monitor_rect.right - monitor_rect.left;
            let win_w = self.cfg.width + SHADOW_PAD * 2;
            let win_h = self.cfg.height + SHADOW_PAD * 2;
            self.pos_x = monitor_rect.left + (mon_w - win_w) / 2;
            let bottom_anchor = dock_top_y.min(monitor_rect.bottom - 18);
            self.pos_y = (bottom_anchor - self.cfg.height - 10 - SHADOW_PAD)
                .clamp(monitor_rect.top + 12 - SHADOW_PAD, monitor_rect.bottom - win_h + SHADOW_PAD);
            self.render();
        }
    }

    pub fn toggle(
        &mut self,
        cfg: &StartMenuConfig,
        accent: AccentColor,
        pinned: &[PinnedApp],
        dock_top_y: i32,
        monitor_rect: RECT,
    ) {
        if self.visible {
            self.hide();
            return;
        }
        self.cfg = cfg.clone();
        self.cfg.width = self.cfg.width.clamp(440, 720);
        self.cfg.height = self.cfg.height.clamp(440, 760);
        self.cfg.pinned_cols = self.cfg.pinned_cols.clamp(4, 6);
        self.accent = accent;
        self.query.clear();
        self.scroll_y = 0.0;
        self.hovered = None;
        self.power_open = false;
        self.ctx_menu = None;

        self.pinned = pinned
            .iter()
            .map(|p| StartApp {
                id: normalize_app_id(&p.exe_path),
                name: p.name.clone(),
                path: p.exe_path.clone(),
                args: p.args.clone(),
            })
            .collect();

        if self.all_apps.is_empty() && self.catalog.is_loaded() {
            self.all_apps = self.catalog.snapshot();
        }
        self.rebuild_filter();

        let mon_w = monitor_rect.right - monitor_rect.left;
        let win_w = self.cfg.width + SHADOW_PAD * 2;
        let win_h = self.cfg.height + SHADOW_PAD * 2;
        self.pos_x = monitor_rect.left + (mon_w - win_w) / 2;
        let bottom_anchor = dock_top_y.min(monitor_rect.bottom - 18);
        self.pos_y = (bottom_anchor - self.cfg.height - 10 - SHADOW_PAD)
            .clamp(monitor_rect.top + 12 - SHADOW_PAD, monitor_rect.bottom - win_h + SHADOW_PAD);

        self.render();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE,
            );
            let _ = SetForegroundWindow(self.hwnd);
        }
        self.visible = true;
    }

    pub fn hide(&mut self) {
        self.stop_lazy_timer();
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.power_open = false;
            self.ctx_menu = None;
            self.hovered = None;
            self.cursor_local = None;
            self.surface = None;
            self.bitmap_cache.clear();
            self.bitmap_cache.shrink_to_fit();
            self.icon_cache.clear();
            trim_working_set();
        }
    }

    fn stop_lazy_timer(&mut self) {
        if self.lazy_timer_running {
            self.lazy_timer_running = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_LAZY_ICONS);
            }
        }
    }

    fn rebuild_filter(&mut self) {
        let q = self.query.trim().to_lowercase();
        let hidden_set: HashSet<String> = self
            .cfg
            .hidden_apps
            .iter()
            .map(|h| normalize_app_id(h))
            .collect();
        let hide_noise = self.cfg.hide_system_utilities;

        self.filtered.clear();
        for (i, app) in self.all_apps.iter().enumerate() {
            if hidden_set.contains(&app.id) {
                continue;
            }
            if hide_noise && app.is_noise {
                continue;
            }
            if q.is_empty() || app.name_lower.contains(&q) {
                self.filtered.push(i);
            }
        }
        self.scroll_y = 0.0;
    }

    fn list_top_y(&self) -> f32 {
        let mut y = SHADOW_PAD as f32 + 18.0;
        if self.cfg.show_search {
            y += 52.0;
        }
        if self.cfg.show_pinned && self.query.is_empty() && !self.pinned.is_empty() {
            let cols = self.cfg.pinned_cols.clamp(4, 6);
            let rows = ((self.pinned.len().min(cols * 2) + cols - 1) / cols).max(1);
            y += 28.0 + (rows as f32) * 76.0 + 12.0;
        }
        y
    }

    fn list_bot_y(&self) -> f32 {
        let ph = self.cfg.height as f32;
        let footer = if self.cfg.show_footer { FOOTER_H } else { 14.0 };
        SHADOW_PAD as f32 + ph - footer - 6.0
    }

    fn has_web_search_row(&self) -> bool {
        !self.query.trim().is_empty()
    }

    fn total_list_rows(&self) -> usize {
        self.filtered.len() + if self.has_web_search_row() { 1 } else { 0 }
    }

    fn max_scroll(&self) -> f32 {
        if !self.cfg.show_all_apps && self.query.is_empty() {
            return 0.0;
        }
        let vp_h = (self.list_bot_y() - self.list_top_y() - 26.0).max(40.0);
        let total = (self.total_list_rows() as f32) * ROW_H + 8.0;
        (total - vp_h).max(0.0)
    }

    fn power_btn_rect(&self) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = self.cfg.width as f32;
        let ph = self.cfg.height as f32;
        D2D_RECT_F {
            left: ox + pw - 50.0,
            top: oy + ph - FOOTER_H + 10.0,
            right: ox + pw - 16.0,
            bottom: oy + ph - 10.0,
        }
    }

    fn power_action_rect(&self, idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = self.cfg.width as f32;
        let ph = self.cfg.height as f32;
        let total_w = 312.0;
        let start_x = ox + pw - 16.0 - total_w;
        let w = (total_w - 18.0) / 4.0;
        let x = start_x + (idx as f32) * (w + 6.0);
        let y = oy + ph - FOOTER_H - 42.0;
        D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + 34.0,
        }
    }

    fn ctx_item_rect(menu_rect: D2D_RECT_F, idx: usize) -> D2D_RECT_F {
        D2D_RECT_F {
            left: menu_rect.left + CTX_PAD,
            top: menu_rect.top + CTX_PAD + (idx as f32) * CTX_ROW_H,
            right: menu_rect.right - CTX_PAD,
            bottom: menu_rect.top + CTX_PAD + ((idx + 1) as f32) * CTX_ROW_H,
        }
    }

    fn pinned_unpin_rect(tr: D2D_RECT_F) -> D2D_RECT_F {
        D2D_RECT_F {
            left: tr.right - 20.0,
            top: tr.top + 3.0,
            right: tr.right - 2.0,
            bottom: tr.top + 21.0,
        }
    }

    fn app_pin_rect(rr: D2D_RECT_F) -> D2D_RECT_F {
        let cy = (rr.top + rr.bottom) * 0.5;
        D2D_RECT_F {
            left: rr.right - 66.0,
            top: cy - 14.0,
            right: rr.right - 38.0,
            bottom: cy + 14.0,
        }
    }

    fn app_menu_rect(rr: D2D_RECT_F) -> D2D_RECT_F {
        let cy = (rr.top + rr.bottom) * 0.5;
        D2D_RECT_F {
            left: rr.right - 34.0,
            top: cy - 14.0,
            right: rr.right - 6.0,
            bottom: cy + 14.0,
        }
    }

    fn rect_contains(r: D2D_RECT_F, fx: f32, fy: f32) -> bool {
        fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom
    }

    fn hit_test(&self, x: i32, y: i32) -> Option<StartHit> {
        let fx = x as f32;
        let fy = y as f32;
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = self.cfg.width as f32;

        if let Some(ctx) = &self.ctx_menu {
            for i in 0..2 {
                let r = Self::ctx_item_rect(ctx.rect, i);
                if fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom {
                    return Some(StartHit::CtxItem(i));
                }
            }
            return None;
        }

        if self.power_open {
            for i in 0..4 {
                let r = self.power_action_rect(i);
                if fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom {
                    return Some(StartHit::PowerAction(i));
                }
            }
        }

        if self.cfg.show_footer {
            let pr = self.power_btn_rect();
            if fx >= pr.left && fx <= pr.right && fy >= pr.top && fy <= pr.bottom {
                return Some(StartHit::PowerBtn);
            }
        }

        // Pinned grid
        if self.cfg.show_pinned && self.query.is_empty() && !self.pinned.is_empty() {
            let cols = self.cfg.pinned_cols.clamp(4, 6);
            let grid_top = oy + 18.0 + if self.cfg.show_search { 52.0 } else { 0.0 } + 28.0;
            let grid_w = pw - 40.0;
            let cell_w = grid_w / (cols as f32);
            let max_show = self.pinned.len().min(cols * 2);
            for i in 0..max_show {
                let r = i / cols;
                let c = i % cols;
                let left = ox + 20.0 + (c as f32) * cell_w + 3.0;
                let top = grid_top + (r as f32) * 76.0;
                let tr = D2D_RECT_F {
                    left,
                    top,
                    right: left + cell_w - 6.0,
                    bottom: top + 70.0,
                };
                if Self::rect_contains(tr, fx, fy) {
                    if Self::rect_contains(Self::pinned_unpin_rect(tr), fx, fy) {
                        return Some(StartHit::PinnedUnpin(i));
                    }
                    return Some(StartHit::Pinned(i));
                }
            }
        }

        // All apps / Search results list
        if self.cfg.show_all_apps || !self.query.is_empty() {
            let vp_top = self.list_top_y() + 26.0;
            let vp_bot = self.list_bot_y();
            if fy >= vp_top && fy <= vp_bot && fx >= ox + 18.0 && fx <= ox + pw - 22.0 {
                let rel_y = fy - vp_top + self.scroll_y;
                if rel_y >= 0.0 {
                    let idx = (rel_y / ROW_H) as usize;
                    if idx < self.filtered.len() {
                        let ry = vp_top + (idx as f32) * ROW_H - self.scroll_y;
                        let rr = D2D_RECT_F {
                            left: ox + 18.0,
                            top: ry + 2.0,
                            right: ox + pw - 26.0,
                            bottom: ry + ROW_H - 2.0,
                        };
                        if Self::rect_contains(Self::app_pin_rect(rr), fx, fy) {
                            return Some(StartHit::AppPin(idx));
                        }
                        if Self::rect_contains(Self::app_menu_rect(rr), fx, fy) {
                            return Some(StartHit::AppMenu(idx));
                        }
                        return Some(StartHit::App(idx));
                    } else if self.has_web_search_row() && idx == self.filtered.len() {
                        return Some(StartHit::WebSearch);
                    }
                }
            }
        }

        None
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        let hit = self.hit_test(x, y);
        let prev_cur = self.cursor_local;
        self.cursor_local = Some((x as f32, y as f32));
        let scfg = global_surface_cfg();
        let spec_moved = scfg.mode == SurfaceMode::LiquidGlass
            && scfg.cursor_specular
            && prev_cur
                .map(|(px, py)| (px - x as f32).abs() + (py - y as f32).abs() >= 4.0)
                .unwrap_or(true);
        if hit != self.hovered || spec_moved {
            self.hovered = hit;
            self.render();
        }
    }

    fn on_mouse_wheel(&mut self, delta: i16) {
        let max_s = self.max_scroll();
        if max_s <= 0.0 {
            return;
        }
        let step = (delta as f32 / 120.0) * 56.0;
        let next = (self.scroll_y - step).clamp(0.0, max_s);
        if (next - self.scroll_y).abs() > 0.1 {
            self.scroll_y = next;
            self.render();
        }
    }

    fn is_target_pinned(&self, name: &str, target: &str) -> bool {
        let norm = normalize_path(target);
        let name_norm = name.trim().to_lowercase();
        self.pinned.iter().any(|p| {
            normalize_path(&p.path) == norm
                || (!name_norm.is_empty() && p.name.trim().to_lowercase() == name_norm)
        })
    }

    fn toggle_pin_local_and_notify(&mut self, name: String, target: String, app_id: String) {
        let norm = normalize_path(&target);
        let name_norm = name.trim().to_lowercase();
        if let Some(pos) = self.pinned.iter().position(|p| {
            normalize_path(&p.path) == norm
                || (!name_norm.is_empty() && p.name.trim().to_lowercase() == name_norm)
        }) {
            self.pinned.remove(pos);
        } else {
            self.pinned.push(StartApp {
                id: app_id,
                name: name.clone(),
                path: target.clone(),
                args: String::new(),
            });
        }
        self.post_action(StartMenuAction::TogglePin { name, target });
    }

    fn open_context_menu_at(
        &mut self,
        x: f32,
        y: f32,
        name: String,
        target: String,
        app_id: String,
        is_pinned: bool,
    ) {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = self.cfg.width as f32;
        let ph = self.cfg.height as f32;
        let menu_h = CTX_ROW_H * 2.0 + CTX_PAD * 2.0;
        let mx = x.clamp(ox + 10.0, (ox + pw - CTX_W - 10.0).max(ox + 10.0));
        let my = y.clamp(oy + 10.0, (oy + ph - menu_h - 10.0).max(oy + 10.0));
        self.ctx_menu = Some(ContextMenuState {
            rect: D2D_RECT_F {
                left: mx,
                top: my,
                right: mx + CTX_W,
                bottom: my + menu_h,
            },
            name,
            target,
            app_id,
            is_pinned,
        });
        self.hovered = None;
    }

    fn post_action(&mut self, action: StartMenuAction) {
        self.pending_action = Some(action);
        if !self.owner_hwnd.0.is_null() {
            unsafe {
                let _ = PostMessageW(self.owner_hwnd, WM_START_MENU_ACTION, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn on_right_up(&mut self, x: i32, y: i32) {
        self.ctx_menu = None;
        self.power_open = false;

        let target_info = match self.hit_test(x, y) {
            Some(StartHit::Pinned(i)) | Some(StartHit::PinnedUnpin(i)) => {
                self.pinned.get(i).map(|app| {
                    (
                        app.name.clone(),
                        app.path.clone(),
                        app.id.clone(),
                        true,
                    )
                })
            }
            Some(StartHit::App(fi))
            | Some(StartHit::AppPin(fi))
            | Some(StartHit::AppMenu(fi)) => self
                .filtered
                .get(fi)
                .and_then(|&idx| self.all_apps.get(idx))
                .map(|app| {
                    let pinned = self.is_target_pinned(&app.name, &app.launch_target);
                    (
                        app.name.clone(),
                        app.launch_target.clone(),
                        app.id.clone(),
                        pinned,
                    )
                }),
            _ => None,
        };

        if let Some((name, target, app_id, is_pinned)) = target_info {
            self.open_context_menu_at(x as f32, y as f32, name, target, app_id, is_pinned);
        }
        self.render();
    }

    fn on_left_up(&mut self, x: i32, y: i32) {
        let Some(hit) = self.hit_test(x, y) else {
            let changed = self.power_open || self.ctx_menu.is_some();
            self.power_open = false;
            self.ctx_menu = None;
            if changed {
                self.render();
            }
            return;
        };
        match hit {
            StartHit::CtxItem(item_idx) => {
                if let Some(ctx) = self.ctx_menu.take() {
                    if item_idx == 0 {
                        self.toggle_pin_local_and_notify(ctx.name, ctx.target, ctx.app_id);
                    } else {
                        if !self
                            .cfg
                            .hidden_apps
                            .iter()
                            .any(|h| normalize_app_id(h) == ctx.app_id)
                        {
                            self.cfg.hidden_apps.push(ctx.app_id.clone());
                        }
                        self.rebuild_filter();
                        self.post_action(StartMenuAction::HideApp { id: ctx.app_id });
                    }
                    self.hovered = None;
                    self.render();
                }
            }
            StartHit::PinnedUnpin(i) => {
                if let Some(app) = self.pinned.get(i).cloned() {
                    self.toggle_pin_local_and_notify(app.name, app.path, app.id);
                    self.hovered = None;
                    self.render();
                }
            }
            StartHit::Pinned(i) => {
                if let Some(app) = self.pinned.get(i).cloned() {
                    self.hide();
                    launch_catalog_app(&app.path, &app.args);
                }
            }
            StartHit::AppPin(fi) => {
                if let Some(&idx) = self.filtered.get(fi) {
                    if let Some(app) = self.all_apps.get(idx).cloned() {
                        self.toggle_pin_local_and_notify(app.name, app.launch_target, app.id);
                        self.render();
                    }
                }
            }
            StartHit::AppMenu(fi) => {
                if let Some(&idx) = self.filtered.get(fi) {
                    if let Some(app) = self.all_apps.get(idx).cloned() {
                        let pinned = self.is_target_pinned(&app.name, &app.launch_target);
                        self.open_context_menu_at(
                            (x as f32) - CTX_W + 16.0,
                            (y as f32) + 8.0,
                            app.name,
                            app.launch_target,
                            app.id,
                            pinned,
                        );
                        self.render();
                    }
                }
            }
            StartHit::App(fi) => {
                if let Some(&idx) = self.filtered.get(fi) {
                    if let Some(app) = self.all_apps.get(idx).cloned() {
                        self.hide();
                        launch_catalog_app(&app.launch_target, "");
                    }
                }
            }
            StartHit::WebSearch => {
                let q = self.query.trim().to_string();
                if !q.is_empty() {
                    self.hide();
                    open_brave_search(&q);
                }
            }
            StartHit::PowerBtn => {
                self.ctx_menu = None;
                self.power_open = !self.power_open;
                self.render();
            }
            StartHit::PowerAction(act) => {
                self.hide();
                match act {
                    0 => launch_app("rundll32.exe", "user32.dll,LockWorkStation"),
                    1 => launch_app("rundll32.exe", "powrprof.dll,SetSuspendState 0,1,0"),
                    2 => launch_app("shutdown.exe", "/r /t 0"),
                    _ => launch_app("shutdown.exe", "/s /t 0"),
                }
            }
        }
    }

    fn on_char(&mut self, ch: u32) {
        if !self.cfg.show_search {
            return;
        }
        if ch == 8 {
            self.query.pop();
            self.rebuild_filter();
            self.render();
        } else if ch >= 32 {
            if let Some(c) = char::from_u32(ch) {
                if self.query.chars().count() < 80 {
                    self.query.push(c);
                    self.rebuild_filter();
                    self.render();
                }
            }
        }
    }

    fn on_key_down(&mut self, vk: u16) {
        if vk == VK_ESCAPE.0 {
            if self.ctx_menu.is_some() {
                self.ctx_menu = None;
                self.render();
            } else if self.power_open {
                self.power_open = false;
                self.render();
            } else if !self.query.is_empty() {
                self.query.clear();
                self.rebuild_filter();
                self.render();
            } else {
                self.hide();
            }
        } else if vk == VK_RETURN.0 {
            if let Some(&idx) = self.filtered.first() {
                if let Some(app) = self.all_apps.get(idx).cloned() {
                    self.hide();
                    launch_catalog_app(&app.launch_target, "");
                }
            } else if self.has_web_search_row() {
                let q = self.query.trim().to_string();
                self.hide();
                open_brave_search(&q);
            }
        }
    }

    fn get_bitmap_lazy(
        rt: &ID2D1DCRenderTarget,
        bitmap_cache: &mut HashMap<String, ID2D1Bitmap>,
        icon_cache: &mut IconCache,
        path: &str,
        budget: &mut usize,
        pending: &mut bool,
    ) -> Option<ID2D1Bitmap> {
        if let Some(b) = bitmap_cache.get(path) {
            return Some(b.clone());
        }
        if !icon_cache.is_cached(path) {
            if *budget == 0 {
                *pending = true;
                return None;
            }
            *budget -= 1;
        }
        let icon = icon_cache.get_or_load(path, path, None)?;
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let size = D2D_SIZE_U {
            width: icon.width,
            height: icon.height,
        };
        let bmp = unsafe {
            rt.CreateBitmap(
                size,
                Some(icon.bgra.as_ptr() as *const _),
                icon.width * 4,
                &props,
            )
            .ok()?
        };
        bitmap_cache.insert(path.to_string(), bmp.clone());
        Some(bmp)
    }

    fn render(&mut self) {
        let pw_i = self.cfg.width.clamp(440, 720);
        let ph_i = self.cfg.height.clamp(440, 760);
        let win_w = pw_i + SHADOW_PAD * 2;
        let win_h = ph_i + SHADOW_PAD * 2;

        let list_top = self.list_top_y();
        let list_bot = self.list_bot_y();
        let max_s = self.max_scroll();
        let has_web_search = self.has_web_search_row();
        let total_rows = self.total_list_rows();
        let pinned_paths: HashSet<String> = self
            .pinned
            .iter()
            .map(|p| normalize_path(&p.path))
            .collect();
        let pinned_names: HashSet<String> = self
            .pinned
            .iter()
            .map(|p| p.name.trim().to_lowercase())
            .collect();
        let power_r = self.power_btn_rect();
        let power_acts = [
            self.power_action_rect(0),
            self.power_action_rect(1),
            self.power_action_rect(2),
            self.power_action_rect(3),
        ];

        let need_new = self
            .surface
            .as_ref()
            .map(|s| s.width != win_w || s.height != win_h)
            .unwrap_or(true);
        if need_new {
            self.surface = LayeredSurface::new(win_w, win_h).ok();
        }
        let Some(surf) = self.surface.as_mut() else {
            return;
        };
        surf.clear_transparent();
        if surf.bind(&self.rt).is_err() {
            return;
        }

        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = pw_i as f32;
        let ph = ph_i as f32;
        let radius = 22.0;

        let (ar, ag, ab) = self.accent.rgb();
        let accent_is_light = (0.299 * ar + 0.587 * ag + 0.114 * ab) > 0.62;
        let mut icon_budget: usize = 6;
        let mut pending_icons = false;

        unsafe {
            let rt = &self.rt;
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            // 1-3. Unified surface (Classic / Frosted / LiquidGlass)
            draw_surface(
                rt,
                None,
                &SurfaceSpec {
                    rect: D2D_RECT_F {
                        left: ox + 0.5,
                        top: oy + 0.5,
                        right: ox + pw - 0.5,
                        bottom: oy + ph - 0.5,
                    },
                    radius,
                    screen_rect: RECT {
                        left: self.pos_x + ox.round() as i32,
                        top: self.pos_y + oy.round() as i32,
                        right: self.pos_x + (ox + pw).round() as i32,
                        bottom: self.pos_y + (oy + ph).round() as i32,
                    },
                    monitor_rect: primary_monitor_rect(),
                    bg_style: self.cfg.bg_style,
                    bg_style_end: self.cfg.bg_style_end,
                    opacity: (self.cfg.bg_opacity.max(0.80) + 0.06).min(0.97),
                    accent_rgb: (ar, ag, ab),
                    cursor_local: self.cursor_local,
                    flush_top: false,
                    draw_shadow: true,
                },
                None,
            );

            let white_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.96,
                    g: 0.97,
                    b: 1.0,
                    a: 0.96,
                },
                None,
            );
            let muted_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.66,
                    g: 0.71,
                    b: 0.79,
                    a: 0.88,
                },
                None,
            );
            let card_bg = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.07,
                },
                None,
            );
            let hover_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.13,
                },
                None,
            );
            let div_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.10,
                },
                None,
            );
            let accent_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: ar,
                    g: ag,
                    b: ab,
                    a: 0.95,
                },
                None,
            );
            let dark_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.06,
                    g: 0.07,
                    b: 0.09,
                    a: 0.98,
                },
                None,
            );

            let mut cur_y = oy + 18.0;

            // 4. Search Bar
            if self.cfg.show_search {
                let sr = D2D_RECT_F {
                    left: ox + 20.0,
                    top: cur_y,
                    right: ox + pw - 20.0,
                    bottom: cur_y + 40.0,
                };
                if let Ok(cb) = &card_bg {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: sr,
                            radiusX: 20.0,
                            radiusY: 20.0,
                        },
                        cb,
                    );
                }
                if let Ok(db) = &div_b {
                    rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: sr,
                            radiusX: 20.0,
                            radiusY: 20.0,
                        },
                        db,
                        1.0,
                        None,
                    );
                }
                // Magnifying glass vector icon
                if let Ok(ab) = &accent_b {
                    let gx = sr.left + 20.0;
                    let gy = (sr.top + sr.bottom) * 0.5 - 1.0;
                    rt.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: gx, y: gy },
                            radiusX: 5.5,
                            radiusY: 5.5,
                        },
                        ab,
                        1.7,
                        None,
                    );
                    rt.DrawLine(
                        D2D_POINT_2F { x: gx + 4.0, y: gy + 4.0 },
                        D2D_POINT_2F { x: gx + 8.0, y: gy + 8.0 },
                        ab,
                        1.7,
                        None,
                    );
                }
                let search_text = if self.query.is_empty() {
                    "Cerca app o sul web con Brave...".to_string()
                } else {
                    format!("{}│", self.query)
                };
                let tb = if self.query.is_empty() { &muted_b } else { &white_b };
                if let Ok(b) = tb {
                    let sw: Vec<u16> = OsStr::new(&search_text).encode_wide().collect();
                    rt.DrawText(
                        &sw,
                        &self.search_fmt,
                        &D2D_RECT_F {
                            left: sr.left + 38.0,
                            top: sr.top,
                            right: sr.right - 16.0,
                            bottom: sr.bottom,
                        },
                        b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                cur_y += 52.0;
            }

            // 5. Pinned Apps Grid
            if self.cfg.show_pinned && self.query.is_empty() && !self.pinned.is_empty() {
                if let Ok(mb) = &muted_b {
                    let pw_lbl: Vec<u16> = OsStr::new("Preferiti").encode_wide().collect();
                    rt.DrawText(
                        &pw_lbl,
                        &self.section_fmt,
                        &D2D_RECT_F {
                            left: ox + 24.0,
                            top: cur_y,
                            right: ox + pw - 24.0,
                            bottom: cur_y + 22.0,
                        },
                        mb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                cur_y += 28.0;
                let cols = self.cfg.pinned_cols.clamp(4, 6);
                let grid_w = pw - 40.0;
                let cell_w = grid_w / (cols as f32);
                let max_show = self.pinned.len().min(cols * 2);
                for i in 0..max_show {
                    let r = i / cols;
                    let c = i % cols;
                    let left = ox + 20.0 + (c as f32) * cell_w + 3.0;
                    let top = cur_y + (r as f32) * 76.0;
                    let tr = D2D_RECT_F {
                        left,
                        top,
                        right: left + cell_w - 6.0,
                        bottom: top + 70.0,
                    };
                    let tile_hovered = self.hovered == Some(StartHit::Pinned(i))
                        || self.hovered == Some(StartHit::PinnedUnpin(i));
                    if tile_hovered {
                        if let Ok(hb) = &hover_b {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: tr,
                                    radiusX: 12.0,
                                    radiusY: 12.0,
                                },
                                hb,
                            );
                        }
                    }
                    let app = &self.pinned[i];
                    let icx = (tr.left + tr.right) * 0.5;
                    let icy = tr.top + 25.0;
                    let dst = D2D_RECT_F {
                        left: icx - 16.0,
                        top: icy - 16.0,
                        right: icx + 16.0,
                        bottom: icy + 16.0,
                    };
                    if let Some(bmp) = Self::get_bitmap_lazy(
                        rt,
                        &mut self.bitmap_cache,
                        &mut self.icon_cache,
                        &app.path,
                        &mut icon_budget,
                        &mut pending_icons,
                    ) {
                        rt.DrawBitmap(
                            &bmp,
                            Some(&dst),
                            1.0,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                    if let Ok(wb) = &white_b {
                        let nw: Vec<u16> = OsStr::new(&app.name).encode_wide().collect();
                        rt.DrawText(
                            &nw,
                            &self.tile_fmt,
                            &D2D_RECT_F {
                                left: tr.left + 2.0,
                                top: tr.top + 46.0,
                                right: tr.right - 2.0,
                                bottom: tr.bottom - 2.0,
                            },
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    // Unpin `×` badge on tile hover for 1-click removal from Preferiti
                    if tile_hovered {
                        let ur = Self::pinned_unpin_rect(tr);
                        let ucx = (ur.left + ur.right) * 0.5;
                        let ucy = (ur.top + ur.bottom) * 0.5;
                        let bg_a = if self.hovered == Some(StartHit::PinnedUnpin(i)) {
                            0.36
                        } else {
                            0.18
                        };
                        if let Ok(ub) = rt.CreateSolidColorBrush(
                            &D2D1_COLOR_F {
                                r: 1.0,
                                g: 1.0,
                                b: 1.0,
                                a: bg_a,
                            },
                            None,
                        ) {
                            rt.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: D2D_POINT_2F { x: ucx, y: ucy },
                                    radiusX: 8.5,
                                    radiusY: 8.5,
                                },
                                &ub,
                            );
                        }
                        if let Ok(wb) = &white_b {
                            let d = 3.2;
                            rt.DrawLine(
                                D2D_POINT_2F { x: ucx - d, y: ucy - d },
                                D2D_POINT_2F { x: ucx + d, y: ucy + d },
                                wb,
                                1.3,
                                None,
                            );
                            rt.DrawLine(
                                D2D_POINT_2F { x: ucx + d, y: ucy - d },
                                D2D_POINT_2F { x: ucx - d, y: ucy + d },
                                wb,
                                1.3,
                                None,
                            );
                        }
                    }
                }
            }

            // 6. All Apps / Search Results Scrollable List
            if self.cfg.show_all_apps || !self.query.is_empty() {
                let hdr = if self.query.is_empty() {
                    "Tutte le app"
                } else {
                    "Risultati"
                };
                if let Ok(mb) = &muted_b {
                    let hw: Vec<u16> = OsStr::new(hdr).encode_wide().collect();
                    rt.DrawText(
                        &hw,
                        &self.section_fmt,
                        &D2D_RECT_F {
                            left: ox + 24.0,
                            top: list_top,
                            right: ox + pw - 24.0,
                            bottom: list_top + 22.0,
                        },
                        mb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                let vp_top = list_top + 26.0;
                rt.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: ox + 16.0,
                        top: vp_top,
                        right: ox + pw - 16.0,
                        bottom: list_bot.max(vp_top),
                    },
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );

                if self.all_apps.is_empty() && !self.catalog.is_loaded() {
                    if let Ok(mb) = &muted_b {
                        let loading_w: Vec<u16> =
                            OsStr::new("Caricamento app...").encode_wide().collect();
                        rt.DrawText(
                            &loading_w,
                            &self.row_fmt,
                            &D2D_RECT_F {
                                left: ox + 24.0,
                                top: vp_top + 6.0,
                                right: ox + pw - 24.0,
                                bottom: vp_top + 38.0,
                            },
                            mb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                let first_vis = (self.scroll_y / ROW_H).floor().max(0.0) as usize;
                let max_vis = (((list_bot - vp_top) / ROW_H).ceil() as usize + 2)
                    .min(total_rows.saturating_sub(first_vis));

                for offset in 0..max_vis {
                    let fi = first_vis + offset;
                    let ry = vp_top + (fi as f32) * ROW_H - self.scroll_y;
                    let rr = D2D_RECT_F {
                        left: ox + 18.0,
                        top: ry + 2.0,
                        right: ox + pw - 26.0,
                        bottom: ry + ROW_H - 2.0,
                    };

                    if fi == self.filtered.len() && has_web_search {
                        let is_primary = self.filtered.is_empty();
                        if self.hovered == Some(StartHit::WebSearch) || is_primary {
                            if let Ok(hb) = &hover_b {
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: rr,
                                        radiusX: 10.0,
                                        radiusY: 10.0,
                                    },
                                    hb,
                                );
                            }
                        }
                        let icx = rr.left + 20.0;
                        let icy = (rr.top + rr.bottom) * 0.5;
                        let dst = D2D_RECT_F {
                            left: icx - 12.0,
                            top: icy - 12.0,
                            right: icx + 12.0,
                            bottom: icy + 12.0,
                        };
                        let brave_bmp = self.brave_exe_path.as_deref().and_then(|s| {
                            Self::get_bitmap_lazy(
                                rt,
                                &mut self.bitmap_cache,
                                &mut self.icon_cache,
                                s,
                                &mut icon_budget,
                                &mut pending_icons,
                            )
                        });
                        if let Some(bmp) = brave_bmp {
                            rt.DrawBitmap(
                                &bmp,
                                Some(&dst),
                                1.0,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                        } else if let Ok(ab) = &accent_b {
                            rt.DrawEllipse(
                                &D2D1_ELLIPSE {
                                    point: D2D_POINT_2F { x: icx - 1.0, y: icy - 1.0 },
                                    radiusX: 5.5,
                                    radiusY: 5.5,
                                },
                                ab,
                                1.7,
                                None,
                            );
                            rt.DrawLine(
                                D2D_POINT_2F { x: icx + 3.0, y: icy + 3.0 },
                                D2D_POINT_2F { x: icx + 7.5, y: icy + 7.5 },
                                ab,
                                1.7,
                                None,
                            );
                        }
                        if let Ok(wb) = &white_b {
                            let label = if is_primary {
                                format!("Cerca \"{}\" su Brave  ↵", self.query.trim())
                            } else {
                                format!("Cerca \"{}\" su Brave", self.query.trim())
                            };
                            let nw: Vec<u16> = OsStr::new(&label).encode_wide().collect();
                            rt.DrawText(
                                &nw,
                                &self.row_fmt,
                                &D2D_RECT_F {
                                    left: rr.left + 42.0,
                                    top: rr.top,
                                    right: rr.right - 10.0,
                                    bottom: rr.bottom,
                                },
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        continue;
                    }

                    let Some(&app_idx) = self.filtered.get(fi) else {
                        break;
                    };
                    let app = &self.all_apps[app_idx];
                    let row_hovered = matches!(
                        self.hovered,
                        Some(StartHit::App(h))
                            | Some(StartHit::AppPin(h))
                            | Some(StartHit::AppMenu(h))
                            if h == fi
                    );
                    let is_pinned = pinned_paths.contains(&normalize_path(&app.launch_target))
                        || pinned_names.contains(&app.name_lower);

                    if row_hovered {
                        if let Ok(hb) = &hover_b {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: rr,
                                    radiusX: 10.0,
                                    radiusY: 10.0,
                                },
                                hb,
                            );
                        }
                    }
                    let icx = rr.left + 20.0;
                    let icy = (rr.top + rr.bottom) * 0.5;
                    let dst = D2D_RECT_F {
                        left: icx - 12.0,
                        top: icy - 12.0,
                        right: icx + 12.0,
                        bottom: icy + 12.0,
                    };
                    if let Some(bmp) = Self::get_bitmap_lazy(
                        rt,
                        &mut self.bitmap_cache,
                        &mut self.icon_cache,
                        &app.launch_target,
                        &mut icon_budget,
                        &mut pending_icons,
                    ) {
                        rt.DrawBitmap(
                            &bmp,
                            Some(&dst),
                            1.0,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    } else if let Ok(cb) = &card_bg {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: dst,
                                radiusX: 6.0,
                                radiusY: 6.0,
                            },
                            cb,
                        );
                    }
                    let text_right = if row_hovered || is_pinned {
                        rr.right - 72.0
                    } else {
                        rr.right - 10.0
                    };
                    if let Ok(wb) = &white_b {
                        let nw: Vec<u16> = OsStr::new(&app.name).encode_wide().collect();
                        rt.DrawText(
                            &nw,
                            &self.row_fmt,
                            &D2D_RECT_F {
                                left: rr.left + 42.0,
                                top: rr.top,
                                right: text_right,
                                bottom: rr.bottom,
                            },
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    // Inline 1-click Star (Preferiti) button — always shown when pinned, shown on hover for all apps
                    if is_pinned || row_hovered {
                        let pin_r = Self::app_pin_rect(rr);
                        if self.hovered == Some(StartHit::AppPin(fi)) {
                            if let Ok(hb) = &hover_b {
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: pin_r,
                                        radiusX: 8.0,
                                        radiusY: 8.0,
                                    },
                                    hb,
                                );
                            }
                        }
                        let star = if is_pinned { "★" } else { "☆" };
                        let star_b = if is_pinned { &accent_b } else { &muted_b };
                        if let Ok(sb) = star_b {
                            let sw: Vec<u16> = OsStr::new(star).encode_wide().collect();
                            rt.DrawText(
                                &sw,
                                &self.btn_fmt,
                                &pin_r,
                                sb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }

                    // Inline `⋯` menu button on row hover (pin + hide without guessing right-click)
                    if row_hovered {
                        let menu_r = Self::app_menu_rect(rr);
                        if self.hovered == Some(StartHit::AppMenu(fi)) {
                            if let Ok(hb) = &hover_b {
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: menu_r,
                                        radiusX: 8.0,
                                        radiusY: 8.0,
                                    },
                                    hb,
                                );
                            }
                        }
                        if let Ok(mb) = &muted_b {
                            let mcx = (menu_r.left + menu_r.right) * 0.5;
                            let mcy = (menu_r.top + menu_r.bottom) * 0.5;
                            for dx in [-4.5_f32, 0.0, 4.5] {
                                rt.FillEllipse(
                                    &D2D1_ELLIPSE {
                                        point: D2D_POINT_2F {
                                            x: mcx + dx,
                                            y: mcy,
                                        },
                                        radiusX: 1.4,
                                        radiusY: 1.4,
                                    },
                                    mb,
                                );
                            }
                        }
                    }
                }

                rt.PopAxisAlignedClip();

                // Thin scrollbar
                if max_s > 0.0 {
                    let vp_h = (list_bot - vp_top).max(40.0);
                    let total_h = (total_rows as f32) * ROW_H + 8.0;
                    let thumb_h = (vp_h * (vp_h / total_h)).clamp(28.0, vp_h);
                    let thumb_y = vp_top + (vp_h - thumb_h) * (self.scroll_y / max_s);
                    if let Ok(sb) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 0.22,
                        },
                        None,
                    ) {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: ox + pw - 13.0,
                                    top: thumb_y,
                                    right: ox + pw - 9.0,
                                    bottom: thumb_y + thumb_h,
                                },
                                radiusX: 2.0,
                                radiusY: 2.0,
                            },
                            &sb,
                        );
                    }
                }
            }

            // 7. Footer (User avatar + name + Power button)
            if self.cfg.show_footer {
                let fy = oy + ph - FOOTER_H;
                if let Ok(db) = &div_b {
                    rt.DrawLine(
                        D2D_POINT_2F { x: ox + 16.0, y: fy },
                        D2D_POINT_2F { x: ox + pw - 16.0, y: fy },
                        db,
                        1.0,
                        None,
                    );
                }
                // Avatar circle
                let acx = ox + 36.0;
                let acy = fy + FOOTER_H * 0.5;
                if let Ok(ab) = &accent_b {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: acx, y: acy },
                            radiusX: 14.0,
                            radiusY: 14.0,
                        },
                        ab,
                    );
                }
                let initial = self
                    .username
                    .chars()
                    .next()
                    .unwrap_or('U')
                    .to_uppercase()
                    .to_string();
                let init_b = if accent_is_light { &dark_b } else { &white_b };
                if let Ok(ib) = init_b {
                    let iw: Vec<u16> = OsStr::new(&initial).encode_wide().collect();
                    rt.DrawText(
                        &iw,
                        &self.btn_fmt,
                        &D2D_RECT_F {
                            left: acx - 14.0,
                            top: acy - 14.0,
                            right: acx + 14.0,
                            bottom: acy + 14.0,
                        },
                        ib,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                if let Ok(wb) = &white_b {
                    let uw: Vec<u16> = OsStr::new(&self.username).encode_wide().collect();
                    rt.DrawText(
                        &uw,
                        &self.user_fmt,
                        &D2D_RECT_F {
                            left: ox + 58.0,
                            top: fy,
                            right: ox + pw - 70.0,
                            bottom: oy + ph,
                        },
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                // Power button `⏻`
                if self.hovered == Some(StartHit::PowerBtn) || self.power_open {
                    if let Ok(hb) = &hover_b {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: power_r,
                                radiusX: 12.0,
                                radiusY: 12.0,
                            },
                            hb,
                        );
                    }
                }
                if let Ok(wb) = &white_b {
                    let pcx = (power_r.left + power_r.right) * 0.5;
                    let pcy = (power_r.top + power_r.bottom) * 0.5;
                    rt.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: pcx, y: pcy + 1.0 },
                            radiusX: 6.2,
                            radiusY: 6.2,
                        },
                        wb,
                        1.6,
                        None,
                    );
                    rt.DrawLine(
                        D2D_POINT_2F { x: pcx, y: pcy - 7.5 },
                        D2D_POINT_2F { x: pcx, y: pcy - 0.5 },
                        wb,
                        1.8,
                        None,
                    );
                }
            }

            // 8. Inline Power Actions Popover (Blocca | Sospendi | Riavvia | Spegni)
            if self.power_open {
                let labels = ["Blocca", "Sospendi", "Riavvia", "Spegni"];
                let bg_r = D2D_RECT_F {
                    left: power_acts[0].left - 6.0,
                    top: power_acts[0].top - 6.0,
                    right: power_acts[3].right + 6.0,
                    bottom: power_acts[3].bottom + 6.0,
                };
                if let Ok(pb) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.08,
                        g: 0.09,
                        b: 0.12,
                        a: 0.96,
                    },
                    None,
                ) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: bg_r,
                            radiusX: 14.0,
                            radiusY: 14.0,
                        },
                        &pb,
                    );
                }
                if let Ok(db) = &div_b {
                    rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: bg_r,
                            radiusX: 14.0,
                            radiusY: 14.0,
                        },
                        db,
                        1.0,
                        None,
                    );
                }
                for (i, lbl) in labels.iter().enumerate() {
                    let r = power_acts[i];
                    let is_h = self.hovered == Some(StartHit::PowerAction(i));
                    if is_h {
                        if i == 3 {
                            if let Ok(rb) = rt.CreateSolidColorBrush(
                                &D2D1_COLOR_F {
                                    r: 0.85,
                                    g: 0.22,
                                    b: 0.26,
                                    a: 0.90,
                                },
                                None,
                            ) {
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: r,
                                        radiusX: 10.0,
                                        radiusY: 10.0,
                                    },
                                    &rb,
                                );
                            }
                        } else if let Ok(hb) = &hover_b {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: r,
                                    radiusX: 10.0,
                                    radiusY: 10.0,
                                },
                                hb,
                            );
                        }
                    }
                    if let Ok(wb) = &white_b {
                        let lw: Vec<u16> = OsStr::new(lbl).encode_wide().collect();
                        rt.DrawText(
                            &lw,
                            &self.btn_fmt,
                            &r,
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
            }

            // 9. Right-click App Context Menu (Pin/Unpin + Hide from Start)
            if let Some(ctx) = &self.ctx_menu {
                if let Ok(sh) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 0.36,
                    },
                    None,
                ) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: ctx.rect.left - 3.0,
                                top: ctx.rect.top - 1.0,
                                right: ctx.rect.right + 3.0,
                                bottom: ctx.rect.bottom + 5.0,
                            },
                            radiusX: 14.0,
                            radiusY: 14.0,
                        },
                        &sh,
                    );
                }
                if let Ok(pb) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.09,
                        g: 0.10,
                        b: 0.14,
                        a: 0.97,
                    },
                    None,
                ) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: ctx.rect,
                            radiusX: 12.0,
                            radiusY: 12.0,
                        },
                        &pb,
                    );
                }
                if let Ok(db) = &div_b {
                    rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: ctx.rect,
                            radiusX: 12.0,
                            radiusY: 12.0,
                        },
                        db,
                        1.0,
                        None,
                    );
                }

                let pin_lbl = if ctx.is_pinned {
                    "Rimuovi dai Preferiti"
                } else {
                    "Aggiungi ai Preferiti"
                };
                let items = [pin_lbl, "Nascondi dallo Start"];
                for (i, lbl) in items.iter().enumerate() {
                    let r = Self::ctx_item_rect(ctx.rect, i);
                    if self.hovered == Some(StartHit::CtxItem(i)) {
                        if let Ok(hb) = &hover_b {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: r,
                                    radiusX: 8.0,
                                    radiusY: 8.0,
                                },
                                hb,
                            );
                        }
                    }
                    if let Ok(wb) = &white_b {
                        let lw: Vec<u16> = OsStr::new(lbl).encode_wide().collect();
                        rt.DrawText(
                            &lw,
                            &self.ctx_fmt,
                            &D2D_RECT_F {
                                left: r.left + 12.0,
                                top: r.top,
                                right: r.right - 10.0,
                                bottom: r.bottom,
                            },
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
            }

            let _ = rt.EndDraw(None, None);
        }

        surf.present(self.hwnd, self.pos_x, self.pos_y);

        if pending_icons {
            if !self.lazy_timer_running {
                self.lazy_timer_running = true;
                unsafe {
                    SetTimer(self.hwnd, TIMER_LAZY_ICONS, 16, None);
                }
            }
        } else {
            self.stop_lazy_timer();
        }
    }
}

fn find_brave_exe() -> Option<PathBuf> {
    let mut candidates = vec![
        PathBuf::from(r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe"),
        PathBuf::from(r"C:\Program Files (x86)\BraveSoftware\Brave-Browser\Application\brave.exe"),
    ];
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        candidates.push(
            Path::new(&local).join(r"BraveSoftware\Brave-Browser\Application\brave.exe"),
        );
    }
    candidates.into_iter().find(|p| p.exists())
}

fn build_brave_search_url(query: &str) -> String {
    let trimmed = query.trim();
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        trimmed.to_string()
    } else {
        format!("https://search.brave.com/search?q={}", url_encode(trimmed))
    }
}

fn open_brave_search(query: &str) {
    let url = build_brave_search_url(query);
    if let Some(brave) = find_brave_exe() {
        launch_app(&brave.to_string_lossy(), &url);
    } else {
        launch_app(&url, "");
    }
}

pub fn open_native_windows_start() {
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_LWIN,
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_LWIN,
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        },
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

unsafe extern "system" fn start_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut StartMenuWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let sm = &mut *ptr;

    match msg {
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                sm.hide();
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_LAZY_ICONS && sm.visible {
                sm.render();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            sm.on_mouse_move(x, y);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            sm.on_mouse_wheel(delta);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            sm.on_left_up(x, y);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            sm.on_right_up(x, y);
            LRESULT(0)
        }
        WM_CHAR => {
            sm.on_char(wparam.0 as u32);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            sm.on_key_down(wparam.0 as u16);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brave_search_url_encodes_query_and_preserves_direct_urls() {
        assert_eq!(
            build_brave_search_url("meteo roma oggi"),
            "https://search.brave.com/search?q=meteo%20roma%20oggi"
        );
        assert_eq!(
            build_brave_search_url("https://github.com/rust-lang/rust"),
            "https://github.com/rust-lang/rust"
        );
    }
}
