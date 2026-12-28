//! Standalone Pill Task Manager window (Win32 + Direct2D + DirectWrite).
//!
//! Performance architecture (< 0.5%–1% CPU at 2s idle):
//! - Strictly event-driven redraws (zero redraw on mouse move unless hover/chart-sample changes).
//! - Pre-rendered `chrome_backdrop` DIB surface copied via fast memcpy (0.12 ms) instead of
//!   re-running software Direct2D `PushLayer` / Liquid Glass blur on every tick.
//! - Pre-allocated `TaskMgrBrushes` solid brush palette (zero per-frame brush creation).
//! - Tab-scoped telemetry: GPU/Net only sampled on `Prestazioni`, TCP/UDP tables only on `Rete & Porte`.

mod model;
mod render;

use crate::core::config::{AccentColor, BackgroundStyle, DockConfig};
use crate::core::icons::extract_small_icon_fast;
use crate::core::layered::{create_shared_dc_rt, trim_working_set, LayeredSurface};
use crate::core::win_utils::{
    apply_resize_cursor, apply_resize_drag, hit_test_resize_edges, is_alt_pressed,
    monitor_rect_for_point, primary_monitor_rect,
};
use crate::system::taskmgr_engine::{
    copy_text_to_clipboard, is_process_elevated, open_file_location, restart_self_as_admin,
    set_process_priority, terminate_process, CollectorMode, ProcessPriority, RefreshRate,
    TaskMgrEngine, TaskMgrSnapshot, HISTORY_LEN,
};
use crate::system::taskmgr_extras::{
    launch_agy_process_info, query_file_locks, set_eco_mode, set_process_suspended,
    terminate_process_tree, AgyProcessContext, FileLockOwner,
};
use crate::system::wallpaper_accent::WallpaperAccentWatcher;
use crate::ui::chrome::set_global_surface_cfg;
use model::{build_process_rows, filter_ports, ProcessRow, SortCol};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
    D2D1_FACTORY_TYPE_SINGLE_THREADED,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_DELETE,
    VK_DOWN, VK_ESCAPE, VK_UP,
};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, FindWindowW, GetCursorPos, GetWindowLongPtrW, IsIconic,
    KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, ShowWindow, CREATESTRUCTW, GWLP_USERDATA, IDC_ARROW, MINMAXINFO,
    SIZE_MINIMIZED, SWP_NOMOVE, SWP_NOSIZE, SW_MINIMIZE, SW_SHOW, WINDOWPOS, WM_APP, WM_CHAR,
    WM_CLOSE, WM_DESTROY, WM_DROPFILES, WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_RBUTTONUP, WM_SETCURSOR, WM_SIZE, WM_TIMER,
    WM_WINDOWPOSCHANGED, WM_WINDOWPOSCHANGING, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_LAYERED,
    WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP,
};

pub const TASKMGR_CLASS_NAME: windows::core::PCWSTR = w!("PillDockTaskMgrClass");
const WM_TASKMGR_SNAPSHOT: u32 = WM_APP + 1;
const WM_TASKMGR_LOCKS_READY: u32 = WM_APP + 2;
pub const WM_TASKMGR_RELOAD_THEME: u32 = WM_APP + 3;
const TIMER_LAZY_ICONS: usize = 1;
const TIMER_TOAST_CLEAR: usize = 2;
const TIMER_SAVE_BOUNDS: usize = 3;

