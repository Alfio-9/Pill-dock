mod input;
mod items;
mod layout;
mod render;

use crate::core::config::{
    AccentColor, AltTabConfig, AltTabStyle, AppearanceConfig, AutoHideMode, BackgroundStyle,
    BehaviorConfig, ClockFormat, DockClickAction, DockConfig, IndicatorStyle, MusicCardConfig,
    MusicCardCorner, MusicPosition, NotchStyle, PerchHeaderLayout, QuickLookConfig,
    RadialMenuConfig, StartMenuConfig, StickyNoteConfig, SurfaceMode, TaskMgrConfig, ThemePreset,
    TopIslandConfig, TopIslandMode, TopIslandPosition, TrayExpandStyle, TrayPosition,
};
use crate::core::layered::{trim_working_set, LayeredSurface};
use crate::core::win_utils::{
    apply_resize_cursor, apply_resize_drag, hit_test_resize_edges, is_alt_pressed, RESIZE_BOTTOM,
    RESIZE_RIGHT,
};
use crate::system::windows_tracker::launch_app;
use items::{ActionId, BgTarget, SegId, ToggleId};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DCRenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetWindowLongPtrW, LoadCursorW, PostMessageW,
    RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CREATESTRUCTW, GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE,
    SW_SHOW, WM_APP, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCCREATE, WM_SETCURSOR, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

pub const WM_SETTINGS_CHANGED: u32 = WM_APP + 20;
pub const WM_SETTINGS_TEST_NOTIF: u32 = WM_APP + 21;
pub const WM_SETTINGS_REFRESH_WALLPAPER: u32 = WM_APP + 22;

const DEFAULT_PANEL_W: i32 = 840;
const DEFAULT_PANEL_H: i32 = 640;
const MIN_PANEL_W: i32 = 680;
const MIN_PANEL_H: i32 = 480;
const MAX_PANEL_W: i32 = 1280;
const MAX_PANEL_H: i32 = 960;
const SHADOW_PAD: i32 = 16;
const SIDEBAR_W: f32 = 204.0;
const PAGE_HEADER_H: f32 = 72.0;
const CONTENT_TOP_OFF: f32 = PAGE_HEADER_H;
const RESIZE_GRAB: f32 = 8.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SettingsTab {
    Aspetto,
    Dock,
    Pillola,
    Start,
    Musica,
    Effetti,
    Strumenti,
    Sistema,
}

impl SettingsTab {
    pub(super) const ALL: [SettingsTab; 8] = [
        SettingsTab::Aspetto,
        SettingsTab::Dock,
        SettingsTab::Pillola,
        SettingsTab::Start,
        SettingsTab::Musica,
        SettingsTab::Effetti,
        SettingsTab::Strumenti,
        SettingsTab::Sistema,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Aspetto => "Aspetto & Temi",
            Self::Dock => "Dock",
            Self::Pillola => "Pillola",
            Self::Start => "Menu Start",
            Self::Musica => "Musica & Media",
            Self::Effetti => "Effetti & Focus",
            Self::Strumenti => "Strumenti",
            Self::Sistema => "Sistema",
        }
    }

    pub(super) fn subtitle(self) -> &'static str {
        match self {
            Self::Aspetto => "Temi pronti, colore d'accento e tinta dinamica dallo sfondo",
            Self::Dock => "Dimensioni, stile, comportamento e animazioni della barra inferiore",
            Self::Pillola => "Barra superiore, orologio, elementi rapidi, notifiche e stile Notch",
            Self::Start => "Aspetto, scorciatoia tasto Windows e sezioni del menu avvio",
            Self::Musica => "Card musicale, testi sincronizzati Live Lyrics e visualizzatore audio",
            Self::Effetti => "OSD, ingrandimento icone, bordo finestra attiva e oscuramento focus",
            Self::Strumenti => "Menu radiale, switcher Alt+Tab Glass, note desktop e timer",
            Self::Sistema => "Taskbar nativa, avvio con Windows, file di configurazione e ripristino",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SliderId {
    DockHeight,
    DockIconSize,
    DockItemWidth,
    DockBottomMargin,
    DockRoundness,
    DockOpacity,
    HideDelay,
    TopHeight,
    TopOpacity,
    MagScale,
    MagTilt,
    AudioVizIntensity,
    BorderThickness,
    BorderGlow,
    FocusDimmerOpacity,
    NoteWidth,
    NoteHeight,
    NoteFont,
    NoteOpacity,
    StartWidth,
    StartHeight,
    StartOpacity,
    NotifDuration,
    PerchScale,
    LiquidRefraction,
    WallpaperBoost,
    AltTabCardWidth,
    AltTabOpacity,
    RadialOpacity,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HitTarget {
    CloseBtn,
    SidebarTab(SettingsTab),
    Toggle(ToggleId),
    Segmented(SegId, usize),
    BgMode(BgTarget, usize),
    BgSwatch(BgTarget, usize),
    AccentSwatch(usize),
    Slider(SliderId),
    RadialPrev(usize),
    RadialNext(usize),
    RadialBrowse(usize),
    Action(ActionId),
    Scrollbar,
}

pub struct SettingsWindow {
    pub hwnd: HWND,
    owner_hwnd: HWND,
    rt: ID2D1DCRenderTarget,
    brand_fmt: IDWriteTextFormat,
    page_title_fmt: IDWriteTextFormat,
    section_fmt: IDWriteTextFormat,
    label_fmt: IDWriteTextFormat,
    desc_fmt: IDWriteTextFormat,
    val_fmt: IDWriteTextFormat,
    center_fmt: IDWriteTextFormat,
    sidebar_fmt: IDWriteTextFormat,
    surface: Option<LayeredSurface>,

    pub config: DockConfig,
    tab: SettingsTab,
    scroll_y: f32,
    autostart: bool,
    visible: bool,
    pos_x: i32,
    pos_y: i32,
    panel_w: i32,
    panel_h: i32,

    dragging_window: bool,
    drag_offset_x: i32,
    drag_offset_y: i32,
    resizing_edges: u8,
    hover_resize_edges: u8,
    resize_start_mouse: POINT,
    resize_start_x: i32,
    resize_start_y: i32,
    resize_start_w: i32,
    resize_start_h: i32,
    active_slider: Option<SliderId>,
    dragging_scrollbar: bool,
    scrollbar_grab_offset: f32,
    hover_target: Option<HitTarget>,
    cursor_local: Option<(f32, f32)>,
    tracking_mouse: bool,
    confirm_reset: bool,

    dock_bg_edit_right: bool,
    top_bg_edit_right: bool,
    start_bg_edit_right: bool,
    radial_bg_edit_right: bool,
}

impl SettingsWindow {
    pub fn new(
        hinstance: HINSTANCE,
        owner_hwnd: HWND,
        rt: ID2D1DCRenderTarget,
        dwrite: &IDWriteFactory,
        config: DockConfig,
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

        let brand_fmt =
            make_fmt(17.0, DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let page_title_fmt =
            make_fmt(19.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let section_fmt =
            make_fmt(12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let label_fmt =
            make_fmt(13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let desc_fmt =
            make_fmt(11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let val_fmt =
            make_fmt(11.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let center_fmt =
            make_fmt(12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let sidebar_fmt =
            make_fmt(13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;

        let mut win = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            owner_hwnd,
            rt,
            brand_fmt,
            page_title_fmt,
            section_fmt,
            label_fmt,
            desc_fmt,
            val_fmt,
            center_fmt,
            sidebar_fmt,
            surface: None,
            config,
            tab: SettingsTab::Aspetto,
            scroll_y: 0.0,
            autostart: is_autostart_enabled(),
            visible: false,
            pos_x: 200,
            pos_y: 160,
            panel_w: DEFAULT_PANEL_W,
            panel_h: DEFAULT_PANEL_H,
            dragging_window: false,
            drag_offset_x: 0,
            drag_offset_y: 0,
            resizing_edges: 0,
            hover_resize_edges: 0,
            resize_start_mouse: POINT::default(),
            resize_start_x: 0,
            resize_start_y: 0,
            resize_start_w: DEFAULT_PANEL_W,
            resize_start_h: DEFAULT_PANEL_H,
            active_slider: None,
            dragging_scrollbar: false,
            scrollbar_grab_offset: 0.0,
            hover_target: None,
            cursor_local: None,
            tracking_mouse: false,
            confirm_reset: false,
            dock_bg_edit_right: false,
            top_bg_edit_right: false,
            start_bg_edit_right: false,
            radial_bg_edit_right: false,
        });

        unsafe {
            let class_name = w!("PillDockSettingsClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(settings_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *win as *mut SettingsWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class_name,
                w!("Impostazioni PillDock"),
                WS_POPUP,
                0,
                0,
                DEFAULT_PANEL_W + SHADOW_PAD * 2,
                DEFAULT_PANEL_H + SHADOW_PAD * 2,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            win.hwnd = hwnd;
        }

        Ok(win)
    }

    pub fn open(&mut self, cfg: DockConfig, monitor_rect: RECT) {
        self.config = cfg;
        self.autostart = is_autostart_enabled();
        self.scroll_y = 0.0;
        self.hover_target = None;
        self.cursor_local = None;
        self.confirm_reset = false;
        self.dragging_scrollbar = false;

        let mon_w = monitor_rect.right - monitor_rect.left;
        let mon_h = monitor_rect.bottom - monitor_rect.top;
        self.panel_w = self.panel_w.clamp(MIN_PANEL_W, (mon_w - 40).max(MIN_PANEL_W).min(MAX_PANEL_W));
        self.panel_h = self.panel_h.clamp(MIN_PANEL_H, (mon_h - 40).max(MIN_PANEL_H).min(MAX_PANEL_H));
        self.pos_x = monitor_rect.left + (mon_w - self.panel_w) / 2 - SHADOW_PAD;
        self.pos_y = monitor_rect.top + (mon_h - self.panel_h) / 2 - SHADOW_PAD;
        self.surface = None;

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

    pub fn close(&mut self) {
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.dragging_window = false;
            self.resizing_edges = 0;
            self.hover_resize_edges = 0;
            self.active_slider = None;
            self.dragging_scrollbar = false;
            self.hover_target = None;
            self.cursor_local = None;
            self.confirm_reset = false;
            self.tracking_mouse = false;
            self.surface = None;
            trim_working_set();
        }
    }

    pub fn render_now(&mut self) {
        if self.visible {
            self.render();
        }
    }

    pub fn sync_external_config(&mut self, cfg: &DockConfig) {
        self.config = cfg.clone();
        if self.visible {
            self.render();
        }
    }

    pub(super) fn content_bot_off(&self) -> f32 {
        self.panel_h as f32 - 16.0
    }

    pub(super) fn viewport_h(&self) -> f32 {
        (self.content_bot_off() - CONTENT_TOP_OFF).max(120.0)
    }

    pub(super) fn notify_owner(&self, save: bool) {
        self.notify_owner_code(if save { 1 } else { 0 });
    }

    pub(super) fn notify_owner_reset(&self) {
        self.notify_owner_code(2);
    }

    fn notify_owner_code(&self, code: usize) {
        crate::ui::chrome::set_global_surface_cfg(self.config.appearance.surface_cfg());
        unsafe {
            let _ = PostMessageW(self.owner_hwnd, WM_SETTINGS_CHANGED, WPARAM(code), LPARAM(0));
        }
    }

    pub(super) fn ensure_mouse_leave_tracking(&mut self) {
        if !self.tracking_mouse {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
            self.tracking_mouse = true;
        }
    }
}

pub(super) fn pick_file_dialog(owner: HWND) -> Option<String> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filters = [
            COMDLG_FILTERSPEC {
                pszName: w!("App e collegamenti (*.exe;*.lnk)"),
                pszSpec: w!("*.exe;*.lnk"),
            },
            COMDLG_FILTERSPEC {
                pszName: w!("Tutti i file (*.*)"),
                pszSpec: w!("*.*"),
            },
        ];
        let _ = dialog.SetFileTypes(&filters);
        let _ = dialog.SetTitle(w!("Scegli app o file per lo spicchio"));
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const _));
        path
    }
}

fn is_autostart_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let exists = RegQueryValueExW(hkey, w!("PillDock"), None, None, None, None).is_ok();
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub(super) fn set_autostart_enabled(enable: bool) {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .is_err()
        {
            return;
        }
        if enable {
            if let Ok(exe) = std::env::current_exe() {
                let val = format!("\"{}\"", exe.to_string_lossy());
                let wide: Vec<u16> = OsStr::new(&val)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                let bytes =
                    std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
                let _ = RegSetValueExW(hkey, w!("PillDock"), 0, REG_SZ, Some(bytes));
            }
        } else {
            let _ = RegDeleteValueW(hkey, w!("PillDock"));
        }
        let _ = RegCloseKey(hkey);
        let _ = PCWSTR::null();
    }
}

unsafe extern "system" fn settings_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let win = &mut *ptr;

    match msg {
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            win.on_left_down(x, y);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            win.on_mouse_move(x, y);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            win.on_left_up();
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            win.on_mouse_leave();
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            win.on_mouse_wheel(delta);
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if win.on_set_cursor() {
                return LRESULT(1);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                win.close();
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