/// Notifies an open standalone `pill-taskmgr.exe` window to reload theme/surface/accent live.
pub fn notify_taskmgr_theme_changed() {
    unsafe {
        if let Ok(hwnd) = FindWindowW(TASKMGR_CLASS_NAME, None) {
            if !hwnd.0.is_null() {
                let _ = PostMessageW(hwnd, WM_TASKMGR_RELOAD_THEME, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub(super) const SHADOW_PAD: i32 = 16;
pub(super) const COL_HDR_H: f32 = 30.0;
pub(super) const FOOTER_H: f32 = 40.0;
pub(super) const MIN_W: i32 = 720;
pub(super) const MIN_H: i32 = 460;
pub(super) const CTX_W: f32 = 244.0;
pub(super) const CTX_ROW_H: f32 = 30.0;
pub(super) const CTX_PAD: f32 = 6.0;
const RESIZE_GRAB: f32 = 8.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TaskMgrTab {
    Processes,
    Performance,
    NetPorts,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TaskMgrHit {
    Tab(TaskMgrTab),
    GroupToggle,
    WinMin,
    WinMax,
    WinClose,
    ColHeader(SortCol),
    ProcessRow(usize),
    ProcessChevron(usize),
    PortKill(usize),
    DrawerClose,
    DrawerEco,
    DrawerSuspend,
    DrawerOpenFolder,
    DrawerEndTask,
    DrawerEndTree,
    DrawerAskAgy,
    DrawerPriority(ProcessPriority),
    Rate(RefreshRate),
    AdminBtn,
    CtxEndTask,
    CtxEndTree,
    CtxEcoToggle,
    CtxSuspendToggle,
    CtxOpenFolder,
    CtxCopyPid,
    CtxCopyPath,
    CtxPriority(ProcessPriority),
    LockClose,
    LockRecheck,
    LockKill(usize),
}

#[derive(Clone)]
pub(super) struct ContextMenu {
    pub(super) rect: D2D_RECT_F,
    pub(super) pid: u32,
    pub(super) member_pids: Vec<u32>,
    pub(super) name: String,
    pub(super) exe_path: String,
    pub(super) is_group: bool,
}

#[derive(Clone)]
pub(super) struct FileLockModal {
    pub(super) file_path: String,
    pub(super) file_name: String,
    pub(super) loading: bool,
    pub(super) error: Option<String>,
    pub(super) owners: Vec<FileLockOwner>,
}

/// Persistent cached Direct2D solid brushes — created ONCE to eliminate per-frame COM churn.
pub(super) struct TaskMgrBrushes {
    pub(super) text: ID2D1SolidColorBrush,
    pub(super) muted: ID2D1SolidColorBrush,
    pub(super) dim: ID2D1SolidColorBrush,
    pub(super) div: ID2D1SolidColorBrush,
    pub(super) card: ID2D1SolidColorBrush,
    pub(super) drawer_bg: ID2D1SolidColorBrush,
    pub(super) hover: ID2D1SolidColorBrush,
    pub(super) accent: ID2D1SolidColorBrush,
    pub(super) accent_soft: ID2D1SolidColorBrush,
    pub(super) on_accent: ID2D1SolidColorBrush,
    pub(super) danger: ID2D1SolidColorBrush,
    pub(super) danger_soft: ID2D1SolidColorBrush,
    pub(super) warn: ID2D1SolidColorBrush,
    pub(super) warn_soft: ID2D1SolidColorBrush,
    pub(super) eco: ID2D1SolidColorBrush,
    pub(super) eco_soft: ID2D1SolidColorBrush,
    pub(super) scroll_thumb: ID2D1SolidColorBrush,
    pub(super) popup_bg: ID2D1SolidColorBrush,
    pub(super) popup_shadow: ID2D1SolidColorBrush,
    pub(super) modal_scrim: ID2D1SolidColorBrush,
}

impl TaskMgrBrushes {
    unsafe fn create(
        rt: &ID2D1DCRenderTarget,
        ar: f32,
        ag: f32,
        ab: f32,
    ) -> windows::core::Result<Self> {
        let mk = |r, g, b, a| rt.CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a }, None);
        let accent_is_light = (0.299 * ar + 0.587 * ag + 0.114 * ab) > 0.62;
        let (or, og, ob) = if accent_is_light {
            (0.08, 0.10, 0.14)
        } else {
            (0.98, 0.99, 1.0)
        };
        Ok(Self {
            text: mk(0.96, 0.97, 1.0, 0.96)?,
            muted: mk(0.72, 0.76, 0.84, 0.86)?,
            dim: mk(0.56, 0.61, 0.70, 0.74)?,
            div: mk(1.0, 1.0, 1.0, 0.09)?,
            card: mk(0.03, 0.04, 0.07, 0.34)?,
            drawer_bg: mk(0.05, 0.06, 0.10, 0.72)?,
            hover: mk(1.0, 1.0, 1.0, 0.10)?,
            accent: mk(ar, ag, ab, 0.94)?,
            accent_soft: mk(ar, ag, ab, 0.22)?,
            on_accent: mk(or, og, ob, 0.98)?,
            danger: mk(0.95, 0.36, 0.39, 0.96)?,
            danger_soft: mk(0.90, 0.24, 0.28, 0.24)?,
            warn: mk(0.97, 0.74, 0.30, 0.96)?,
            warn_soft: mk(0.95, 0.68, 0.22, 0.20)?,
            eco: mk(0.36, 0.86, 0.56, 0.96)?,
            eco_soft: mk(0.24, 0.78, 0.48, 0.20)?,
            scroll_thumb: mk(1.0, 1.0, 1.0, 0.28)?,
            popup_bg: mk(0.08, 0.09, 0.13, 0.97)?,
            popup_shadow: mk(0.0, 0.0, 0.0, 0.44)?,
            modal_scrim: mk(0.01, 0.02, 0.04, 0.56)?,
        })
    }
}

#[derive(Default)]
pub(super) struct HitRects {
    pub(super) tab_proc: D2D_RECT_F,
    pub(super) tab_perf: D2D_RECT_F,
    pub(super) tab_ports: D2D_RECT_F,
    pub(super) group_btn: D2D_RECT_F,
    pub(super) search_box: D2D_RECT_F,
    pub(super) win_min: D2D_RECT_F,
    pub(super) win_max: D2D_RECT_F,
    pub(super) win_close: D2D_RECT_F,
    pub(super) col_name: D2D_RECT_F,
    pub(super) col_pid: D2D_RECT_F,
    pub(super) col_cpu: D2D_RECT_F,
    pub(super) col_ram: D2D_RECT_F,
    pub(super) list_viewport: D2D_RECT_F,
    pub(super) scroll_track: D2D_RECT_F,
    pub(super) scroll_thumb: D2D_RECT_F,
    pub(super) rate_btns: [(RefreshRate, D2D_RECT_F); 4],
    pub(super) admin_btn: D2D_RECT_F,
    // Performance plot rects (CPU, RAM, GPU, Disk, Net) for interactive hover tooltips
    pub(super) perf_plots: [D2D_RECT_F; 5],
    // Ports tab visible kill button rects: (row_idx, rect)
    pub(super) port_kill_btns: Vec<(usize, D2D_RECT_F)>,
    // Inspector drawer rects
    pub(super) drawer_rect: D2D_RECT_F,
    pub(super) drawer_close: D2D_RECT_F,
    pub(super) drawer_eco: D2D_RECT_F,
    pub(super) drawer_suspend: D2D_RECT_F,
    pub(super) drawer_folder: D2D_RECT_F,
    pub(super) drawer_end: D2D_RECT_F,
    pub(super) drawer_tree: D2D_RECT_F,
    pub(super) drawer_ask_agy: D2D_RECT_F,
    pub(super) drawer_prio: [(ProcessPriority, D2D_RECT_F); 3],
    // File lock modal rects
    pub(super) lock_modal_rect: D2D_RECT_F,
    pub(super) lock_close: D2D_RECT_F,
    pub(super) lock_recheck: D2D_RECT_F,
    pub(super) lock_kill_btns: Vec<(usize, D2D_RECT_F)>,
}

pub struct TaskMgrWindow {
    pub hwnd: HWND,
    pub(super) d2d_factory: ID2D1Factory,
    pub(super) dwrite: IDWriteFactory,
    pub(super) rt: ID2D1DCRenderTarget,
    pub(super) brushes: TaskMgrBrushes,
    pub(super) title_fmt: IDWriteTextFormat,
    pub(super) tab_fmt: IDWriteTextFormat,
    pub(super) col_fmt: IDWriteTextFormat,
    pub(super) col_right_fmt: IDWriteTextFormat,
    pub(super) row_fmt: IDWriteTextFormat,
    pub(super) row_num_fmt: IDWriteTextFormat,
    pub(super) muted_fmt: IDWriteTextFormat,
    pub(super) small_fmt: IDWriteTextFormat,
    pub(super) card_val_fmt: IDWriteTextFormat,
    pub(super) last_ui_scale: f32,

    pub(super) surface: Option<LayeredSurface>,
    pub(super) chrome_backdrop: Option<LayeredSurface>,
    pub(super) chrome_key: (i32, i32, i32, i32, bool),

    /// Single-copy small-icon bitmap cache (`None` caches negative lookups so we never re-query).
    pub(super) bitmap_cache: HashMap<String, Option<ID2D1Bitmap>>,

    pub(super) engine: Option<TaskMgrEngine>,
    pub(super) snap: Arc<TaskMgrSnapshot>,
    pub(super) rows: Vec<ProcessRow>,
    pub(super) port_indices: Vec<usize>,

    pub(super) bg_style: BackgroundStyle,
    pub(super) bg_style_end: Option<BackgroundStyle>,
    pub(super) bg_opacity: f32,
    pub(super) accent: AccentColor,
    pub(super) config_path: PathBuf,
    pub(super) config_mtime: Option<SystemTime>,
    pub(super) wallpaper_watcher: WallpaperAccentWatcher,
    pub(super) is_elevated: bool,

    pub(super) tab: TaskMgrTab,
    pub(super) sort_col: SortCol,
    pub(super) sort_desc: bool,
    pub(super) grouped: bool,
    pub(super) expanded_groups: HashSet<String>,
    pub(super) eco_pids: HashSet<u32>,
    pub(super) suspended_pids: HashSet<u32>,
    pub(super) rate: RefreshRate,
    pub(super) query: String,
    pub(super) selected_pid: Option<u32>,
    pub(super) selected_group_key: Option<String>,
    pub(super) drawer_open: bool,
    pub(super) scroll_y: f32,

    pub(super) hovered: Option<TaskMgrHit>,
    pub(super) perf_hover: Option<(usize, usize)>, // (card_idx 0..5, sample_idx)
    pub(super) ctx_menu: Option<ContextMenu>,
    pub(super) lock_modal: Option<FileLockModal>,
    pub(super) pending_lock_result: Arc<Mutex<Option<(String, Result<Vec<FileLockOwner>, String>)>>>,
    pub(super) toast: Option<(String, Instant)>,
    pub(super) tracking_mouse: bool,
    pub(super) lazy_timer_running: bool,

    pub(super) monitor_rect: RECT,
    pub(super) pos_x: i32,
    pub(super) pos_y: i32,
    pub(super) panel_w: i32,
    pub(super) panel_h: i32,
    pub(super) maximized: bool,
    pub(super) restore_bounds: (i32, i32, i32, i32),

    dragging_window: bool,
    drag_off_x: i32,
    drag_off_y: i32,
    resizing_edges: u8,
    hover_resize_edges: u8,
    resize_start_mouse: POINT,
    resize_start_bounds: (i32, i32, i32, i32),
    pub(super) in_internal_present: bool,
    dragging_scrollbar: bool,
    drag_scroll_off: f32,

    pub(super) hit_rects: HitRects,
}

impl TaskMgrWindow {
    pub fn create(hinstance: HINSTANCE) -> windows::core::Result<Box<Self>> {
        let config_path = DockConfig::config_path();
        let config_mtime = fs::metadata(&config_path).and_then(|m| m.modified()).ok();
        let cfg = DockConfig::load_or_create();
        set_global_surface_cfg(cfg.appearance.surface_cfg());
        let mut wallpaper_watcher = WallpaperAccentWatcher::new();
        wallpaper_watcher.poll(
            cfg.appearance.wallpaper_accent_enabled,
            cfg.appearance.wallpaper_accent_auto_refresh,
            cfg.appearance.wallpaper_accent_boost,
        );

        let d2d_factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let rt = create_shared_dc_rt(&d2d_factory)?;
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let accent = cfg.appearance.effective_accent();
        let (ar, ag, ab) = accent.rgb();
        let brushes = unsafe { TaskMgrBrushes::create(&rt, ar, ag, ab)? };

        let mon = primary_monitor_rect();
        let mw = (mon.right - mon.left).max(1024);
        let mh = (mon.bottom - mon.top).max(720);
        let default_w = ((mw as f32 * 0.60).round() as i32).clamp(880, 1140);
        let default_h = ((mh as f32 * 0.70).round() as i32).clamp(580, 780);
        let max_w = (mw - 16).max(MIN_W);
        let max_h = (mh - 16).max(MIN_H);
        let panel_w = cfg.taskmgr.window_width.unwrap_or(default_w).clamp(MIN_W, max_w);
        let panel_h = cfg.taskmgr.window_height.unwrap_or(default_h).clamp(MIN_H, max_h);
        let pos_x = mon.left + (mw - panel_w) / 2 - SHADOW_PAD;
        let pos_y = mon.top + (mh - panel_h) / 2 - SHADOW_PAD;

        let init_scale = Self::compute_ui_scale(panel_w, panel_h);
        let (
            title_fmt,
            tab_fmt,
            col_fmt,
            col_right_fmt,
            row_fmt,
            row_num_fmt,
            muted_fmt,
            small_fmt,
            card_val_fmt,
        ) = Self::create_text_formats(&dwrite, init_scale)?;

        let mut win = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            d2d_factory,
            dwrite,
            rt,
            brushes,
            title_fmt,
            tab_fmt,
            col_fmt,
            col_right_fmt,
            row_fmt,
            row_num_fmt,
            muted_fmt,
            small_fmt,
            card_val_fmt,
            last_ui_scale: init_scale,
            surface: None,
            chrome_backdrop: None,
            chrome_key: (0, 0, 0, 0, false),
            bitmap_cache: HashMap::new(),
            engine: None,
            snap: Arc::new(TaskMgrSnapshot::default()),
            rows: Vec::new(),
            port_indices: Vec::new(),
            bg_style: cfg.appearance.bg_style,
            bg_style_end: cfg.appearance.bg_style_end,
            bg_opacity: cfg.appearance.bg_opacity.max(0.86),
            accent,
            config_path,
            config_mtime,
            wallpaper_watcher,
            is_elevated: is_process_elevated(),
            tab: TaskMgrTab::Processes,
            sort_col: SortCol::Cpu,
            sort_desc: true,
            grouped: true,
            expanded_groups: HashSet::new(),
            eco_pids: HashSet::new(),
            suspended_pids: HashSet::new(),
            rate: RefreshRate::Normal1s,
            query: String::new(),
            selected_pid: None,
            selected_group_key: None,
            drawer_open: false,
            scroll_y: 0.0,
            hovered: None,
            perf_hover: None,
            ctx_menu: None,
            lock_modal: None,
            pending_lock_result: Arc::new(Mutex::new(None)),
            toast: None,
            tracking_mouse: false,
            lazy_timer_running: false,
            monitor_rect: mon,
            pos_x,
            pos_y,
            panel_w,
            panel_h,
            maximized: false,
            restore_bounds: (pos_x, pos_y, panel_w, panel_h),
            dragging_window: false,
            drag_off_x: 0,
            drag_off_y: 0,
            resizing_edges: 0,
            hover_resize_edges: 0,
            resize_start_mouse: POINT::default(),
            resize_start_bounds: (pos_x, pos_y, panel_w, panel_h),
            in_internal_present: false,
            dragging_scrollbar: false,
            drag_scroll_off: 0.0,
            hit_rects: HitRects {
                rate_btns: [
                    (RefreshRate::Fast500ms, D2D_RECT_F::default()),
                    (RefreshRate::Normal1s, D2D_RECT_F::default()),
                    (RefreshRate::Slow2s, D2D_RECT_F::default()),
                    (RefreshRate::Paused, D2D_RECT_F::default()),
                ],
                drawer_prio: [
                    (ProcessPriority::BelowNormal, D2D_RECT_F::default()),
                    (ProcessPriority::Normal, D2D_RECT_F::default()),
                    (ProcessPriority::High, D2D_RECT_F::default()),
                ],
                ..Default::default()
            },
        });

        unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(taskmgr_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: TASKMGR_CLASS_NAME,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *win as *mut TaskMgrWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_APPWINDOW,
                TASKMGR_CLASS_NAME,
                w!("Pill Task Manager"),
                WS_POPUP | WS_MINIMIZEBOX | WS_MAXIMIZEBOX,
                pos_x,
                pos_y,
                panel_w + SHADOW_PAD * 2,
                panel_h + SHADOW_PAD * 2,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            win.hwnd = hwnd;
            // Enable native Drag & Drop for File Lock Inspector (Restart Manager)
            DragAcceptFiles(hwnd, true);
            win.engine = Some(TaskMgrEngine::start(hwnd, WM_TASKMGR_SNAPSHOT));

            win.render();
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            trim_working_set();
        }

        Ok(win)
    }

    pub(super) fn compute_ui_scale(panel_w: i32, panel_h: i32) -> f32 {
        ((panel_w as f32 / 1020.0).min(panel_h as f32 / 680.0)).clamp(0.86, 1.20)
    }

    pub(super) fn ui_scale(&self) -> f32 {
        Self::compute_ui_scale(self.panel_w, self.panel_h)
    }

    pub(super) fn header_height(&self) -> f32 {
        (52.0 * self.ui_scale()).round().clamp(44.0, 58.0)
    }

    pub(super) fn row_height(&self) -> f32 {
        (34.0 * self.ui_scale()).round().clamp(30.0, 40.0)
    }

    #[allow(clippy::type_complexity)]
    fn create_text_formats(
        dwrite: &IDWriteFactory,
        scale: f32,
    ) -> windows::core::Result<(
        IDWriteTextFormat,
        IDWriteTextFormat,
        IDWriteTextFormat,
        IDWriteTextFormat,
        IDWriteTextFormat,
        IDWriteTextFormat,
        IDWriteTextFormat,
        IDWriteTextFormat,
        IDWriteTextFormat,
    )> {
        let make_fmt = |family, size: f32, weight, align| unsafe {
            let f = dwrite.CreateTextFormat(
                family,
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
        let ui = w!("Segoe UI Variable Text");
        let mono = w!("Cascadia Mono");
        Ok((
            make_fmt(ui, (15.0 * scale).clamp(13.0, 18.0), DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?,
            make_fmt(ui, (12.5 * scale).clamp(11.0, 15.0), DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?,
            make_fmt(ui, (12.0 * scale).clamp(10.5, 14.5), DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?,
            make_fmt(ui, (12.0 * scale).clamp(10.5, 14.5), DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
            make_fmt(ui, (13.0 * scale).clamp(11.5, 15.5), DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?,
            make_fmt(mono, (12.0 * scale).clamp(10.5, 14.5), DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
            make_fmt(ui, (12.0 * scale).clamp(10.5, 14.0), DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?,
            make_fmt(ui, (11.0 * scale).clamp(9.8, 13.0), DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?,
            make_fmt(ui, (24.0 * scale).clamp(19.0, 29.0), DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?,
        ))
    }

    pub(super) fn ensure_text_formats(&mut self, scale: f32) {
        if (scale - self.last_ui_scale).abs() < 0.04 {
            return;
        }
        if let Ok((t, tab, c, cr, r, rn, m, s, cv)) = Self::create_text_formats(&self.dwrite, scale)
        {
            self.title_fmt = t;
            self.tab_fmt = tab;
            self.col_fmt = c;
            self.col_right_fmt = cr;
            self.row_fmt = r;
            self.row_num_fmt = rn;
            self.muted_fmt = m;
            self.small_fmt = s;
            self.card_val_fmt = cv;
            self.last_ui_scale = scale;
        }
    }

    fn max_panel_bounds(&self) -> (i32, i32) {
        let mon = monitor_rect_for_point(
            self.pos_x + self.panel_w / 2,
            self.pos_y + self.panel_h / 2,
        );
        let mw = (mon.right - mon.left).max(1920);
        let mh = (mon.bottom - mon.top).max(1080);
        (mw.max(MIN_W), mh.max(MIN_H))
    }

    fn schedule_save_window_size(&self) {
        unsafe {
            SetTimer(self.hwnd, TIMER_SAVE_BOUNDS, 300, None);
        }
    }

    fn save_window_size_to_config(&mut self) {
        if self.maximized {
            return;
        }
        let mut cfg = DockConfig::load_or_create();
        if cfg.taskmgr.window_width == Some(self.panel_w)
            && cfg.taskmgr.window_height == Some(self.panel_h)
        {
            return;
        }
        cfg.taskmgr.window_width = Some(self.panel_w);
        cfg.taskmgr.window_height = Some(self.panel_h);
        if cfg.save().is_ok() {
            // Sync mtime so our own write doesn't trigger a redundant theme reload
            self.config_mtime = fs::metadata(&self.config_path).and_then(|m| m.modified()).ok();
        }
    }

    pub(super) fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
        unsafe {
            SetTimer(self.hwnd, TIMER_TOAST_CLEAR, 3100, None);
        }
    }

    fn apply_theme_from_config(&mut self) {
        self.config_mtime = fs::metadata(&self.config_path).and_then(|m| m.modified()).ok();
        let cfg = DockConfig::load_or_create();
        crate::ui::chrome::invalidate_wallpaper_backdrop();
        set_global_surface_cfg(cfg.appearance.surface_cfg());
        self.wallpaper_watcher.poll(
            cfg.appearance.wallpaper_accent_enabled,
            cfg.appearance.wallpaper_accent_auto_refresh,
            cfg.appearance.wallpaper_accent_boost,
        );
        self.bg_style = cfg.appearance.bg_style;
        self.bg_style_end = cfg.appearance.bg_style_end;
        self.bg_opacity = cfg.appearance.bg_opacity.max(0.86);
        self.accent = cfg.appearance.effective_accent();
        let (ar, ag, ab) = self.accent.rgb();
        if let Ok(new_brushes) = unsafe { TaskMgrBrushes::create(&self.rt, ar, ag, ab) } {
            self.brushes = new_brushes;
        }
        self.chrome_backdrop = None;
    }

    fn reload_theme_from_config(&mut self) {
        self.apply_theme_from_config();
        self.render();
    }

    fn on_snapshot_ready(&mut self) {
        if let Some(eng) = &self.engine {
            self.snap = eng.snapshot();
        }
        // Fallback sync for elevated instances (UIPI) or manual config.json edits
        let latest_mtime = fs::metadata(&self.config_path).and_then(|m| m.modified()).ok();
        if latest_mtime != self.config_mtime {
            self.apply_theme_from_config();
        }
        // Prune exited PIDs from eco/suspended tracking sets
        if !self.eco_pids.is_empty() || !self.suspended_pids.is_empty() {
            let live: HashSet<u32> = self.snap.processes.iter().map(|p| p.pid).collect();
            self.eco_pids.retain(|pid| live.contains(pid));
            self.suspended_pids.retain(|pid| live.contains(pid));
        }
        self.rebuild_view();
        self.render();
    }

    pub(super) fn rebuild_view(&mut self) {
        match self.tab {
            TaskMgrTab::Processes => {
                self.rows = build_process_rows(
                    &self.snap.processes,
                    &self.query,
                    self.sort_col,
                    self.sort_desc,
                    self.grouped,
                    &self.expanded_groups,
                    &self.eco_pids,
                    &self.suspended_pids,
                );
            }
            TaskMgrTab::NetPorts => {
                self.port_indices = filter_ports(&self.snap.ports, &self.query);
            }
            TaskMgrTab::Performance => {}
        }
        let max_s = self.max_scroll_y();
        if self.scroll_y > max_s {
            self.scroll_y = max_s;
        }
    }

    pub(super) fn max_scroll_y(&self) -> f32 {
        let count = match self.tab {
            TaskMgrTab::Processes => self.rows.len(),
            TaskMgrTab::NetPorts => self.port_indices.len(),
            TaskMgrTab::Performance => return 0.0,
        };
        let vp_h = (self.hit_rects.list_viewport.bottom - self.hit_rects.list_viewport.top)
            .max(120.0);
        let total = count as f32 * self.row_height() + 8.0;
        (total - vp_h).max(0.0)
    }

    pub(super) fn rect_contains(r: D2D_RECT_F, fx: f32, fy: f32) -> bool {
        fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom
    }

    pub(super) fn ctx_item_rect(menu: D2D_RECT_F, idx: usize) -> D2D_RECT_F {
        D2D_RECT_F {
            left: menu.left + CTX_PAD,
            top: menu.top + CTX_PAD + (idx as f32) * CTX_ROW_H,
            right: menu.right - CTX_PAD,
            bottom: menu.top + CTX_PAD + ((idx + 1) as f32) * CTX_ROW_H,
        }
    }

    pub(super) fn ctx_priority_btn_rect(menu: D2D_RECT_F, slot: usize) -> D2D_RECT_F {
        let row = Self::ctx_item_rect(menu, 7);
        let gap = 4.0;
        let w = ((row.right - row.left) - gap * 2.0) / 3.0;
        let x = row.left + (slot as f32) * (w + gap);
        D2D_RECT_F {
            left: x,
            top: row.top + 3.0,
            right: x + w,
            bottom: row.bottom - 3.0,
        }
    }

    fn detect_resize_edges(&self, fx: f32, fy: f32) -> u8 {
        if self.maximized {
            return 0;
        }
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        hit_test_resize_edges(
            fx,
            fy,
            ox,
            oy,
            ox + self.panel_w as f32,
            oy + self.panel_h as f32,
            RESIZE_GRAB,
            16.0,
        )
    }

    fn on_set_cursor(&self) -> bool {
        let edges = if self.resizing_edges != 0 {
            self.resizing_edges
        } else {
            self.hover_resize_edges
        };
        apply_resize_cursor(edges)
    }

    fn on_get_minmax_info(&self, mmi: &mut MINMAXINFO) {
        mmi.ptMinTrackSize.x = MIN_W + SHADOW_PAD * 2;
        mmi.ptMinTrackSize.y = MIN_H + SHADOW_PAD * 2;
    }

    fn on_window_pos_changing(&self, wp: &mut WINDOWPOS) {
        if self.in_internal_present {
            return;
        }
        if (wp.flags.0 & SWP_NOSIZE.0) == 0 {
            wp.cx = wp.cx.max(MIN_W + SHADOW_PAD * 2);
            wp.cy = wp.cy.max(MIN_H + SHADOW_PAD * 2);
        }
    }

    fn on_window_pos_changed(&mut self, wp: &WINDOWPOS) {
        if self.in_internal_present || unsafe { IsIconic(self.hwnd).as_bool() } {
            return;
        }
        let mut pos_changed = false;
        let mut size_changed = false;

        if (wp.flags.0 & SWP_NOMOVE.0) == 0 && (wp.x != self.pos_x || wp.y != self.pos_y) {
            self.pos_x = wp.x;
            self.pos_y = wp.y;
            self.monitor_rect = monitor_rect_for_point(
                self.pos_x + self.panel_w / 2,
                self.pos_y + self.panel_h / 2,
            );
            self.chrome_backdrop = None;
            pos_changed = true;
        }
        if (wp.flags.0 & SWP_NOSIZE.0) == 0 && wp.cx > 0 && wp.cy > 0 {
            let nw = (wp.cx - SHADOW_PAD * 2).max(MIN_W);
            let nh = (wp.cy - SHADOW_PAD * 2).max(MIN_H);
            if nw != self.panel_w || nh != self.panel_h {
                self.panel_w = nw;
                self.panel_h = nh;
                self.maximized = false;
                self.surface = None;
                self.chrome_backdrop = None;
                size_changed = true;
            }
        }
        if pos_changed || size_changed {
            self.render();
        }
        if size_changed {
            self.schedule_save_window_size();
        }
    }

    fn hit_test_perf_chart(&self, fx: f32, fy: f32) -> Option<(usize, usize)> {
        if self.tab != TaskMgrTab::Performance
            || self.ctx_menu.is_some()
            || self.lock_modal.is_some()
        {
            return None;
        }
        for (card_idx, plot) in self.hit_rects.perf_plots.iter().enumerate() {
            if Self::rect_contains(*plot, fx, fy) && (plot.right - plot.left) > 20.0 {
                let frac = ((fx - plot.left) / (plot.right - plot.left)).clamp(0.0, 1.0);
                let sample_slot = (frac * (HISTORY_LEN - 1) as f32).round() as usize;
                return Some((card_idx, sample_slot));
            }
        }
        None
    }

    fn hit_test(&self, x: i32, y: i32) -> Option<TaskMgrHit> {
        let fx = x as f32;
        let fy = y as f32;
        let hr = &self.hit_rects;

        // File Lock Modal captures all hits when open
        if self.lock_modal.is_some() {
            if Self::rect_contains(hr.lock_close, fx, fy) {
                return Some(TaskMgrHit::LockClose);
            }
            if Self::rect_contains(hr.lock_recheck, fx, fy) {
                return Some(TaskMgrHit::LockRecheck);
            }
            for &(idx, rect) in &hr.lock_kill_btns {
                if Self::rect_contains(rect, fx, fy) {
                    return Some(TaskMgrHit::LockKill(idx));
                }
            }
            return None;
        }

        if let Some(ctx) = &self.ctx_menu {
            let map = [
                (0, TaskMgrHit::CtxEndTask),
                (1, TaskMgrHit::CtxEndTree),
                (2, TaskMgrHit::CtxEcoToggle),
                (3, TaskMgrHit::CtxSuspendToggle),
                (4, TaskMgrHit::CtxOpenFolder),
                (5, TaskMgrHit::CtxCopyPid),
                (6, TaskMgrHit::CtxCopyPath),
            ];
            for (idx, h) in map {
                if Self::rect_contains(Self::ctx_item_rect(ctx.rect, idx), fx, fy) {
                    return Some(h);
                }
            }
            let prios = [
                ProcessPriority::BelowNormal,
                ProcessPriority::Normal,
                ProcessPriority::High,
            ];
            for (slot, p) in prios.into_iter().enumerate() {
                if Self::rect_contains(Self::ctx_priority_btn_rect(ctx.rect, slot), fx, fy) {
                    return Some(TaskMgrHit::CtxPriority(p));
                }
            }
            return None;
        }

        if Self::rect_contains(hr.win_close, fx, fy) {
            return Some(TaskMgrHit::WinClose);
        }
        if Self::rect_contains(hr.win_max, fx, fy) {
            return Some(TaskMgrHit::WinMax);
        }
        if Self::rect_contains(hr.win_min, fx, fy) {
            return Some(TaskMgrHit::WinMin);
        }
        if Self::rect_contains(hr.tab_proc, fx, fy) {
            return Some(TaskMgrHit::Tab(TaskMgrTab::Processes));
        }
        if Self::rect_contains(hr.tab_perf, fx, fy) {
            return Some(TaskMgrHit::Tab(TaskMgrTab::Performance));
        }
        if Self::rect_contains(hr.tab_ports, fx, fy) {
            return Some(TaskMgrHit::Tab(TaskMgrTab::NetPorts));
        }
        if self.tab == TaskMgrTab::Processes && Self::rect_contains(hr.group_btn, fx, fy) {
            return Some(TaskMgrHit::GroupToggle);
        }

        for &(r, rect) in &hr.rate_btns {
            if Self::rect_contains(rect, fx, fy) {
                return Some(TaskMgrHit::Rate(r));
            }
        }
        if !self.is_elevated && Self::rect_contains(hr.admin_btn, fx, fy) {
            return Some(TaskMgrHit::AdminBtn);
        }

        // Inspector drawer hits
        if self.tab == TaskMgrTab::Processes
            && self.drawer_open
            && self.selected_pid.is_some()
            && Self::rect_contains(hr.drawer_rect, fx, fy)
        {
            if Self::rect_contains(hr.drawer_close, fx, fy) {
                return Some(TaskMgrHit::DrawerClose);
            }
            if Self::rect_contains(hr.drawer_eco, fx, fy) {
                return Some(TaskMgrHit::DrawerEco);
            }
            if Self::rect_contains(hr.drawer_suspend, fx, fy) {
                return Some(TaskMgrHit::DrawerSuspend);
            }
            if Self::rect_contains(hr.drawer_folder, fx, fy) {
                return Some(TaskMgrHit::DrawerOpenFolder);
            }
            if Self::rect_contains(hr.drawer_end, fx, fy) {
                return Some(TaskMgrHit::DrawerEndTask);
            }
            if Self::rect_contains(hr.drawer_tree, fx, fy) {
                return Some(TaskMgrHit::DrawerEndTree);
            }
            if Self::rect_contains(hr.drawer_ask_agy, fx, fy) {
                return Some(TaskMgrHit::DrawerAskAgy);
            }
            for &(p, rect) in &hr.drawer_prio {
                if Self::rect_contains(rect, fx, fy) {
                    return Some(TaskMgrHit::DrawerPriority(p));
                }
            }
            return None;
        }

        if self.tab == TaskMgrTab::Processes {
            if Self::rect_contains(hr.col_name, fx, fy) {
                return Some(TaskMgrHit::ColHeader(SortCol::Name));
            }
            if Self::rect_contains(hr.col_pid, fx, fy) {
                return Some(TaskMgrHit::ColHeader(SortCol::Pid));
            }
            if Self::rect_contains(hr.col_cpu, fx, fy) {
                return Some(TaskMgrHit::ColHeader(SortCol::Cpu));
            }
            if Self::rect_contains(hr.col_ram, fx, fy) {
                return Some(TaskMgrHit::ColHeader(SortCol::Ram));
            }
            if Self::rect_contains(hr.list_viewport, fx, fy) {
                let rel_y = fy - hr.list_viewport.top + self.scroll_y;
                if rel_y >= 0.0 {
                    let row = (rel_y / self.row_height()) as usize;
                    if let Some(r) = self.rows.get(row) {
                        if matches!(r, ProcessRow::Group { .. })
                            && fx <= hr.list_viewport.left + 26.0
                        {
                            return Some(TaskMgrHit::ProcessChevron(row));
                        }
                        return Some(TaskMgrHit::ProcessRow(row));
                    }
                }
            }
        } else if self.tab == TaskMgrTab::NetPorts {
            for &(row_idx, rect) in &hr.port_kill_btns {
                if Self::rect_contains(rect, fx, fy) {
                    return Some(TaskMgrHit::PortKill(row_idx));
                }
            }
        }

        None
    }

    fn switch_tab(&mut self, tab: TaskMgrTab) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        self.scroll_y = 0.0;
        self.hovered = None;
        self.perf_hover = None;
        self.ctx_menu = None;
        if let Some(eng) = &self.engine {
            let mode = match tab {
                TaskMgrTab::Processes => CollectorMode::Processes,
                TaskMgrTab::Performance => CollectorMode::Performance,
                TaskMgrTab::NetPorts => CollectorMode::NetPorts,
            };
            eng.set_mode(mode);
        }
        self.rebuild_view();
        self.render();
    }

    fn toggle_maximize(&mut self) {
        self.monitor_rect = monitor_rect_for_point(
            self.pos_x + self.panel_w / 2,
            self.pos_y + self.panel_h / 2,
        );
        if self.maximized {
            let (x, y, w, h) = self.restore_bounds;
            self.pos_x = x;
            self.pos_y = y;
            self.panel_w = w;
            self.panel_h = h;
            self.maximized = false;
        } else {
            self.restore_bounds = (self.pos_x, self.pos_y, self.panel_w, self.panel_h);
            let mon = self.monitor_rect;
            let pad = 12;
            self.panel_w = (mon.right - mon.left - pad * 2).max(MIN_W);
            self.panel_h = (mon.bottom - mon.top - pad * 2).max(MIN_H);
            self.pos_x = mon.left + pad - SHADOW_PAD;
            self.pos_y = mon.top + pad - SHADOW_PAD;
            self.maximized = true;
        }
        self.surface = None;
        self.chrome_backdrop = None;
        self.render();
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        if !self.tracking_mouse {
            self.tracking_mouse = true;
            unsafe {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
        }

        let fx = x as f32;
        let fy = y as f32;

        if self.resizing_edges != 0 {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                let dx = pt.x - self.resize_start_mouse.x;
                let dy = pt.y - self.resize_start_mouse.y;
                let (sx, sy, sw, sh) = self.resize_start_bounds;
                let (max_w, max_h) = self.max_panel_bounds();
                let (nx, ny, nw, nh) = apply_resize_drag(
                    self.resizing_edges,
                    sx,
                    sy,
                    sw,
                    sh,
                    dx,
                    dy,
                    MIN_W,
                    max_w,
                    MIN_H,
                    max_h,
                );
                if nx != self.pos_x || ny != self.pos_y || nw != self.panel_w || nh != self.panel_h
                {
                    if nw != self.panel_w || nh != self.panel_h {
                        self.surface = None;
                    }
                    self.chrome_backdrop = None;
                    self.pos_x = nx;
                    self.pos_y = ny;
                    self.panel_w = nw;
                    self.panel_h = nh;
                    self.render();
                }
            }
            return;
        }

        if self.dragging_window {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                self.pos_x = pt.x - self.drag_off_x;
                self.pos_y = pt.y - self.drag_off_y;
                if let Some(surf) = &self.surface {
                    self.in_internal_present = true;
                    surf.present(self.hwnd, self.pos_x, self.pos_y);
                    self.in_internal_present = false;
                }
            }
            return;
        }

        if self.dragging_scrollbar {
            let track = self.hit_rects.scroll_track;
            let thumb_h =
                (self.hit_rects.scroll_thumb.bottom - self.hit_rects.scroll_thumb.top).max(20.0);
            let travel = (track.bottom - track.top - thumb_h).max(1.0);
            let frac = ((fy - track.top - self.drag_scroll_off) / travel).clamp(0.0, 1.0);
            let next_scroll = frac * self.max_scroll_y();
            if (next_scroll - self.scroll_y).abs() > 0.2 {
                self.scroll_y = next_scroll;
                self.render();
            }
            return;
        }

        // Update resize cursor cleanly without triggering full redraws
        let edges = self.detect_resize_edges(fx, fy);
        if edges != self.hover_resize_edges {
            self.hover_resize_edges = edges;
            self.on_set_cursor();
        }

        // STRICTLY EVENT-DRIVEN: only re-render when hovered target or chart sample actually changes!
        let new_hover = if edges != 0 { None } else { self.hit_test(x, y) };
        let new_perf_hover = if edges != 0 {
            None
        } else {
            self.hit_test_perf_chart(fx, fy)
        };
        if new_hover != self.hovered || new_perf_hover != self.perf_hover {
            self.hovered = new_hover;
            self.perf_hover = new_perf_hover;
            self.render();
        }
    }

    fn on_lbutton_down(&mut self, x: i32, y: i32) {
        if is_alt_pressed() {
            return;
        }
        let fx = x as f32;
        let fy = y as f32;

        if self.lock_modal.is_some() {
            return;
        }

        // Scrollbar drag (Processes or NetPorts)
        if matches!(self.tab, TaskMgrTab::Processes | TaskMgrTab::NetPorts)
            && self.max_scroll_y() > 0.0
            && Self::rect_contains(self.hit_rects.scroll_track, fx, fy)
        {
            self.dragging_scrollbar = true;
            if Self::rect_contains(self.hit_rects.scroll_thumb, fx, fy) {
                self.drag_scroll_off = fy - self.hit_rects.scroll_thumb.top;
            } else {
                let thumb_h =
                    (self.hit_rects.scroll_thumb.bottom - self.hit_rects.scroll_thumb.top).max(20.0);
                self.drag_scroll_off = thumb_h * 0.5;
                let track = self.hit_rects.scroll_track;
                let travel = (track.bottom - track.top - thumb_h).max(1.0);
                let frac = ((fy - track.top - self.drag_scroll_off) / travel).clamp(0.0, 1.0);
                self.scroll_y = frac * self.max_scroll_y();
                self.render();
            }
            unsafe {
                SetCapture(self.hwnd);
            }
            return;
        }

        // Edge resize
        let edges = self.detect_resize_edges(fx, fy);
        if edges != 0 && self.ctx_menu.is_none() {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                self.resizing_edges = edges;
                self.resize_start_mouse = pt;
                self.resize_start_bounds = (self.pos_x, self.pos_y, self.panel_w, self.panel_h);
                unsafe {
                    SetCapture(self.hwnd);
                }
                return;
            }
        }

        // Draggable header bar
        let oy = SHADOW_PAD as f32;
        if fy >= oy
            && fy <= oy + self.header_height()
            && self.hit_test(x, y).is_none()
            && !Self::rect_contains(self.hit_rects.search_box, fx, fy)
            && self.ctx_menu.is_none()
        {
            if self.maximized {
                self.toggle_maximize();
            }
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                self.dragging_window = true;
                self.drag_off_x = pt.x - self.pos_x;
                self.drag_off_y = pt.y - self.pos_y;
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
        }
    }

    fn on_lbutton_up(&mut self, x: i32, y: i32) {
        if self.dragging_window || self.resizing_edges != 0 || self.dragging_scrollbar {
            let was_drag = self.dragging_window;
            let was_resize = self.resizing_edges != 0;
            self.dragging_window = false;
            self.resizing_edges = 0;
            self.dragging_scrollbar = false;
            unsafe {
                let _ = ReleaseCapture();
            }
            if was_drag {
                self.monitor_rect = monitor_rect_for_point(
                    self.pos_x + self.panel_w / 2,
                    self.pos_y + self.panel_h / 2,
                );
                // Re-sample wallpaper refraction once at the new drop position
                self.chrome_backdrop = None;
                self.render();
            }
            if was_resize {
                self.schedule_save_window_size();
            }
            return;
        }
        if is_alt_pressed() {
            return;
        }

        let Some(hit) = self.hit_test(x, y) else {
            let mut changed = false;
            if self.ctx_menu.take().is_some() {
                changed = true;
            }
            if let Some(m) = &self.lock_modal {
                let _ = m;
                if !Self::rect_contains(self.hit_rects.lock_modal_rect, x as f32, y as f32) {
                    self.lock_modal = None;
                    changed = true;
                }
            }
            if changed {
                self.render();
            }
            return;
        };

        match hit {
            TaskMgrHit::WinClose => self.close_and_flush(),
            TaskMgrHit::WinMin => unsafe {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            },
            TaskMgrHit::WinMax => self.toggle_maximize(),
            TaskMgrHit::Tab(t) => self.switch_tab(t),
            TaskMgrHit::GroupToggle => {
                self.grouped = !self.grouped;
                self.rebuild_view();
                self.render();
            }
            TaskMgrHit::ColHeader(col) => {
                if self.sort_col == col {
                    self.sort_desc = !self.sort_desc;
                } else {
                    self.sort_col = col;
                    self.sort_desc = !matches!(col, SortCol::Name | SortCol::Pid);
                }
                self.rebuild_view();
                self.render();
            }
            TaskMgrHit::ProcessChevron(row_idx) => {
                if let Some(ProcessRow::Group { key, .. }) = self.rows.get(row_idx) {
                    let key = key.clone();
                    if !self.expanded_groups.remove(&key) {
                        self.expanded_groups.insert(key);
                    }
                    self.rebuild_view();
                    self.render();
                }
            }
            TaskMgrHit::ProcessRow(row_idx) => {
                if let Some(row) = self.rows.get(row_idx).cloned() {
                    match row {
                        ProcessRow::Group {
                            key, primary_pid, ..
                        } => {
                            let already_selected = self.selected_group_key.as_deref()
                                == Some(key.as_str())
                                && self.drawer_open;
                            if already_selected && !self.expanded_groups.remove(&key) {
                                self.expanded_groups.insert(key.clone());
                            }
                            self.selected_pid = Some(primary_pid);
                            self.selected_group_key = Some(key);
                            self.drawer_open = true;
                            self.rebuild_view();
                            self.render();
                        }
                        ProcessRow::Single { proc_idx, .. } => {
                            if let Some(p) = self.snap.processes.get(proc_idx) {
                                self.selected_pid = Some(p.pid);
                                self.selected_group_key = None;
                                self.drawer_open = true;
                                self.render();
                            }
                        }
                    }
                }
            }
            TaskMgrHit::PortKill(port_row_idx) => {
                if let Some(&pi) = self.port_indices.get(port_row_idx) {
                    if let Some(pe) = self.snap.ports.get(pi).cloned() {
                        self.terminate_with_feedback(pe.pid, &pe.process_name);
                    }
                }
            }
            TaskMgrHit::DrawerClose => {
                self.drawer_open = false;
                self.render();
            }
            TaskMgrHit::DrawerEco => {
                if let Some(pid) = self.selected_pid {
                    self.toggle_eco_with_feedback(pid);
                }
            }
            TaskMgrHit::DrawerSuspend => {
                if let Some(pid) = self.selected_pid {
                    self.toggle_suspend_with_feedback(pid);
                }
            }
            TaskMgrHit::DrawerOpenFolder => {
                if let Some(p) = self.selected_process_cloned() {
                    if !p.exe_path.is_empty() {
                        open_file_location(&p.exe_path);
                    }
                }
            }
            TaskMgrHit::DrawerEndTask => {
                if let Some(p) = self.selected_process_cloned() {
                    self.terminate_with_feedback(p.pid, &p.name);
                }
            }
            TaskMgrHit::DrawerEndTree => {
                if let Some(p) = self.selected_process_cloned() {
                    self.terminate_tree_with_feedback(p.pid, &p.name);
                }
            }
            TaskMgrHit::DrawerAskAgy => {
                if let Some(ctx) = self.selected_agy_context() {
                    match launch_agy_process_info(&ctx) {
                        Ok(()) => self.set_toast(format!("Apro Agy per {}", ctx.name)),
                        Err(msg) => self.set_toast(msg),
                    }
                    self.render();
                }
            }
            TaskMgrHit::DrawerPriority(prio) => {
                if let Some(p) = self.selected_process_cloned() {
                    self.apply_priority_with_feedback(p.pid, &p.name, prio);
                }
            }
            TaskMgrHit::Rate(rate) => {
                self.rate = rate;
                if let Some(eng) = &self.engine {
                    eng.set_refresh_rate(rate);
                }
                self.render();
            }
            TaskMgrHit::AdminBtn => {
                if restart_self_as_admin() {
                    unsafe {
                        PostQuitMessage(0);
                    }
                }
            }
            TaskMgrHit::CtxEndTask => {
                if let Some(ctx) = self.ctx_menu.take() {
                    if ctx.is_group && ctx.member_pids.len() > 1 {
                        let mut killed = 0usize;
                        for pid in ctx.member_pids {
                            if terminate_process(pid) {
                                killed += 1;
                            }
                        }
                        if killed > 0 {
                            self.set_toast(format!("Terminati {} processi ({})", killed, ctx.name));
                            if let Some(eng) = &self.engine {
                                eng.request_immediate_refresh();
                            }
                        } else {
                            self.set_toast("Accesso negato (prova come Amministratore)");
                        }
                        self.render();
                    } else {
                        self.terminate_with_feedback(ctx.pid, &ctx.name);
                    }
                }
            }
            TaskMgrHit::CtxEndTree => {
                if let Some(ctx) = self.ctx_menu.take() {
                    self.terminate_tree_with_feedback(ctx.pid, &ctx.name);
                }
            }
            TaskMgrHit::CtxEcoToggle => {
                if let Some(ctx) = self.ctx_menu.take() {
                    self.toggle_eco_with_feedback(ctx.pid);
                }
            }
            TaskMgrHit::CtxSuspendToggle => {
                if let Some(ctx) = self.ctx_menu.take() {
                    self.toggle_suspend_with_feedback(ctx.pid);
                }
            }
            TaskMgrHit::CtxOpenFolder => {
                if let Some(ctx) = self.ctx_menu.take() {
                    if !ctx.exe_path.is_empty() {
                        open_file_location(&ctx.exe_path);
                    }
                    self.render();
                }
            }
            TaskMgrHit::CtxCopyPid => {
                if let Some(ctx) = self.ctx_menu.take() {
                    if copy_text_to_clipboard(self.hwnd, &ctx.pid.to_string()) {
                        self.set_toast(format!("PID {} copiato", ctx.pid));
                    }
                    self.render();
                }
            }
            TaskMgrHit::CtxCopyPath => {
                if let Some(ctx) = self.ctx_menu.take() {
                    if !ctx.exe_path.is_empty() && copy_text_to_clipboard(self.hwnd, &ctx.exe_path)
                    {
                        self.set_toast("Percorso copiato");
                    }
                    self.render();
                }
            }
            TaskMgrHit::CtxPriority(prio) => {
                if let Some(ctx) = self.ctx_menu.take() {
                    self.apply_priority_with_feedback(ctx.pid, &ctx.name, prio);
                }
            }
            TaskMgrHit::LockClose => {
                self.lock_modal = None;
                self.render();
            }
            TaskMgrHit::LockRecheck => {
                if let Some(m) = &self.lock_modal {
                    let path = m.file_path.clone();
                    self.inspect_file_locks_async(path);
                }
            }
            TaskMgrHit::LockKill(idx) => {
                let target = self
                    .lock_modal
                    .as_ref()
                    .and_then(|m| m.owners.get(idx))
                    .map(|o| (o.pid, o.app_name.clone()));
                if let Some((pid, name)) = target {
                    if terminate_process(pid) {
                        self.set_toast(format!("Terminato {} (PID {})", name, pid));
                        if let Some(m) = &self.lock_modal {
                            let path = m.file_path.clone();
                            self.inspect_file_locks_async(path);
                        }
                    } else {
                        self.set_toast("Accesso negato (prova come Amministratore)");
                        self.render();
                    }
                }
            }
        }
    }

    fn on_rbutton_up(&mut self, x: i32, y: i32) {
        if is_alt_pressed() {
            return;
        }
        self.ctx_menu = None;
        if self.lock_modal.is_some() || self.tab != TaskMgrTab::Processes {
            self.render();
            return;
        }
        let hit = self.hit_test(x, y);
        let row_idx = match hit {
            Some(TaskMgrHit::ProcessRow(i)) | Some(TaskMgrHit::ProcessChevron(i)) => Some(i),
            _ => None,
        };
        if let Some(ri) = row_idx {
            if let Some(row) = self.rows.get(ri).cloned() {
                let (pid, member_pids, name, exe_path, is_group, group_key) = match row {
                    ProcessRow::Group {
                        key,
                        primary_pid,
                        member_pids,
                        name,
                        exe_path,
                        ..
                    } => (primary_pid, member_pids, name, exe_path, true, Some(key)),
                    ProcessRow::Single { proc_idx, .. } => {
                        let p = &self.snap.processes[proc_idx];
                        (
                            p.pid,
                            vec![p.pid],
                            p.name.clone(),
                            p.exe_path.clone(),
                            false,
                            None,
                        )
                    }
                };
                self.selected_pid = Some(pid);
                self.selected_group_key = group_key;
                let ox = SHADOW_PAD as f32;
                let oy = SHADOW_PAD as f32;
                let pw = self.panel_w as f32;
                let ph = self.panel_h as f32;
                let menu_h = CTX_ROW_H * 8.0 + CTX_PAD * 2.0;
                let mx = (x as f32).clamp(ox + 10.0, (ox + pw - CTX_W - 10.0).max(ox + 10.0));
                let my = (y as f32).clamp(oy + 10.0, (oy + ph - menu_h - 10.0).max(oy + 10.0));
                self.ctx_menu = Some(ContextMenu {
                    rect: D2D_RECT_F {
                        left: mx,
                        top: my,
                        right: mx + CTX_W,
                        bottom: my + menu_h,
                    },
                    pid,
                    member_pids,
                    name,
                    exe_path,
                    is_group,
                });
            }
        }
        self.render();
    }

    pub(super) fn selected_process_cloned(&self) -> Option<crate::system::taskmgr_engine::ProcessEntry> {
        let pid = self.selected_pid?;
        self.snap.processes.iter().find(|p| p.pid == pid).cloned()
    }

    /// Builds a unified inspection context for the Inspector Drawer and "Chiedi info ad Agy",
    /// aggregating group CPU/RAM/threads when a grouped application row is selected.
    pub(super) fn selected_agy_context(&self) -> Option<AgyProcessContext> {
        let p = self.selected_process_cloned()?;
        let prio_label = match p.base_priority {
            ..=4 => "Bassa",
            5..=9 => "Normale",
            _ => "Alta",
        };

        if self.grouped {
            if let Some(ref gkey) = self.selected_group_key {
                let members: Vec<_> = self
                    .snap
                    .processes
                    .iter()
                    .filter(|m| &m.name_lower == gkey)
                    .collect();
                if members.len() > 1 {
                    let total_cpu: f32 = members.iter().map(|m| m.cpu_pct).sum();
                    let total_ram: u64 = members.iter().map(|m| m.ram_bytes).sum();
                    let total_threads: u32 = members.iter().map(|m| m.threads).sum();
                    let any_eco = members.iter().any(|m| self.eco_pids.contains(&m.pid));
                    let any_susp = members.iter().any(|m| self.suspended_pids.contains(&m.pid));
                    let status = match (any_eco, any_susp) {
                        (true, true) => "Eco · Sospeso",
                        (true, false) => "EcoQoS attivo",
                        (false, true) => "Sospeso",
                        (false, false) => "In esecuzione",
                    };
                    let exe_path = if !p.exe_path.is_empty() {
                        p.exe_path.clone()
                    } else {
                        members
                            .iter()
                            .find(|m| !m.exe_path.is_empty())
                            .map(|m| m.exe_path.clone())
                            .unwrap_or_default()
                    };
                    return Some(AgyProcessContext {
                        name: p.name,
                        exe_path,
                        pid: p.pid,
                        ppid: p.ppid,
                        cpu_pct: total_cpu,
                        ram_bytes: total_ram,
                        threads: total_threads,
                        status: status.to_string(),
                        priority: prio_label.to_string(),
                        group_instances: Some(members.len()),
                    });
                }
            }
        }

        let is_eco = self.eco_pids.contains(&p.pid);
        let is_susp = self.suspended_pids.contains(&p.pid);
        let status = match (is_eco, is_susp) {
            (true, true) => "Eco · Sospeso",
            (true, false) => "EcoQoS attivo",
            (false, true) => "Sospeso",
            (false, false) => "In esecuzione",
        };
        Some(AgyProcessContext {
            name: p.name,
            exe_path: p.exe_path,
            pid: p.pid,
            ppid: p.ppid,
            cpu_pct: p.cpu_pct,
            ram_bytes: p.ram_bytes,
            threads: p.threads,
            status: status.to_string(),
            priority: prio_label.to_string(),
            group_instances: None,
        })
    }

    fn terminate_with_feedback(&mut self, pid: u32, name: &str) {
        if terminate_process(pid) {
            self.set_toast(format!("Terminato {} (PID {})", name, pid));
            if let Some(eng) = &self.engine {
                eng.request_immediate_refresh();
            }
        } else {
            self.set_toast("Accesso negato (prova come Amministratore)");
        }
        self.render();
    }

    fn terminate_tree_with_feedback(&mut self, pid: u32, name: &str) {
        let (killed, failed) = terminate_process_tree(pid, &self.snap.processes);
        if killed > 0 {
            self.set_toast(format!("Albero {} terminato ({} processi)", name, killed));
            if let Some(eng) = &self.engine {
                eng.request_immediate_refresh();
            }
        } else if failed > 0 {
            self.set_toast("Accesso negato (prova come Amministratore)");
        }
        self.render();
    }

    fn toggle_eco_with_feedback(&mut self, pid: u32) {
        let next_eco = !self.eco_pids.contains(&pid);
        if set_eco_mode(pid, next_eco) {
            if next_eco {
                self.eco_pids.insert(pid);
                self.set_toast(format!("Modalità Efficienza attiva (PID {})", pid));
            } else {
                self.eco_pids.remove(&pid);
                self.set_toast(format!("Modalità Efficienza disattivata (PID {})", pid));
            }
            self.rebuild_view();
        } else {
            self.set_toast("Accesso negato per EcoQoS (prova come Amministratore)");
        }
        self.render();
    }

    fn toggle_suspend_with_feedback(&mut self, pid: u32) {
        let next_susp = !self.suspended_pids.contains(&pid);
        if set_process_suspended(pid, next_susp) {
            if next_susp {
                self.suspended_pids.insert(pid);
                self.set_toast(format!("Processo sospeso (PID {})", pid));
            } else {
                self.suspended_pids.remove(&pid);
                self.set_toast(format!("Processo ripreso (PID {})", pid));
            }
            self.rebuild_view();
        } else {
            self.set_toast("Impossibile sospendere/riprendere (prova come Amministratore)");
        }
        self.render();
    }

    fn apply_priority_with_feedback(&mut self, pid: u32, name: &str, prio: ProcessPriority) {
        if set_process_priority(pid, prio) {
            self.set_toast(format!("Priorità aggiornata ({})", name));
            if let Some(eng) = &self.engine {
                eng.request_immediate_refresh();
            }
        } else {
            self.set_toast("Accesso negato (richiede Amministratore)");
        }
        self.render();
    }

    fn on_drop_files(&mut self, hdrop: HDROP) {
        let mut buf = [0u16; 1024];
        let len = unsafe { DragQueryFileW(hdrop, 0, Some(&mut buf)) };
        unsafe { DragFinish(hdrop) };
        if len > 0 {
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            self.inspect_file_locks_async(path);
        }
    }

    fn inspect_file_locks_async(&mut self, file_path: String) {
        let file_name = std::path::Path::new(&file_path)
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| file_path.clone());
        self.ctx_menu = None;
        self.lock_modal = Some(FileLockModal {
            file_path: file_path.clone(),
            file_name,
            loading: true,
            error: None,
            owners: Vec::new(),
        });
        self.render();

        let slot = Arc::clone(&self.pending_lock_result);
        let hwnd_raw = self.hwnd.0 as isize;
        let _ = thread::Builder::new()
            .name("pill-taskmgr-rm".to_string())
            .spawn(move || {
                let res = query_file_locks(&file_path);
                if let Ok(mut g) = slot.lock() {
                    *g = Some((file_path, res));
                }
                unsafe {
                    let _ = PostMessageW(
                        HWND(hwnd_raw as *mut std::ffi::c_void),
                        WM_TASKMGR_LOCKS_READY,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            });
    }

    fn on_locks_ready(&mut self) {
        let result = self
            .pending_lock_result
            .lock()
            .ok()
            .and_then(|mut g| g.take());
        let Some((path, res)) = result else {
            return;
        };
        if let Some(modal) = &mut self.lock_modal {
            if modal.file_path == path {
                modal.loading = false;
                match res {
                    Ok(owners) => {
                        modal.owners = owners;
                        modal.error = None;
                    }
                    Err(e) => {
                        modal.owners.clear();
                        modal.error = Some(e);
                    }
                }
                self.render();
            }
        }
    }

    fn on_mouse_wheel(&mut self, delta: i16) {
        if self.lock_modal.is_some()
            || !matches!(self.tab, TaskMgrTab::Processes | TaskMgrTab::NetPorts)
        {
            return;
        }
        let max_s = self.max_scroll_y();
        if max_s <= 0.0 {
            return;
        }
        let step = -(delta as f32 / 120.0) * (self.row_height() * 3.0);
        let next = (self.scroll_y + step).clamp(0.0, max_s);
        if (next - self.scroll_y).abs() > 0.1 {
            self.scroll_y = next;
            self.render();
        }
    }

    fn on_char(&mut self, ch: u32) {
        if self.lock_modal.is_some()
            || !matches!(self.tab, TaskMgrTab::Processes | TaskMgrTab::NetPorts)
        {
            return;
        }
        if ch == 8 {
            self.query.pop();
            self.rebuild_view();
            self.render();
        } else if ch >= 32 && ch != 127 {
            if let Some(c) = char::from_u32(ch) {
                if self.query.chars().count() < 48 {
                    self.query.push(c);
                    self.rebuild_view();
                    self.render();
                }
            }
        }
    }

    fn on_key_down(&mut self, vk: u16) {
        if vk == VK_ESCAPE.0 {
            if self.lock_modal.take().is_some() {
                self.render();
            } else if self.ctx_menu.take().is_some() {
                self.render();
            } else if self.drawer_open {
                self.drawer_open = false;
                self.render();
            } else if !self.query.is_empty() {
                self.query.clear();
                self.rebuild_view();
                self.render();
            } else {
                self.close_and_flush();
            }
        } else if vk == VK_DELETE.0 && self.tab == TaskMgrTab::Processes && self.lock_modal.is_none()
        {
            if let Some(p) = self.selected_process_cloned() {
                self.terminate_with_feedback(p.pid, &p.name);
            }
        } else if (vk == VK_DOWN.0 || vk == VK_UP.0)
            && self.tab == TaskMgrTab::Processes
            && !self.rows.is_empty()
            && self.lock_modal.is_none()
        {
            let cur_pos = self.selected_pid.and_then(|pid| {
                self.rows.iter().position(|r| match r {
                    ProcessRow::Group { primary_pid, .. } => *primary_pid == pid,
                    ProcessRow::Single { proc_idx, .. } => self.snap.processes[*proc_idx].pid == pid,
                })
            });
            let next_pos = match (cur_pos, vk == VK_DOWN.0) {
                (Some(p), true) => (p + 1).min(self.rows.len() - 1),
                (Some(p), false) => p.saturating_sub(1),
                (None, _) => 0,
            };
            let (next_pid, next_group_key) = match &self.rows[next_pos] {
                ProcessRow::Group { key, primary_pid, .. } => (*primary_pid, Some(key.clone())),
                ProcessRow::Single { proc_idx, .. } => (self.snap.processes[*proc_idx].pid, None),
            };
            self.selected_pid = Some(next_pid);
            self.selected_group_key = next_group_key;
            let rh = self.row_height();
            let row_top = next_pos as f32 * rh;
            let vp_h = (self.hit_rects.list_viewport.bottom - self.hit_rects.list_viewport.top)
                .max(rh);
            if row_top < self.scroll_y {
                self.scroll_y = row_top;
            } else if row_top + rh > self.scroll_y + vp_h {
                self.scroll_y = (row_top + rh - vp_h).min(self.max_scroll_y());
            }
            self.render();
        } else if vk == VK_BACK.0 && self.query.is_empty() {
            // Nothing to delete
        }
    }

    pub(super) fn stop_lazy_timer(&mut self) {
        if self.lazy_timer_running {
            self.lazy_timer_running = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_LAZY_ICONS);
            }
            trim_working_set();
        }
    }

    fn close_and_flush(&mut self) {
        self.stop_lazy_timer();
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_TOAST_CLEAR);
            let _ = KillTimer(self.hwnd, TIMER_SAVE_BOUNDS);
        }
        self.save_window_size_to_config();
        self.engine = None;
        unsafe {
            PostQuitMessage(0);
        }
    }
}

unsafe extern "system" fn taskmgr_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TaskMgrWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let tm = &mut *ptr;

    match msg {
        WM_TASKMGR_SNAPSHOT => {
            tm.on_snapshot_ready();
            LRESULT(0)
        }
        WM_TASKMGR_LOCKS_READY => {
            tm.on_locks_ready();
            LRESULT(0)
        }
        WM_TASKMGR_RELOAD_THEME => {
            tm.reload_theme_from_config();
            LRESULT(0)
        }
        WM_DROPFILES => {
            tm.on_drop_files(HDROP(wparam.0 as *mut std::ffi::c_void));
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            if lparam.0 != 0 {
                let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
                tm.on_get_minmax_info(mmi);
            }
            LRESULT(0)
        }
        WM_WINDOWPOSCHANGING => {
            if lparam.0 != 0 {
                let wp = &mut *(lparam.0 as *mut WINDOWPOS);
                tm.on_window_pos_changing(wp);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_WINDOWPOSCHANGED => {
            if lparam.0 != 0 {
                let wp = &*(lparam.0 as *const WINDOWPOS);
                tm.on_window_pos_changed(wp);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SETCURSOR => {
            if tm.on_set_cursor() {
                return LRESULT(1);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SIZE => {
            let is_min = wparam.0 as u32 == SIZE_MINIMIZED;
            if let Some(eng) = &tm.engine {
                eng.set_minimized(is_min);
            }
            if is_min {
                tm.stop_lazy_timer();
                tm.surface = None;
                tm.chrome_backdrop = None;
                trim_working_set();
            } else if !tm.in_internal_present {
                tm.render();
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_LAZY_ICONS {
                tm.render();
            } else if wparam.0 == TIMER_TOAST_CLEAR {
                let _ = KillTimer(hwnd, TIMER_TOAST_CLEAR);
                if let Some((_, ts)) = &tm.toast {
                    if ts.elapsed() >= Duration::from_secs(3) {
                        tm.toast = None;
                        tm.render();
                    }
                }
            } else if wparam.0 == TIMER_SAVE_BOUNDS {
                let _ = KillTimer(hwnd, TIMER_SAVE_BOUNDS);
                tm.save_window_size_to_config();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            tm.on_mouse_move(x, y);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            tm.tracking_mouse = false;
            tm.hover_resize_edges = 0;
            if tm.hovered.is_some() || tm.perf_hover.is_some() {
                tm.hovered = None;
                tm.perf_hover = None;
                tm.render();
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            tm.on_mouse_wheel(delta);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            tm.on_lbutton_down(x, y);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            tm.on_lbutton_up(x, y);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            tm.on_rbutton_up(x, y);
            LRESULT(0)
        }
        WM_CHAR => {
            tm.on_char(wparam.0 as u32);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            tm.on_key_down(wparam.0 as u16);
            LRESULT(0)
        }
        WM_CLOSE => {
            tm.close_and_flush();
            LRESULT(0)
        }
        WM_DESTROY => {
            tm.stop_lazy_timer();
            let _ = KillTimer(hwnd, TIMER_TOAST_CLEAR);
            let _ = KillTimer(hwnd, TIMER_SAVE_BOUNDS);
            tm.engine = None;
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
