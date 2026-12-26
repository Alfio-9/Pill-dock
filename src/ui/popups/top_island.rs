use crate::core::config::{
    AccentColor, BackgroundStyle, ClockFormat, TopIslandConfig, TopIslandMode, TopIslandPosition,
    TrayExpandStyle, TrayPosition,
};
use crate::ui::popups::control_center::{
    read_battery_status, TOP_CMD_OPEN_SETTINGS, TOP_CMD_TOGGLE_CALENDAR, TOP_CMD_TOGGLE_CC,
    TOP_CMD_TOGGLE_MUTE, TOP_CMD_TOGGLE_TIMER, TOP_CMD_TOGGLE_WEATHER, TOP_CMD_VOL_DOWN,
    TOP_CMD_VOL_UP, WM_TOP_ISLAND_CMD,
};
use crate::core::icons::IconCache;
use crate::core::layered::{trim_working_set, LayeredSurface};
use crate::system::lyrics::LyricsSnapshot;
use crate::system::net_bt::list_bluetooth_devices;
use crate::system::sys_monitor::{SysMonitor, WeatherData, WeatherKind, WeatherService};
use crate::ui::popups::timer_popup::TimerSnapshot;
use crate::system::tray_apps::{list_running_tray_apps, terminate_process_by_pid, BgTrayApp};
use crate::system::windows_tracker::{is_fullscreen_active, is_game_active, launch_app};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SYSTEMTIME, WPARAM};
use windows::Win32::Storage::FileSystem::GetLogicalDrives;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, GetCursorPos,
    GetWindowLongPtrW, KillTimer, LoadCursorW, PostMessageW, RegisterClassW, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, TrackPopupMenu, CREATESTRUCTW,
    GWLP_USERDATA, HWND_TOPMOST, IDC_HAND, MF_SEPARATOR, MF_STRING, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const TIMER_TOP_ANIM: usize = 1;
const BASE_W: i32 = 440;
const COMPACT_W: f32 = 216.0;
const COMPACT_H: f32 = 36.0;
const TRAY_SLOT_W: f32 = 36.0;
const V_TRAY_W: f32 = 204.0;
const V_TRAY_ROW_H: f32 = 38.0;
const V_TRAY_GAP: f32 = 8.0;
const SHADOW_PAD: i32 = 10;

const CMD_BG_OPEN: usize = 3001;
const CMD_BG_KILL: usize = 3002;

#[derive(Clone, Copy, PartialEq, Eq)]
enum EventKind {
    ChargerOn,
    ChargerOff,
    BluetoothOn,
    BluetoothOff,
    UsbOn,
    UsbOff,
    TimerDone,
    WinNotification,
}

#[derive(Clone)]
struct IslandEvent {
    kind: EventKind,
    title: String,
    started: Instant,
    duration_ms: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TopHit {
    ExpandTray,
    TrayApp(usize),
    ControlCenter,
    Volume,
    Clock,
    Weather,
    Timer,
    Collapse,
}

#[derive(Clone, Copy)]
struct TopLayout {
    compact_w: f32,
    full_w: f32,
    clock_w: f32,
    clock_cx_full: f32,
    tray_x: Option<f32>,
    cc_x: f32,
    vol_x: Option<f32>,
    left_div_x: f32,
    weather_x: Option<f32>,
    timer_x: Option<f32>,
    timer_w: f32,
    sys_div_x: Option<f32>,
    sys_x: Option<f32>,
    right_div_off: Option<f32>, // distance from right edge of pill body (excluding right_extra)
    bat_off: Option<f32>,       // distance from right edge of pill body
    bat_pct_off: Option<f32>,   // distance from right edge of pill body
    collapse_off: Option<f32>,
    tray_right_off: Option<f32>, // distance from right edge of pill body when tray is on Right
}

pub struct TopIslandWindow {
    pub hwnd: HWND,
    owner_hwnd: HWND,
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    rt: ID2D1DCRenderTarget,
    clock_fmt: IDWriteTextFormat,
    pct_fmt: IDWriteTextFormat,
    tray_name_fmt: IDWriteTextFormat,
    lyric_fmt: IDWriteTextFormat,
    surface: Option<LayeredSurface>,

    icon_cache: IconCache,
    bitmap_cache: HashMap<String, ID2D1Bitmap>,
    bg_apps: Vec<BgTrayApp>,

    visible: bool,
    tray_expanded: bool,
    cc_open: bool,
    hovered: Option<TopHit>,
    tracking_mouse: bool,

    last_clock_str: String,
    battery_pct: i32,
    charging: bool,
    muted: bool,
    bg_style: BackgroundStyle,
    bg_style_end: Option<BackgroundStyle>,
    bg_opacity: f32,
    position: TopIslandPosition,
    clock_format: ClockFormat,
    show_seconds: bool,
    show_battery: bool,
    show_battery_pct: bool,
    show_volume: bool,
    show_tray_btn: bool,
    tray_expand_style: TrayExpandStyle,
    tray_position: TrayPosition,
    show_sys_monitor: bool,
    show_weather: bool,
    show_collapse_btn: bool,
    show_timer_btn: bool,
    timer_snap: TimerSnapshot,
    accent: AccentColor,
    sys_monitor: SysMonitor,
    weather: WeatherService,
    last_weather: Option<WeatherData>,
    events_initialized: bool,
    prev_drives_mask: u32,
    prev_bt_connected: HashSet<String>,
    last_bt_check: Instant,
    active_event: Option<IslandEvent>,

    monitor_rect: RECT,
    pill_w: i32,
    pill_h: i32,
    pos_x: i32,
    pos_y: i32,
    last_fs_hover: Option<Instant>,
    collapse_cooldown: Option<Instant>,

    // Smooth slide-in/out, compact-to-full Dynamic Island morph & elastic `<` tray expansion
    target_hidden: bool,
    hide_progress: f32,
    target_expanded: bool,
    expand_progress: f32,
    display_extra: f32,
    extra_vel: f32,
    display_drop: f32,
    drop_vel: f32,
    anim_running: bool,

    // Live Lyrics state (pre-encoded UTF-16 & cached text width -> zero per-frame allocations)
    lyric_active: bool,
    lyric_track_key: String,
    lyric_line_idx: usize,
    lyric_wide: Vec<u16>,
    lyric_prev_wide: Vec<u16>,
    lyric_text_w: f32,
    lyric_anim: f32,
    lyric_marquee_x: f32,
    lyric_marquee_pause: f32,
}

impl TopIslandWindow {
    pub fn new(
        hinstance: HINSTANCE,
        owner_hwnd: HWND,
        d2d_factory: ID2D1Factory,
        rt: ID2D1DCRenderTarget,
        dwrite: &IDWriteFactory,
    ) -> windows::core::Result<Box<Self>> {
        let clock_fmt = unsafe {
            let f = dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                16.5,
                w!("it-IT"),
            )?;
            let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            f
        };

        let pct_fmt = unsafe {
            let f = dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                13.0,
                w!("it-IT"),
            )?;
            let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            f
        };

        let tray_name_fmt = unsafe {
            let f = dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                13.5,
                w!("it-IT"),
            )?;
            let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            f
        };

        let lyric_fmt = unsafe {
            let f = dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                14.5,
                w!("it-IT"),
            )?;
            let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            f
        };

        let mut top = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            owner_hwnd,
            d2d_factory,
            dwrite_factory: dwrite.clone(),
            rt,
            clock_fmt,
            pct_fmt,
            tray_name_fmt,
            lyric_fmt,
            surface: None,
            icon_cache: IconCache::new(),
            bitmap_cache: HashMap::new(),
            bg_apps: Vec::new(),
            visible: false,
            tray_expanded: false,
            cc_open: false,
            hovered: None,
            tracking_mouse: false,
            last_clock_str: String::new(),
            battery_pct: 100,
            charging: true,
            muted: false,
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            bg_opacity: 0.88,
            position: TopIslandPosition::Center,
            clock_format: ClockFormat::Full24h,
            show_seconds: true,
            show_battery: true,
            show_battery_pct: false,
            show_volume: true,
            show_tray_btn: true,
            tray_expand_style: TrayExpandStyle::Horizontal,
            tray_position: TrayPosition::Left,
            show_sys_monitor: true,
            show_weather: true,
            show_collapse_btn: true,
            show_timer_btn: true,
            timer_snap: TimerSnapshot {
                active: false,
                running: false,
                remaining_secs: 0,
                total_secs: 0,
            },
            accent: AccentColor::Ice,
            sys_monitor: SysMonitor::new(),
            weather: WeatherService::new(),
            last_weather: None,
            events_initialized: false,
            prev_drives_mask: unsafe { GetLogicalDrives() },
            prev_bt_connected: HashSet::new(),
            last_bt_check: Instant::now(),
            active_event: None,
            monitor_rect: RECT::default(),
            pill_w: COMPACT_W as i32,
            pill_h: 58,
            pos_x: 0,
            pos_y: 0,
            last_fs_hover: None,
            collapse_cooldown: None,
            target_hidden: false,
            hide_progress: 1.0, // starts tucked up and slides in smoothly on launch!
            target_expanded: false,
            expand_progress: 0.0,
            display_extra: 0.0,
            extra_vel: 0.0,
            display_drop: 0.0,
            drop_vel: 0.0,
            anim_running: false,
            lyric_active: false,
            lyric_track_key: String::new(),
            lyric_line_idx: usize::MAX,
            lyric_wide: Vec::new(),
            lyric_prev_wide: Vec::new(),
            lyric_text_w: 0.0,
            lyric_anim: 1.0,
            lyric_marquee_x: 0.0,
            lyric_marquee_pause: 0.0,
        });

        unsafe {
            let class_name = w!("PillDockTopIslandClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(top_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *top as *mut TopIslandWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                class_name,
                w!("PillDock Top"),
                WS_POPUP,
                0,
                0,
                BASE_W + SHADOW_PAD * 2,
                58 + SHADOW_PAD * 2,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            top.hwnd = hwnd;
        }

        Ok(top)
    }

    fn compute_layout(&self) -> TopLayout {
        let tray_on_left = self.show_tray_btn && self.tray_position == TrayPosition::Left;
        let tray_on_right = self.show_tray_btn && self.tray_position == TrayPosition::Right;
        let mut x = 14.0_f32;
        let tray_x = if tray_on_left {
            let p = x;
            x += 34.0;
            Some(p)
        } else {
            None
        };
        let cc_x = x;
        x += 44.0;
        let vol_x = if self.show_volume {
            let p = x;
            x += 40.0;
            Some(p)
        } else {
            None
        };
        let left_div_x = x + 4.0;
        x += 12.0;

        let clock_w = match self.clock_format {
            ClockFormat::Full24h => {
                if self.show_seconds { 196.0 } else { 166.0 }
            }
            ClockFormat::Full12h => {
                if self.show_seconds { 222.0 } else { 192.0 }
            }
            ClockFormat::TimeOnly24h => {
                if self.show_seconds { 102.0 } else { 76.0 }
            }
        };
        let clock_cx_full = x + clock_w * 0.5;
        x += clock_w + 6.0;

        let weather_x = if self.show_weather && self.last_weather.is_some() {
            let p = x + 4.0;
            x += 64.0;
            Some(p)
        } else {
            None
        };

        let (timer_x, timer_w) = if self.show_timer_btn || self.timer_snap.active {
            let p = x + 2.0;
            let w = if self.timer_snap.active { 78.0 } else { 32.0 };
            x += w + 4.0;
            (Some(p), w)
        } else {
            (None, 0.0)
        };

        let (sys_div_x, sys_x) = if self.show_sys_monitor {
            let d = x + 2.0;
            let p = x + 10.0;
            x += 174.0;
            (Some(d), Some(p))
        } else {
            (None, None)
        };

        let tray_r_w = if tray_on_right { 34.0 } else { 0.0 };
        let col_w = if self.show_collapse_btn { 38.0 } else { 0.0 };
        let (right_div_off, bat_off, bat_pct_off, right_extra) = if self.show_battery {
            let pct_w = if self.show_battery_pct { 42.0 } else { 0.0 };
            let r_w = 12.0 + 36.0 + pct_w + col_w + 10.0 + tray_r_w;
            (
                Some(r_w - 4.0),
                Some(r_w - 14.0),
                if self.show_battery_pct {
                    Some(r_w - 46.0)
                } else {
                    None
                },
                r_w,
            )
        } else {
            (
                None,
                None,
                None,
                (if self.show_collapse_btn { 44.0 } else { 14.0 }) + tray_r_w,
            )
        };

        let full_w = x + right_extra;
        let compact_extra = if self.timer_snap.active { 74.0 } else { 0.0 };
        let base_compact_w = (clock_w + 28.0 + compact_extra).max(116.0);
        let compact_w = if self.lyric_active && self.active_event.is_none() {
            (self.lyric_text_w + 58.0).clamp(240.0, 420.0)
        } else {
            base_compact_w
        };
        TopLayout {
            compact_w,
            full_w,
            clock_w,
            clock_cx_full,
            tray_x,
            cc_x,
            vol_x,
            left_div_x,
            weather_x,
            timer_x,
            timer_w,
            sys_div_x,
            sys_x,
            right_div_off,
            bat_off,
            bat_pct_off,
            collapse_off: if self.show_collapse_btn {
                Some(30.0 + tray_r_w)
            } else {
                None
            },
            tray_right_off: if tray_on_right { Some(46.0) } else { None },
        }
    }

    pub fn anchor_center_x(&self) -> i32 {
        let mon_w = self.monitor_rect.right - self.monitor_rect.left;
        let layout = self.compute_layout();
        let half = (self.pill_w.max(layout.compact_w as i32)) / 2;
        match self.position {
            TopIslandPosition::Left => self.monitor_rect.left + 14 + half,
            TopIslandPosition::Center => self.monitor_rect.left + mon_w / 2,
            TopIslandPosition::Right => self.monitor_rect.right - 14 - half,
        }
    }

    pub fn bottom_y(&self) -> i32 {
        self.monitor_rect.top + 8 + self.pill_h
    }

    pub fn set_cc_open(&mut self, open: bool) {
        if self.cc_open != open {
            self.cc_open = open;
            if self.visible {
                self.render();
            }
        }
    }

    pub fn current_weather(&self) -> Option<WeatherData> {
        self.last_weather.clone()
    }

    /// Updates the weather cache without showing or polling the Classic Top Island UI
    /// (used when PixelPerch notch style is active so weather is never duplicated).
    pub fn poll_weather_only(&mut self, show_weather: bool, city: &str) {
        self.weather.poll(show_weather, city);
        self.last_weather = self.weather.current();
    }

    /// Immediately hides the Classic Top Island and frees its DIB surface when switching notch style.
    pub fn force_hide(&mut self) {
        self.target_hidden = true;
        self.hide_progress = 1.0;
        self.hide();
    }

    pub fn refresh_weather(&mut self) {
        self.weather.force_refresh();
    }

    pub fn set_timer_state(&mut self, snap: TimerSnapshot, finished: bool, accent: AccentColor) {
        let changed = snap != self.timer_snap || accent != self.accent;
        self.timer_snap = snap;
        self.accent = accent;
        if finished {
            self.active_event = Some(IslandEvent {
                kind: EventKind::TimerDone,
                title: "Timer terminato!".to_string(),
                started: Instant::now(),
                duration_ms: 4200,
            });
            self.ensure_anim_timer();
        }
        if (changed || finished) && self.visible {
            self.render();
        }
    }

    /// Updates the live synchronized lyric line displayed in Compact mode.
    /// Pre-encodes UTF-16 and measures width only when the line changes (zero per-frame allocs).
    pub fn set_live_lyrics(
        &mut self,
        enabled: bool,
        is_playing: bool,
        snap: Option<&LyricsSnapshot>,
        accent: AccentColor,
    ) {
        self.accent = accent;
        if let Some(ls) = snap.filter(|s| enabled && is_playing && !s.current.is_empty()) {
            let line_changed = !self.lyric_active
                || self.lyric_track_key != ls.track_key
                || self.lyric_line_idx != ls.line_index;
            if line_changed {
                if self.lyric_active && self.lyric_track_key == ls.track_key {
                    std::mem::swap(&mut self.lyric_prev_wide, &mut self.lyric_wide);
                } else {
                    self.lyric_prev_wide.clear();
                }
                self.lyric_wide.clear();
                self.lyric_wide
                    .extend(OsStr::new(&ls.current).encode_wide());
                self.lyric_text_w = self.measure_lyric_width(&self.lyric_wide);
                self.lyric_track_key.clear();
                self.lyric_track_key.push_str(&ls.track_key);
                self.lyric_line_idx = ls.line_index;
                self.lyric_active = true;
                self.lyric_anim = 0.0;
                self.lyric_marquee_x = 0.0;
                self.lyric_marquee_pause = 0.80;
                self.ensure_anim_timer();
                if self.visible && self.expand_progress < 0.35 {
                    self.render();
                }
            }
        } else if self.lyric_active {
            self.lyric_active = false;
            self.lyric_track_key.clear();
            self.lyric_line_idx = usize::MAX;
            self.lyric_wide.clear();
            self.lyric_prev_wide.clear();
            self.lyric_text_w = 0.0;
            self.lyric_anim = 1.0;
            self.lyric_marquee_x = 0.0;
            if self.visible {
                self.render();
            }
        }
    }

    fn measure_lyric_width(&self, wide: &[u16]) -> f32 {
        if wide.is_empty() {
            return 0.0;
        }
        unsafe {
            if let Ok(layout) =
                self.dwrite_factory
                    .CreateTextLayout(wide, &self.lyric_fmt, 4000.0, 40.0)
            {
                let mut m = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    return m.widthIncludingTrailingWhitespace;
                }
            }
        }
        (wide.len() as f32) * 8.2
    }

    /// Shows a Windows notification banner inside the Top Island with smooth animation.
    pub fn show_notification(&mut self, text: String, duration_ms: u64, accent: AccentColor) {
        self.accent = accent;
        self.active_event = Some(IslandEvent {
            kind: EventKind::WinNotification,
            title: text,
            started: Instant::now(),
            duration_ms: duration_ms.clamp(2000, 12000),
        });
        self.ensure_anim_timer();
        if self.visible {
            self.render();
        }
    }

    pub fn poll(
        &mut self,
        cfg: &TopIslandConfig,
        hide_delay_ms: u64,
        hide_on_fullscreen: bool,
        island_events_enabled: bool,
        muted: bool,
        ignore_hwnds: &[HWND],
        monitor_rect: RECT,
    ) {
        self.monitor_rect = monitor_rect;
        let new_h = cfg.height.clamp(42, 72);
        let style_changed = new_h != self.pill_h
            || cfg.bg_style != self.bg_style
            || cfg.bg_style_end != self.bg_style_end
            || (cfg.bg_opacity - self.bg_opacity).abs() > 0.005
            || cfg.position != self.position
            || cfg.clock_format != self.clock_format
            || cfg.show_seconds != self.show_seconds
            || cfg.show_battery != self.show_battery
            || cfg.show_battery_pct != self.show_battery_pct
            || cfg.show_volume != self.show_volume
            || cfg.show_tray_btn != self.show_tray_btn
            || cfg.tray_expand_style != self.tray_expand_style
            || cfg.tray_position != self.tray_position
            || cfg.show_sys_monitor != self.show_sys_monitor
            || cfg.show_weather != self.show_weather
            || cfg.show_collapse_btn != self.show_collapse_btn
            || cfg.show_timer_btn != self.show_timer_btn;
        self.pill_h = new_h;
        self.bg_style = cfg.bg_style;
        self.bg_style_end = cfg.bg_style_end;
        self.bg_opacity = cfg.bg_opacity;
        self.position = cfg.position;
        self.clock_format = cfg.clock_format;
        self.show_seconds = cfg.show_seconds;
        self.show_battery = cfg.show_battery;
        self.show_battery_pct = cfg.show_battery_pct;
        self.show_volume = cfg.show_volume;
        self.show_tray_btn = cfg.show_tray_btn;
        if cfg.tray_expand_style != self.tray_expand_style
            || cfg.tray_position != self.tray_position
        {
            self.tray_expand_style = cfg.tray_expand_style;
            self.tray_position = cfg.tray_position;
            self.tray_expanded = false;
            self.display_extra = 0.0;
            self.extra_vel = 0.0;
            self.display_drop = 0.0;
            self.drop_vel = 0.0;
        }
        self.show_sys_monitor = cfg.show_sys_monitor;
        self.show_weather = cfg.show_weather;
        self.show_collapse_btn = cfg.show_collapse_btn;
        self.show_timer_btn = cfg.show_timer_btn;
        if !self.show_tray_btn && self.tray_expanded {
            self.tray_expanded = false;
            self.display_extra = 0.0;
            self.extra_vel = 0.0;
        }
        if !cfg.enabled {
            self.set_target_hidden(true);
            return;
        }

        // 1. Game Mode: completely locked hidden even if mouse touches top edge.
        // 2. Non-game Fullscreen OR FullAutoHide: slides completely up, slides down full on top-edge hover.
        // 3. CompactClock: always shows compact Date & Clock pill, morphs into full pill on hover!
        // 4. AlwaysFull: always shows full pill.
        let mut pt = POINT::default();
        let cursor_ok = unsafe { GetCursorPos(&mut pt) }.is_ok();
        let cx = self.anchor_center_x();
        let in_cooldown = self
            .collapse_cooldown
            .map(|t| t.elapsed().as_millis() < 600)
            .unwrap_or(false);
        if !in_cooldown {
            self.collapse_cooldown = None;
        }

        let (pct, chg) = read_battery_status();

        // Detect Dynamic Island System Events (Charger / USB / Bluetooth)
        let mut event_changed = false;
        if let Some(ev) = &self.active_event {
            if ev.started.elapsed().as_millis() >= ev.duration_ms as u128 {
                self.active_event = None;
                event_changed = true;
            }
        }
        if !self.events_initialized {
            self.events_initialized = true;
            self.charging = chg;
            self.prev_drives_mask = unsafe { GetLogicalDrives() };
            if island_events_enabled {
                for d in list_bluetooth_devices() {
                    if d.connected {
                        self.prev_bt_connected.insert(d.name);
                    }
                }
            }
        } else if island_events_enabled {
            if chg != self.charging {
                let ev = if chg {
                    IslandEvent {
                        kind: EventKind::ChargerOn,
                        title: format!("In carica · {}%", pct),
                        started: Instant::now(),
                        duration_ms: 3200,
                    }
                } else {
                    IslandEvent {
                        kind: EventKind::ChargerOff,
                        title: format!("Batteria · {}%", pct),
                        started: Instant::now(),
                        duration_ms: 2800,
                    }
                };
                self.active_event = Some(ev);
                event_changed = true;
                self.ensure_anim_timer();
            }

            let cur_mask = unsafe { GetLogicalDrives() };
            if cur_mask != self.prev_drives_mask {
                let added = cur_mask & !self.prev_drives_mask;
                let removed = self.prev_drives_mask & !cur_mask;
                self.prev_drives_mask = cur_mask;
                if added != 0 {
                    let bit = added.trailing_zeros() as u8;
                    let letter = (b'A' + bit) as char;
                    self.active_event = Some(IslandEvent {
                        kind: EventKind::UsbOn,
                        title: format!("USB connessa ({}:)", letter),
                        started: Instant::now(),
                        duration_ms: 3200,
                    });
                    event_changed = true;
                    self.ensure_anim_timer();
                } else if removed != 0 {
                    let bit = removed.trailing_zeros() as u8;
                    let letter = (b'A' + bit) as char;
                    self.active_event = Some(IslandEvent {
                        kind: EventKind::UsbOff,
                        title: format!("USB rimossa ({}:)", letter),
                        started: Instant::now(),
                        duration_ms: 2800,
                    });
                    event_changed = true;
                    self.ensure_anim_timer();
                }
            }

            if self.last_bt_check.elapsed().as_millis() >= 2500 {
                self.last_bt_check = Instant::now();
                let mut cur_bt = HashSet::new();
                for d in list_bluetooth_devices() {
                    if d.connected {
                        cur_bt.insert(d.name);
                    }
                }
                if let Some(name) = cur_bt.difference(&self.prev_bt_connected).next() {
                    self.active_event = Some(IslandEvent {
                        kind: EventKind::BluetoothOn,
                        title: format!("Connesso · {}", name),
                        started: Instant::now(),
                        duration_ms: 3400,
                    });
                    event_changed = true;
                    self.ensure_anim_timer();
                } else if let Some(name) = self.prev_bt_connected.difference(&cur_bt).next() {
                    self.active_event = Some(IslandEvent {
                        kind: EventKind::BluetoothOff,
                        title: format!("Disconnesso · {}", name),
                        started: Instant::now(),
                        duration_ms: 2800,
                    });
                    event_changed = true;
                    self.ensure_anim_timer();
                }
                self.prev_bt_connected = cur_bt;
            }
        } else if let Some(ev) = &self.active_event {
            if ev.kind != EventKind::WinNotification && ev.kind != EventKind::TimerDone {
                self.active_event = None;
                event_changed = true;
            }
        }

        let has_event = self.active_event.is_some();

        let (should_hide, should_expand) =
            if hide_on_fullscreen && is_game_active(ignore_hwnds, monitor_rect) {
                self.last_fs_hover = None;
                (true, false)
            } else if has_event {
                (false, false)
            } else if cfg.mode == TopIslandMode::FullAutoHide
                || (hide_on_fullscreen && is_fullscreen_active(ignore_hwnds, monitor_rect))
            {
                let at_top_edge =
                    cursor_ok && pt.y <= monitor_rect.top + 8 && (pt.x - cx).abs() <= 240;
                let drop_ext = if self.display_drop > 4.0 {
                    self.display_drop as i32 + 16
                } else {
                    0
                };
                let over_top_bar = cursor_ok
                    && self.visible
                    && pt.y <= monitor_rect.top + self.pill_h + 26 + drop_ext
                    && (pt.x - cx).abs() <= self.pill_w / 2 + 44;

                if (!in_cooldown && (at_top_edge || over_top_bar)) || self.cc_open {
                    self.last_fs_hover = Some(Instant::now());
                    (false, true)
                } else {
                    let delay = hide_delay_ms.clamp(800, 3000) as u128;
                    let keep_alive = self
                        .last_fs_hover
                        .map(|t| t.elapsed().as_millis() < delay)
                        .unwrap_or(false);
                    if keep_alive {
                        (false, true)
                    } else {
                        self.last_fs_hover = None;
                        (true, false)
                    }
                }
            } else if cfg.mode == TopIslandMode::CompactClock {
                let half_w = if self.expand_progress > 0.5 {
                    self.pill_w / 2 + 36
                } else {
                    (COMPACT_W * 0.5) as i32 + 16
                };
                let drop_ext = if self.display_drop > 4.0 {
                    self.display_drop as i32 + 16
                } else {
                    0
                };
                let max_y = if self.expand_progress > 0.5 {
                    monitor_rect.top + self.pill_h + 24 + drop_ext
                } else {
                    monitor_rect.top + COMPACT_H as i32 + 16
                };
                let at_top_edge =
                    cursor_ok && pt.y <= monitor_rect.top + 6 && (pt.x - cx).abs() <= 140;
                let over_pill = cursor_ok && pt.y <= max_y && (pt.x - cx).abs() <= half_w;

                if (!in_cooldown && (at_top_edge || over_pill)) || self.cc_open {
                    self.last_fs_hover = Some(Instant::now());
                    (false, true)
                } else {
                    let delay = hide_delay_ms.clamp(800, 3000) as u128;
                    let keep_alive = self
                        .last_fs_hover
                        .map(|t| t.elapsed().as_millis() < delay)
                        .unwrap_or(false);
                    if keep_alive {
                        (false, true)
                    } else {
                        self.last_fs_hover = None;
                        (false, false)
                    }
                }
            } else {
                self.last_fs_hover = None;
                (false, true)
            };

        self.set_target_hidden(should_hide);
        self.set_target_expanded(should_expand);
        if should_hide && !self.visible {
            return;
        }

        self.weather.poll(self.show_weather, &cfg.weather_city);
        let cur_weather = if self.show_weather {
            self.weather.current()
        } else {
            None
        };
        let weather_changed = cur_weather != self.last_weather;
        self.last_weather = cur_weather;

        let sys_changed = if self.show_sys_monitor && self.expand_progress > 0.25 {
            self.sys_monitor.sample()
        } else {
            false
        };

        let now_str = format_italian_clock(cfg.clock_format, cfg.show_seconds);
        let changed = style_changed
            || event_changed
            || has_event
            || weather_changed
            || sys_changed
            || now_str != self.last_clock_str
            || pct != self.battery_pct
            || chg != self.charging
            || muted != self.muted
            || (!self.visible && !should_hide);

        self.last_clock_str = now_str;
        self.battery_pct = pct;
        self.charging = chg;
        self.muted = muted;

        if changed {
            self.render();
            if !self.visible && !should_hide {
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    let _ = SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                    );
                }
                self.visible = true;
                self.ensure_anim_timer();
            }
        }
    }

    fn set_target_hidden(&mut self, hide: bool) {
        if hide != self.target_hidden {
            self.target_hidden = hide;
            if !hide && !self.visible {
                self.hide_progress = 1.0;
                self.render();
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    let _ = SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                    );
                }
                self.visible = true;
            }
            self.ensure_anim_timer();
        }
    }

    fn set_target_expanded(&mut self, expanded: bool) {
        if expanded != self.target_expanded {
            self.target_expanded = expanded;
            if !expanded {
                self.tray_expanded = false;
                self.hovered = None;
            }
            self.ensure_anim_timer();
        }
    }

    fn ensure_anim_timer(&mut self) {
        if !self.anim_running {
            self.anim_running = true;
            unsafe {
                SetTimer(self.hwnd, TIMER_TOP_ANIM, 16, None);
            }
        }
    }

    fn stop_anim_timer(&mut self) {
        if self.anim_running {
            self.anim_running = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_TOP_ANIM);
            }
        }
    }

    fn tick_anim(&mut self) {
        let mut active = false;
        let mut needs_redraw = false;

        // 1. Vertical slide animation
        let target_h = if self.target_hidden { 1.0 } else { 0.0 };
        let diff_h = target_h - self.hide_progress;
        if diff_h.abs() > 0.004 {
            let speed = if self.target_hidden { 0.20 } else { 0.26 };
            self.hide_progress += diff_h * speed;
            active = true;
        } else {
            self.hide_progress = target_h;
        }

        // 2. Dynamic Island compact <-> full morph animation
        let target_exp = if self.target_expanded { 1.0 } else { 0.0 };
        let diff_exp = target_exp - self.expand_progress;
        if diff_exp.abs() > 0.004 {
            let speed = if self.target_expanded { 0.24 } else { 0.20 };
            self.expand_progress += diff_exp * speed;
            active = true;
            needs_redraw = true;
        } else if (self.expand_progress - target_exp).abs() > 0.0 {
            self.expand_progress = target_exp;
            if !self.target_expanded {
                self.bg_apps.clear();
                self.bitmap_cache.clear();
                trim_working_set();
            }
            needs_redraw = true;
        }

        // 3. Elastic horizontal `<` tray expand/collapse animation
        let target_extra = self.tray_extra_width();
        let diff_e = target_extra - self.display_extra;
        if diff_e.abs() > 0.35 || self.extra_vel.abs() > 0.12 {
            self.extra_vel = (self.extra_vel + diff_e * 0.25) * 0.66;
            self.display_extra = (self.display_extra + self.extra_vel).max(0.0);
            active = true;
            needs_redraw = true;
        } else if (self.display_extra - target_extra).abs() > 0.0 || self.extra_vel != 0.0 {
            self.display_extra = target_extra;
            self.extra_vel = 0.0;
            if !self.tray_expanded && self.display_drop <= 0.1 {
                self.bg_apps.clear();
                self.bitmap_cache.clear();
                trim_working_set();
            }
            needs_redraw = true;
        }

        // 3b. Elastic vertical `↓` tray dropdown animation
        let target_drop = self.tray_drop_height();
        let diff_d = target_drop - self.display_drop;
        if diff_d.abs() > 0.35 || self.drop_vel.abs() > 0.12 {
            self.drop_vel = (self.drop_vel + diff_d * 0.26) * 0.66;
            self.display_drop = (self.display_drop + self.drop_vel).max(0.0);
            active = true;
            needs_redraw = true;
        } else if (self.display_drop - target_drop).abs() > 0.0 || self.drop_vel != 0.0 {
            self.display_drop = target_drop;
            self.drop_vel = 0.0;
            if !self.tray_expanded && self.display_extra <= 0.1 {
                self.bg_apps.clear();
                self.bitmap_cache.clear();
                trim_working_set();
            }
            needs_redraw = true;
        }

        if self.active_event.is_some() {
            active = true;
            needs_redraw = true;
        }

        // 4. Live Lyrics fade/slide + smooth horizontal marquee (stops timer automatically when idle)
        if self.lyric_active && self.active_event.is_none() && self.expand_progress < 0.35 {
            if self.lyric_anim < 1.0 {
                self.lyric_anim = (self.lyric_anim + 0.10).min(1.0);
                active = true;
                needs_redraw = true;
            }
            let avail_w = (self.pill_w as f32 - 54.0).max(80.0);
            let overflow = self.lyric_text_w - avail_w;
            if overflow > 4.0 {
                if self.lyric_marquee_pause > 0.0 {
                    self.lyric_marquee_pause = (self.lyric_marquee_pause - 0.016).max(0.0);
                } else {
                    self.lyric_marquee_x += 0.65;
                    if self.lyric_marquee_x > overflow + 24.0 {
                        self.lyric_marquee_x = 0.0;
                        self.lyric_marquee_pause = 0.90;
                    }
                    needs_redraw = true;
                }
                active = true;
            }
        }

        if needs_redraw {
            self.render();
        } else if active {
            self.update_slide_pos();
        }

        if !active {
            self.stop_anim_timer();
            if self.target_hidden {
                self.hide();
            } else {
                self.update_slide_pos();
            }
        }
    }

    fn compute_y(&self) -> i32 {
        let base_y = self.monitor_rect.top + 8 - SHADOW_PAD;
        let slide_dist = (self.pill_h + SHADOW_PAD + 16) as f32;
        base_y - (slide_dist * self.hide_progress).round() as i32
    }

    fn update_slide_pos(&mut self) {
        self.pos_y = self.compute_y();
        if let Some(surf) = &self.surface {
            surf.present(self.hwnd, self.pos_x, self.pos_y);
        }
    }

    pub fn hide(&mut self) {
        self.stop_anim_timer();
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.tray_expanded = false;
            self.display_extra = 0.0;
            self.extra_vel = 0.0;
            self.display_drop = 0.0;
            self.drop_vel = 0.0;
            self.bg_apps.clear();
            self.surface = None;
            self.bitmap_cache.clear();
            trim_working_set();
        }
    }

    fn tray_extra_width(&self) -> f32 {
        if self.tray_expand_style == TrayExpandStyle::Horizontal
            && self.target_expanded
            && self.tray_expanded
            && !self.bg_apps.is_empty()
        {
            (self.bg_apps.len() as f32) * TRAY_SLOT_W + 6.0
        } else {
            0.0
        }
    }

    fn tray_drop_height(&self) -> f32 {
        if self.tray_expand_style == TrayExpandStyle::Vertical
            && self.target_expanded
            && self.tray_expanded
            && !self.bg_apps.is_empty()
        {
            (self.bg_apps.len().min(10) as f32) * V_TRAY_ROW_H + 12.0
        } else {
            0.0
        }
    }

    fn current_surface_width(&self) -> i32 {
        self.surface
            .as_ref()
            .map(|s| s.width)
            .unwrap_or(self.pill_w + SHADOW_PAD * 2)
    }

    fn pill_origin_x(&self) -> f32 {
        let layout = self.compute_layout();
        let event_mode = self.active_event.is_some() && !self.target_expanded;
        let t = self.expand_progress.clamp(0.0, 1.0);
        let anim_pw = if event_mode {
            320.0
        } else {
            layout.compact_w + (layout.full_w - layout.compact_w) * t + self.display_extra
        };
        let surf_w = self.current_surface_width() as f32;
        match self.position {
            TopIslandPosition::Left => SHADOW_PAD as f32,
            TopIslandPosition::Center => (surf_w - anim_pw) * 0.5,
            TopIslandPosition::Right => (surf_w - SHADOW_PAD as f32 - anim_pw).max(SHADOW_PAD as f32),
        }
    }

    fn hit_rects(&self) -> Vec<(TopHit, D2D_RECT_F)> {
        if self.expand_progress < 0.65 {
            return Vec::new();
        }
        let layout = self.compute_layout();
        let ox = self.pill_origin_x();
        let oy = SHADOW_PAD as f32;
        let ph = self.pill_h as f32;
        let extra = self.display_extra;
        let left_extra = if self.tray_position == TrayPosition::Left { extra } else { 0.0 };
        let right_extra = if self.tray_position == TrayPosition::Right { extra } else { 0.0 };
        let pw = layout.full_w + extra;
        let body_right = ox + pw - right_extra;

        let mut list = Vec::new();
        if let Some(tx) = layout.tray_x {
            list.push((
                TopHit::ExpandTray,
                D2D_RECT_F {
                    left: ox + tx - 2.0,
                    top: oy + 6.0,
                    right: ox + tx + 32.0,
                    bottom: oy + ph - 6.0,
                },
            ));
            if self.tray_expanded
                && self.tray_expand_style == TrayExpandStyle::Horizontal
                && self.display_extra > 8.0
            {
                for i in 0..self.bg_apps.len() {
                    let x = ox + tx + 34.0 + (i as f32) * TRAY_SLOT_W;
                    list.push((
                        TopHit::TrayApp(i),
                        D2D_RECT_F {
                            left: x,
                            top: oy + 7.0,
                            right: x + TRAY_SLOT_W - 2.0,
                            bottom: oy + ph - 7.0,
                        },
                    ));
                }
            } else if self.tray_expanded
                && self.tray_expand_style == TrayExpandStyle::Vertical
                && self.display_drop > 12.0
            {
                let vy = oy + ph + V_TRAY_GAP;
                for i in 0..self.bg_apps.len().min(10) {
                    let ry = vy + 6.0 + (i as f32) * V_TRAY_ROW_H;
                    list.push((
                        TopHit::TrayApp(i),
                        D2D_RECT_F {
                            left: ox + 10.0,
                            top: ry + 2.0,
                            right: ox + 4.0 + V_TRAY_W - 6.0,
                            bottom: ry + V_TRAY_ROW_H - 2.0,
                        },
                    ));
                }
            }
        }

        // Control Center 2-sliders button
        list.push((
            TopHit::ControlCenter,
            D2D_RECT_F {
                left: ox + left_extra + layout.cc_x,
                top: oy + 6.0,
                right: ox + left_extra + layout.cc_x + 42.0,
                bottom: oy + ph - 6.0,
            },
        ));

        // Speaker Volume button
        if let Some(vx) = layout.vol_x {
            list.push((
                TopHit::Volume,
                D2D_RECT_F {
                    left: ox + left_extra + vx,
                    top: oy + 6.0,
                    right: ox + left_extra + vx + 38.0,
                    bottom: oy + ph - 6.0,
                },
            ));
        }

        // Clickable Date & Clock -> opens monthly Calendar flyout!
        list.push((
            TopHit::Clock,
            D2D_RECT_F {
                left: ox + left_extra + layout.clock_cx_full - layout.clock_w * 0.5 - 4.0,
                top: oy + 6.0,
                right: ox + left_extra + layout.clock_cx_full + layout.clock_w * 0.5 + 4.0,
                bottom: oy + ph - 6.0,
            },
        ));

        // Clickable Live Weather -> opens Weather Forecast flyout!
        if let Some(wx) = layout.weather_x {
            list.push((
                TopHit::Weather,
                D2D_RECT_F {
                    left: ox + left_extra + wx - 4.0,
                    top: oy + 6.0,
                    right: ox + left_extra + wx + 60.0,
                    bottom: oy + ph - 6.0,
                },
            ));
        }

        // Clickable Timer / Pomodoro button
        if let Some(tmx) = layout.timer_x {
            list.push((
                TopHit::Timer,
                D2D_RECT_F {
                    left: ox + left_extra + tmx - 2.0,
                    top: oy + 6.0,
                    right: ox + left_extra + tmx + layout.timer_w,
                    bottom: oy + ph - 6.0,
                },
            ));
        }

        // Collapse chevron `^` (optional)
        if let Some(col_off) = layout.collapse_off {
            let col_cx = body_right - col_off;
            list.push((
                TopHit::Collapse,
                D2D_RECT_F {
                    left: col_cx - 18.0,
                    top: oy + 6.0,
                    right: col_cx + 18.0,
                    bottom: oy + ph - 6.0,
                },
            ));
        }

        // Right-side Background Apps tray button + expanded apps
        if let Some(tr_off) = layout.tray_right_off {
            let tr_l = body_right - tr_off;
            list.push((
                TopHit::ExpandTray,
                D2D_RECT_F {
                    left: tr_l,
                    top: oy + 6.0,
                    right: tr_l + 34.0,
                    bottom: oy + ph - 6.0,
                },
            ));
            if self.tray_expanded
                && self.tray_expand_style == TrayExpandStyle::Horizontal
                && self.display_extra > 8.0
            {
                for i in 0..self.bg_apps.len() {
                    let x = tr_l + 36.0 + (i as f32) * TRAY_SLOT_W;
                    list.push((
                        TopHit::TrayApp(i),
                        D2D_RECT_F {
                            left: x,
                            top: oy + 7.0,
                            right: x + TRAY_SLOT_W - 2.0,
                            bottom: oy + ph - 7.0,
                        },
                    ));
                }
            } else if self.tray_expanded
                && self.tray_expand_style == TrayExpandStyle::Vertical
                && self.display_drop > 12.0
            {
                let vy = oy + ph + V_TRAY_GAP;
                let vx = (ox + pw - V_TRAY_W - 4.0).max(ox + 4.0);
                for i in 0..self.bg_apps.len().min(10) {
                    let ry = vy + 6.0 + (i as f32) * V_TRAY_ROW_H;
                    list.push((
                        TopHit::TrayApp(i),
                        D2D_RECT_F {
                            left: vx + 6.0,
                            top: ry + 2.0,
                            right: vx + V_TRAY_W - 6.0,
                            bottom: ry + V_TRAY_ROW_H - 2.0,
                        },
                    ));
                }
            }
        }

        list
    }

    fn hit_test(&self, x: i32, y: i32) -> Option<TopHit> {
        let fx = x as f32;
        let fy = y as f32;
        for (hit, r) in self.hit_rects() {
            if fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom {
                return Some(hit);
            }
        }
        None
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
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
        let in_cooldown = self
            .collapse_cooldown
            .map(|t| t.elapsed().as_millis() < 600)
            .unwrap_or(false);
        if !in_cooldown {
            self.last_fs_hover = Some(Instant::now());
            if !self.target_expanded {
                self.set_target_expanded(true);
            }
        }
        let hit = self.hit_test(x, y);
        if hit != self.hovered {
            self.hovered = hit;
            self.render();
        }
    }

    fn on_mouse_leave(&mut self) {
        self.tracking_mouse = false;
        if self.hovered.is_some() {
            self.hovered = None;
            self.render();
        }
    }

    fn on_left_up(&mut self, x: i32, y: i32) {
        if self.expand_progress < 0.65 {
            self.collapse_cooldown = None;
            self.last_fs_hover = Some(Instant::now());
            self.set_target_expanded(true);
            return;
        }
        let Some(hit) = self.hit_test(x, y) else {
            return;
        };
        match hit {
            TopHit::ExpandTray => {
                self.tray_expanded = !self.tray_expanded;
                if self.tray_expanded {
                    self.bg_apps = list_running_tray_apps();
                }
                self.ensure_anim_timer();
                self.render();
            }
            TopHit::TrayApp(idx) => {
                if let Some(app) = self.bg_apps.get(idx).cloned() {
                    if app.is_self {
                        self.send_owner_cmd(TOP_CMD_OPEN_SETTINGS);
                    } else {
                        launch_app(&app.exe_path, "");
                    }
                }
            }
            TopHit::ControlCenter => self.send_owner_cmd(TOP_CMD_TOGGLE_CC),
            TopHit::Volume => self.send_owner_cmd(TOP_CMD_TOGGLE_MUTE),
            TopHit::Clock => self.send_owner_cmd(TOP_CMD_TOGGLE_CALENDAR),
            TopHit::Weather => self.send_owner_cmd(TOP_CMD_TOGGLE_WEATHER),
            TopHit::Timer => self.send_owner_cmd(TOP_CMD_TOGGLE_TIMER),
            TopHit::Collapse => {
                self.last_fs_hover = None;
                self.collapse_cooldown = Some(Instant::now());
                self.set_target_expanded(false);
            }
        }
    }

    fn on_right_up(&mut self, x: i32, y: i32) {
        let Some(TopHit::TrayApp(idx)) = self.hit_test(x, y) else {
            return;
        };
        let Some(app) = self.bg_apps.get(idx).cloned() else {
            return;
        };
        if app.is_self {
            self.send_owner_cmd(TOP_CMD_OPEN_SETTINGS);
            return;
        }

        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let open_lbl: Vec<u16> = OsStr::new(&format!("Apri {}", app.name))
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let _ = AppendMenuW(menu, MF_STRING, CMD_BG_OPEN, PCWSTR(open_lbl.as_ptr()));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, CMD_BG_KILL, w!("Termina processo"));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);

            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);

            match cmd.0 as usize {
                CMD_BG_OPEN => launch_app(&app.exe_path, ""),
                CMD_BG_KILL => {
                    terminate_process_by_pid(app.pid);
                    self.bg_apps.retain(|a| a.pid != app.pid);
                    self.bitmap_cache.remove(&app.exe_name);
                    if self.bg_apps.is_empty() {
                        self.tray_expanded = false;
                    }
                    self.hovered = None;
                    self.ensure_anim_timer();
                    self.render();
                }
                _ => {}
            }
        }
    }

    fn on_mouse_wheel(&mut self, delta: i16) {
        if delta > 0 {
            self.send_owner_cmd(TOP_CMD_VOL_UP);
        } else if delta < 0 {
            self.send_owner_cmd(TOP_CMD_VOL_DOWN);
        }
    }

    fn send_owner_cmd(&self, cmd: usize) {
        unsafe {
            let _ = PostMessageW(self.owner_hwnd, WM_TOP_ISLAND_CMD, WPARAM(cmd), LPARAM(0));
        }
    }

    fn get_or_create_bitmap(
        rt: &ID2D1DCRenderTarget,
        bitmap_cache: &mut HashMap<String, ID2D1Bitmap>,
        icon_cache: &mut IconCache,
        app: &BgTrayApp,
    ) -> Option<ID2D1Bitmap> {
        if let Some(bmp) = bitmap_cache.get(&app.exe_name) {
            return Some(bmp.clone());
        }
        let icon = icon_cache.get_or_load(&app.exe_name, &app.exe_path, None)?;
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let bmp = unsafe {
            rt.CreateBitmap(
                D2D_SIZE_U {
                    width: icon.width,
                    height: icon.height,
                },
                Some(icon.bgra.as_ptr() as *const std::ffi::c_void),
                icon.width * 4,
                &props,
            )
            .ok()?
        };
        bitmap_cache.insert(app.exe_name.clone(), bmp.clone());
        Some(bmp)
    }

    fn render(&mut self) {
        let layout = self.compute_layout();
        let t = self.expand_progress.clamp(0.0, 1.0);
        let extra = self.display_extra;
        let target_extra = self.tray_extra_width();
        let target_drop = self.tray_drop_height();
        let target_exp = if self.target_expanded { 1.0 } else { 0.0 };
        let is_morphing = (self.expand_progress - target_exp).abs() > 0.005
            || (extra - target_extra).abs() > 0.4
            || self.extra_vel.abs() > 0.1
            || (self.display_drop - target_drop).abs() > 0.4
            || self.drop_vel.abs() > 0.1;

        let event_mode = self.active_event.is_some() && !self.target_expanded;
        let anim_pw = if event_mode {
            320.0
        } else {
            layout.compact_w + (layout.full_w - layout.compact_w) * t + extra
        };
        let anim_ph = if event_mode {
            self.pill_h.max(50) as f32
        } else {
            COMPACT_H + (self.pill_h as f32 - COMPACT_H) * t
        };

        let target_pw = if event_mode {
            320
        } else if self.target_expanded {
            (layout.full_w + target_extra).ceil() as i32
        } else {
            layout.compact_w.ceil() as i32
        };
        let target_ph = if event_mode {
            self.pill_h.max(50)
        } else if self.target_expanded {
            self.pill_h
        } else {
            COMPACT_H.ceil() as i32
        };
        self.pill_w = anim_pw.round() as i32;

        let drop_cur_h = if self.display_drop > 1.0 {
            (V_TRAY_GAP + self.display_drop).ceil() as i32
        } else {
            0
        };
        let drop_tgt_h = if target_drop > 1.0 {
            (V_TRAY_GAP + target_drop).ceil() as i32
        } else {
            0
        };

        let needed_w = (anim_pw.ceil() as i32).max(target_pw) + SHADOW_PAD * 2;
        let needed_h =
            (anim_ph.ceil() as i32 + drop_cur_h).max(target_ph + drop_tgt_h) + SHADOW_PAD * 2;

        let needs_new = match &self.surface {
            Some(s) => {
                s.width < needed_w
                    || s.height < needed_h
                    || (!is_morphing
                        && (s.width != target_pw + SHADOW_PAD * 2
                            || s.height != target_ph + drop_tgt_h + SHADOW_PAD * 2))
            }
            None => true,
        };
        if needs_new {
            let alloc_w = if is_morphing {
                needed_w + 40
            } else {
                target_pw + SHADOW_PAD * 2
            };
            let alloc_h = if is_morphing {
                needed_h + 24
            } else {
                target_ph + drop_tgt_h + SHADOW_PAD * 2
            };
            self.surface = LayeredSurface::new(alloc_w, alloc_h).ok();
        }

        let surf_w = self.current_surface_width();
        let mon_w = self.monitor_rect.right - self.monitor_rect.left;
        self.pos_x = match self.position {
            TopIslandPosition::Left => self.monitor_rect.left + 14 - SHADOW_PAD,
            TopIslandPosition::Center => self.monitor_rect.left + (mon_w - surf_w) / 2,
            TopIslandPosition::Right => self.monitor_rect.right - 14 - surf_w + SHADOW_PAD,
        };
        self.pos_y = self.compute_y();

        let ox = self.pill_origin_x();
        let hit_rects = self.hit_rects();
        let Some(surf) = self.surface.as_mut() else {
            return;
        };

        surf.clear_transparent();
        if surf.bind(&self.rt).is_err() {
            return;
        }

        let oy = SHADOW_PAD as f32;
        let pw = anim_pw;
        let ph = anim_ph;
        let radius = ph * 0.5;

        unsafe {
            let rt = &self.rt;
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            // 1. Soft drop shadow
            for (spread, y_off, alpha) in [(3.5, 2.5, 0.16), (1.5, 1.5, 0.26)] {
                if let Ok(sh) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: alpha,
                    },
                    None,
                ) {
                    let sh_h = ph + spread * 2.0;
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: ox - spread,
                                top: oy - spread + y_off,
                                right: ox + pw + spread,
                                bottom: oy + ph + spread + y_off,
                            },
                            radiusX: sh_h * 0.5,
                            radiusY: sh_h * 0.5,
                        },
                        &sh,
                    );
                }
            }

            let pill_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: ox + 0.5,
                    top: oy + 0.5,
                    right: ox + pw - 0.5,
                    bottom: oy + ph - 0.5,
                },
                radiusX: radius - 0.5,
                radiusY: radius - 0.5,
            };

            // 2. Dynamic background gradient (single vertical or 2-color horizontal L->R)
            let (c_top, c_mid, c_bot, b_top, b_bot, liquid_sheen, is_horiz) =
                self.bg_style.resolved_gradient(self.bg_style_end, self.bg_opacity);
            let bg_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: c_top[0],
                        g: c_top[1],
                        b: c_top[2],
                        a: c_top[3],
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: D2D1_COLOR_F {
                        r: c_mid[0],
                        g: c_mid[1],
                        b: c_mid[2],
                        a: c_mid[3],
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: c_bot[0],
                        g: c_bot[1],
                        b: c_bot[2],
                        a: c_bot[3],
                    },
                },
            ];
            if let Ok(sc) =
                rt.CreateGradientStopCollection(&bg_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            {
                let gp = if is_horiz {
                    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: ox, y: oy },
                        endPoint: D2D_POINT_2F { x: ox + pw, y: oy },
                    }
                } else {
                    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: 0.0, y: oy },
                        endPoint: D2D_POINT_2F { x: 0.0, y: oy + ph },
                    }
                };
                if let Ok(bg) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                    rt.FillRoundedRectangle(&pill_rr, &bg);
                }
            }

            if liquid_sheen {
                let sheen_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 0.16,
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.5,
                        color: D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 0.03,
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 0.0,
                        },
                    },
                ];
                if let Ok(sc) = rt.CreateGradientStopCollection(
                    &sheen_stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) {
                    let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: 0.0, y: oy + 1.0 },
                        endPoint: D2D_POINT_2F {
                            x: 0.0,
                            y: oy + ph * 0.55,
                        },
                    };
                    if let Ok(sb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                        let inner_rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: ox + 2.0,
                                top: oy + 1.5,
                                right: ox + pw - 2.0,
                                bottom: oy + ph - 2.0,
                            },
                            radiusX: (radius - 2.0).max(2.0),
                            radiusY: (radius - 2.0).max(2.0),
                        };
                        rt.FillRoundedRectangle(&inner_rr, &sb);
                    }
                }
            }

            // 3. Top-lit 1px specular border
            let border_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: b_top[0],
                        g: b_top[1],
                        b: b_top[2],
                        a: b_top[3],
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: b_bot[0],
                        g: b_bot[1],
                        b: b_bot[2],
                        a: b_bot[3],
                    },
                },
            ];
            if let Ok(sc) = rt.CreateGradientStopCollection(
                &border_stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let gp = if is_horiz {
                    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: ox, y: oy },
                        endPoint: D2D_POINT_2F { x: ox + pw, y: oy },
                    }
                } else {
                    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: 0.0, y: oy },
                        endPoint: D2D_POINT_2F { x: 0.0, y: oy + ph },
                    }
                };
                if let Ok(bb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                    rt.DrawRoundedRectangle(&pill_rr, &bb, 1.1, None);
                }
            }

            // Dynamic Island Event Banner (Charger / Bluetooth / USB)
            if event_mode {
                if let Some(ev) = &self.active_event {
                    let cy = oy + ph * 0.5;
                    let (er, eg, eb, glyph) = match ev.kind {
                        EventKind::ChargerOn => (0.20, 0.88, 0.45, "⚡"),
                        EventKind::ChargerOff => (0.98, 0.72, 0.24, "🔋"),
                        EventKind::BluetoothOn => (0.30, 0.68, 1.0, "B"),
                        EventKind::BluetoothOff => (0.62, 0.66, 0.74, "B"),
                        EventKind::UsbOn => (0.25, 0.88, 0.92, "U"),
                        EventKind::UsbOff => (0.62, 0.66, 0.74, "U"),
                        EventKind::TimerDone => {
                            let (ar, ag, ab) = self.accent.rgb();
                            (ar, ag, ab, "⏱")
                        }
                        EventKind::WinNotification => {
                            let (ar, ag, ab) = self.accent.rgb();
                            (ar, ag, ab, "🔔")
                        }
                    };
                    // Glowing badge circle on left
                    if let Ok(bg_b) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: er,
                            g: eg,
                            b: eb,
                            a: 0.24,
                        },
                        None,
                    ) {
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F { x: ox + 28.0, y: cy },
                                radiusX: 16.0,
                                radiusY: 16.0,
                            },
                            &bg_b,
                        );
                    }
                    if let Ok(fg_b) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: er,
                            g: eg,
                            b: eb,
                            a: 0.98,
                        },
                        None,
                    ) {
                        rt.DrawEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F { x: ox + 28.0, y: cy },
                                radiusX: 14.5,
                                radiusY: 14.5,
                            },
                            &fg_b,
                            1.6,
                            None,
                        );
                        let gw: Vec<u16> = OsStr::new(glyph).encode_wide().collect();
                        rt.DrawText(
                            &gw,
                            &self.pct_fmt,
                            &D2D_RECT_F {
                                left: ox + 12.0,
                                top: cy - 12.0,
                                right: ox + 44.0,
                                bottom: cy + 12.0,
                            },
                            &fg_b,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    if let Ok(wb) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 0.96,
                            g: 0.97,
                            b: 1.0,
                            a: 0.98,
                        },
                        None,
                    ) {
                        let tw: Vec<u16> = OsStr::new(&ev.title).encode_wide().collect();
                        rt.DrawText(
                            &tw,
                            &self.clock_fmt,
                            &D2D_RECT_F {
                                left: ox + 50.0,
                                top: oy,
                                right: ox + pw - 16.0,
                                bottom: oy + ph - 3.0,
                            },
                            &wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    // Smooth animated countdown bar along bottom of pill
                    let rem = (1.0
                        - ev.started.elapsed().as_millis() as f32 / ev.duration_ms.max(1) as f32)
                        .clamp(0.0, 1.0);
                    let bar_w = (pw - 56.0) * rem;
                    if bar_w > 2.0 {
                        if let Ok(pb) = rt.CreateSolidColorBrush(
                            &D2D1_COLOR_F {
                                r: er,
                                g: eg,
                                b: eb,
                                a: 0.85,
                            },
                            None,
                        ) {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: ox + 28.0,
                                        top: oy + ph - 4.5,
                                        right: ox + 28.0 + bar_w,
                                        bottom: oy + ph - 2.0,
                                    },
                                    radiusX: 1.2,
                                    radiusY: 1.2,
                                },
                                &pb,
                            );
                        }
                    }
                }
            } else {
            let clock_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.94,
                    g: 0.96,
                    b: 0.99,
                    a: 0.96,
                },
                None,
            );

            // Always render Date & Clock (or Live Lyrics in compact mode) smoothly!
            let left_extra = if self.tray_position == TrayPosition::Left { extra } else { 0.0 };
            let right_extra = if self.tray_position == TrayPosition::Right { extra } else { 0.0 };
            let body_right = ox + pw - right_extra;
            let show_compact_lyrics = self.lyric_active && t < 0.35;
            if show_compact_lyrics {
                let lyric_alpha = (1.0 - t / 0.35).clamp(0.0, 1.0);
                let (ar, ag, ab) = self.accent.rgb();
                // Accent musical note badge on the left
                if let Ok(nb) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: ar,
                        g: ag,
                        b: ab,
                        a: 0.95 * lyric_alpha,
                    },
                    None,
                ) {
                    const NOTE_GLYPH: [u16; 1] = [0x266A]; // '♪'
                    rt.DrawText(
                        &NOTE_GLYPH,
                        &self.clock_fmt,
                        &D2D_RECT_F {
                            left: ox + 12.0,
                            top: oy,
                            right: ox + 34.0,
                            bottom: oy + ph - 1.0,
                        },
                        &nb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                let text_l = ox + 36.0;
                let text_r = (ox + pw - 16.0).max(text_l + 20.0);
                let avail_w = text_r - text_l;
                rt.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: text_l,
                        top: oy + 2.0,
                        right: text_r,
                        bottom: oy + ph - 2.0,
                    },
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );

                // Smooth ease-out cubic for vertical slide & cross-fade
                let p = self.lyric_anim.clamp(0.0, 1.0);
                let ease = 1.0 - (1.0 - p) * (1.0 - p) * (1.0 - p);

                if p < 0.99 && !self.lyric_prev_wide.is_empty() {
                    if let Ok(pb) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 0.94,
                            g: 0.96,
                            b: 0.99,
                            a: 0.90 * (1.0 - ease) * lyric_alpha,
                        },
                        None,
                    ) {
                        let dy = -11.0 * ease;
                        rt.DrawText(
                            &self.lyric_prev_wide,
                            &self.lyric_fmt,
                            &D2D_RECT_F {
                                left: text_l,
                                top: oy + dy,
                                right: text_l + 2000.0,
                                bottom: oy + ph - 1.0 + dy,
                            },
                            &pb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                if let Ok(lb) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.96,
                        g: 0.98,
                        b: 1.0,
                        a: 0.98 * ease * lyric_alpha,
                    },
                    None,
                ) {
                    let dy = 11.0 * (1.0 - ease);
                    let x_start = if self.lyric_text_w <= avail_w {
                        text_l + (avail_w - self.lyric_text_w) * 0.5
                    } else {
                        text_l - self.lyric_marquee_x
                    };
                    rt.DrawText(
                        &self.lyric_wide,
                        &self.lyric_fmt,
                        &D2D_RECT_F {
                            left: x_start,
                            top: oy + dy,
                            right: x_start + self.lyric_text_w.max(avail_w) + 32.0,
                            bottom: oy + ph - 1.0 + dy,
                        },
                        &lb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                rt.PopAxisAlignedClip();
            } else if let Ok(cb) = &clock_b {
                let clock_cx = ox
                    + (layout.compact_w * 0.5 * (1.0 - t)
                        + (left_extra + layout.clock_cx_full) * t);
                let compact_timer_mode = self.timer_snap.active && t < 0.35;
                let clock_disp = if compact_timer_mode {
                    format!("{}  ·  {}", self.last_clock_str, self.timer_snap.label())
                } else {
                    self.last_clock_str.clone()
                };
                let half_cw = if compact_timer_mode {
                    layout.compact_w * 0.5 - 8.0
                } else {
                    layout.clock_w * 0.5 + 4.0
                };
                let wide: Vec<u16> = OsStr::new(&clock_disp).encode_wide().collect();
                rt.DrawText(
                    &wide,
                    &self.clock_fmt,
                    &D2D_RECT_F {
                        left: clock_cx - half_cw,
                        top: oy,
                        right: clock_cx + half_cw,
                        bottom: oy + ph - 1.0,
                    },
                    cb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                // Sleek accent progress bar along the bottom edge while timer is active
                if self.timer_snap.active {
                    let (ar, ag, ab) = self.accent.rgb();
                    let frac = self.timer_snap.progress();
                    let bar_w = ((pw - 36.0) * frac).max(0.0);
                    if bar_w > 1.0 {
                        if let Ok(pb) = rt.CreateSolidColorBrush(
                            &D2D1_COLOR_F {
                                r: ar,
                                g: ag,
                                b: ab,
                                a: 0.88,
                            },
                            None,
                        ) {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: ox + 18.0,
                                        top: oy + ph - 3.5,
                                        right: ox + 18.0 + bar_w,
                                        bottom: oy + ph - 1.2,
                                    },
                                    radiusX: 1.2,
                                    radiusY: 1.2,
                                },
                                &pb,
                            );
                        }
                    }
                }
            }

            let ctrl_alpha = ((t - 0.35) / 0.65).clamp(0.0, 1.0);
            if ctrl_alpha > 0.01 {
                rt.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: ox + 4.0,
                        top: oy,
                        right: (ox + pw - 4.0).max(ox + 4.0),
                        bottom: oy + ph,
                    },
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );

                let white_b = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.94,
                        g: 0.96,
                        b: 0.99,
                        a: 0.96 * ctrl_alpha,
                    },
                    None,
                );
                let muted_b = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.78,
                        g: 0.81,
                        b: 0.87,
                        a: 0.88 * ctrl_alpha,
                    },
                    None,
                );
                let hover_b = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.14 * ctrl_alpha,
                    },
                    None,
                );
                let div_b = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.22 * ctrl_alpha,
                    },
                    None,
                );

                // Hover / active highlight (perfect circles on icons, sleek pill on Clock)
                for (hit, r) in &hit_rects {
                    if matches!(hit, TopHit::TrayApp(_))
                        && self.tray_expand_style == TrayExpandStyle::Vertical
                    {
                        continue;
                    }
                    let highlight =
                        self.hovered == Some(*hit) || (*hit == TopHit::ControlCenter && self.cc_open);
                    if highlight {
                        if let Ok(hb) = &hover_b {
                            if *hit == TopHit::Clock
                                || *hit == TopHit::Weather
                                || (*hit == TopHit::Timer && self.timer_snap.active)
                            {
                                let h = (r.bottom - r.top).min(38.0);
                                let cy_btn = (r.top + r.bottom) * 0.5;
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F {
                                            left: r.left,
                                            top: cy_btn - h * 0.5,
                                            right: r.right,
                                            bottom: cy_btn + h * 0.5,
                                        },
                                        radiusX: h * 0.5,
                                        radiusY: h * 0.5,
                                    },
                                    hb,
                                );
                            } else {
                                let cx_btn = (r.left + r.right) * 0.5;
                                let cy_btn = (r.top + r.bottom) * 0.5;
                                let rad = ((r.right - r.left).min(r.bottom - r.top) * 0.5)
                                    .clamp(15.0, 19.0);
                                rt.FillEllipse(
                                    &D2D1_ELLIPSE {
                                        point: D2D_POINT_2F {
                                            x: cx_btn,
                                            y: cy_btn,
                                        },
                                        radiusX: rad,
                                        radiusY: rad,
                                    },
                                    hb,
                                );
                            }
                        }
                    }
                }

                let cy = oy + ph * 0.5;

                // `<`/`>` (Horizontal) or smooth 90° rotating `<` -> `∨` (Vertical) chevron
                if let Some(tx) = layout.tray_x {
                    if let Ok(mb) = &muted_b {
                        let cx = ox + tx + 15.0;
                        if self.tray_expand_style == TrayExpandStyle::Vertical {
                            let max_drop = (self.bg_apps.len().clamp(1, 10) as f32) * V_TRAY_ROW_H + 12.0;
                            let p = (self.display_drop / max_drop).clamp(0.0, 1.0);
                            let theta = -p * std::f32::consts::FRAC_PI_2;
                            let (sn, cs) = theta.sin_cos();
                            let rot = |dx: f32, dy: f32| D2D_POINT_2F {
                                x: cx + dx * cs - dy * sn,
                                y: cy + dx * sn + dy * cs,
                            };
                            let p_top = rot(3.0, -5.5);
                            let p_mid = rot(-3.0, 0.0);
                            let p_bot = rot(3.0, 5.5);
                            rt.DrawLine(p_top, p_mid, mb, 1.8, None);
                            rt.DrawLine(p_mid, p_bot, mb, 1.8, None);
                        } else if self.tray_expanded {
                            rt.DrawLine(
                                D2D_POINT_2F { x: cx - 3.0, y: cy - 5.8 },
                                D2D_POINT_2F { x: cx + 3.0, y: cy },
                                mb,
                                1.8,
                                None,
                            );
                            rt.DrawLine(
                                D2D_POINT_2F { x: cx + 3.0, y: cy },
                                D2D_POINT_2F { x: cx - 3.0, y: cy + 5.8 },
                                mb,
                                1.8,
                                None,
                            );
                        } else {
                            rt.DrawLine(
                                D2D_POINT_2F { x: cx + 3.0, y: cy - 5.8 },
                                D2D_POINT_2F { x: cx - 3.0, y: cy },
                                mb,
                                1.8,
                                None,
                            );
                            rt.DrawLine(
                                D2D_POINT_2F { x: cx - 3.0, y: cy },
                                D2D_POINT_2F { x: cx + 3.0, y: cy + 5.8 },
                                mb,
                                1.8,
                                None,
                            );
                        }
                    }

                    // Real background System Tray app icons (smooth clip + fade while expanding/collapsing!)
                    if extra > 2.0 && !self.bg_apps.is_empty() {
                        let max_extra = (self.bg_apps.len() as f32) * TRAY_SLOT_W + 6.0;
                        let opacity = (extra / max_extra.max(1.0)).clamp(0.0, 1.0);
                        rt.PushAxisAlignedClip(
                            &D2D_RECT_F {
                                left: ox + tx + 30.0,
                                top: oy,
                                right: (ox + tx + 30.0 + extra).max(ox + tx + 30.0),
                                bottom: oy + ph,
                            },
                            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                        for (i, app) in self.bg_apps.iter().enumerate() {
                            let icx = ox + tx + 34.0 + (i as f32) * TRAY_SLOT_W + (TRAY_SLOT_W - 2.0) * 0.5;
                            let icy = oy + ph * 0.5;
                            let sz = 25.0 * (0.75 + 0.25 * opacity);
                            let dst = D2D_RECT_F {
                                left: icx - sz * 0.5,
                                top: icy - sz * 0.5,
                                right: icx + sz * 0.5,
                                bottom: icy + sz * 0.5,
                            };
                            if let Some(bmp) = Self::get_or_create_bitmap(
                                rt,
                                &mut self.bitmap_cache,
                                &mut self.icon_cache,
                                app,
                            ) {
                                rt.DrawBitmap(
                                    &bmp,
                                    Some(&dst),
                                    opacity,
                                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                    None,
                                );
                            }
                        }
                        rt.PopAxisAlignedClip();
                    }
                }

                // Control Center 2-sliders icon
                if let Ok(wb) = &white_b {
                    let sx = ox + left_extra + layout.cc_x + 21.0;
                    rt.DrawLine(
                        D2D_POINT_2F { x: sx - 10.5, y: cy - 4.8 },
                        D2D_POINT_2F { x: sx + 10.5, y: cy - 4.8 },
                        wb,
                        1.8,
                        None,
                    );
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: sx + 3.5,
                                y: cy - 4.8,
                            },
                            radiusX: 3.4,
                            radiusY: 3.4,
                        },
                        wb,
                    );
                    rt.DrawLine(
                        D2D_POINT_2F { x: sx - 10.5, y: cy + 4.8 },
                        D2D_POINT_2F { x: sx + 10.5, y: cy + 4.8 },
                        wb,
                        1.8,
                        None,
                    );
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: sx - 3.5,
                                y: cy + 4.8,
                            },
                            radiusX: 3.4,
                            radiusY: 3.4,
                        },
                        wb,
                    );
                }

                // Speaker Volume icon
                if let Some(vx_base) = layout.vol_x {
                    if let Ok(wb) = &white_b {
                        let vx = ox + left_extra + vx_base + 18.0;
                        if let Ok(geo) = self.d2d_factory.CreatePathGeometry() {
                            if let Ok(sink) = geo.Open() {
                                sink.BeginFigure(
                                    D2D_POINT_2F { x: vx - 7.0, y: cy - 3.0 },
                                    D2D1_FIGURE_BEGIN_FILLED,
                                );
                                sink.AddLine(D2D_POINT_2F { x: vx - 3.0, y: cy - 3.0 });
                                sink.AddLine(D2D_POINT_2F { x: vx + 2.2, y: cy - 7.2 });
                                sink.AddLine(D2D_POINT_2F { x: vx + 2.2, y: cy + 7.2 });
                                sink.AddLine(D2D_POINT_2F { x: vx - 3.0, y: cy + 3.0 });
                                sink.AddLine(D2D_POINT_2F { x: vx - 7.0, y: cy + 3.0 });
                                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                                let _ = sink.Close();
                                rt.FillGeometry(&geo, wb, None);
                            }
                        }
                        if self.muted {
                            rt.DrawLine(
                                D2D_POINT_2F { x: vx + 5.2, y: cy - 3.8 },
                                D2D_POINT_2F { x: vx + 11.0, y: cy + 3.8 },
                                wb,
                                1.8,
                                None,
                            );
                            rt.DrawLine(
                                D2D_POINT_2F { x: vx + 11.0, y: cy - 3.8 },
                                D2D_POINT_2F { x: vx + 5.2, y: cy + 3.8 },
                                wb,
                                1.8,
                                None,
                            );
                        } else {
                            rt.DrawLine(
                                D2D_POINT_2F { x: vx + 5.8, y: cy - 3.6 },
                                D2D_POINT_2F { x: vx + 5.8, y: cy + 3.6 },
                                wb,
                                1.8,
                                None,
                            );
                            rt.DrawLine(
                                D2D_POINT_2F { x: vx + 9.6, y: cy - 6.0 },
                                D2D_POINT_2F { x: vx + 9.6, y: cy + 6.0 },
                                wb,
                                1.8,
                                None,
                            );
                        }
                    }
                }

                // Left hairline divider `|`
                if let Ok(db) = &div_b {
                    rt.DrawLine(
                        D2D_POINT_2F {
                            x: ox + left_extra + layout.left_div_x,
                            y: oy + 14.0,
                        },
                        D2D_POINT_2F {
                            x: ox + left_extra + layout.left_div_x,
                            y: oy + ph - 14.0,
                        },
                        db,
                        1.0,
                        None,
                    );
                }

                // Live Weather (crisp vector icon + temp)
                if let (Some(wx), Some(wdata)) = (layout.weather_x, &self.last_weather) {
                    let ix = ox + left_extra + wx + 10.0;
                    draw_weather_icon(rt, wdata.kind, ix, cy, ctrl_alpha);
                    if let Ok(wb) = &white_b {
                        let tw: Vec<u16> = OsStr::new(&wdata.temp_str).encode_wide().collect();
                        rt.DrawText(
                            &tw,
                            &self.pct_fmt,
                            &D2D_RECT_F {
                                left: ix + 11.0,
                                top: oy,
                                right: ix + 52.0,
                                bottom: oy + ph - 1.0,
                            },
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                // Timer / Pomodoro stopwatch icon (+ live countdown when active)
                if let Some(tmx) = layout.timer_x {
                    let icx = ox + left_extra + tmx + 14.0;
                    let (ar, ag, ab) = self.accent.rgb();
                    let icon_col = if self.timer_snap.active {
                        D2D1_COLOR_F {
                            r: ar,
                            g: ag,
                            b: ab,
                            a: 0.98 * ctrl_alpha,
                        }
                    } else {
                        D2D1_COLOR_F {
                            r: 0.90,
                            g: 0.93,
                            b: 0.98,
                            a: 0.92 * ctrl_alpha,
                        }
                    };
                    if let Ok(tb) = rt.CreateSolidColorBrush(&icon_col, None) {
                        rt.DrawEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F { x: icx, y: cy + 1.0 },
                                radiusX: 6.5,
                                radiusY: 6.5,
                            },
                            &tb,
                            1.5,
                            None,
                        );
                        rt.DrawLine(
                            D2D_POINT_2F { x: icx - 2.5, y: cy - 7.5 },
                            D2D_POINT_2F { x: icx + 2.5, y: cy - 7.5 },
                            &tb,
                            1.5,
                            None,
                        );
                        rt.DrawLine(
                            D2D_POINT_2F { x: icx, y: cy + 1.0 },
                            D2D_POINT_2F { x: icx + 3.0, y: cy - 2.0 },
                            &tb,
                            1.5,
                            None,
                        );
                    }
                    if self.timer_snap.active {
                        if let Ok(wb) = &white_b {
                            let tl = self.timer_snap.label();
                            let tw: Vec<u16> = OsStr::new(&tl).encode_wide().collect();
                            rt.DrawText(
                                &tw,
                                &self.pct_fmt,
                                &D2D_RECT_F {
                                    left: icx + 9.0,
                                    top: oy,
                                    right: icx + 58.0,
                                    bottom: oy + ph - 1.0,
                                },
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }

                // Mini Resource Monitor (CPU / RAM / Net)
                if let (Some(sdx), Some(sx)) = (layout.sys_div_x, layout.sys_x) {
                    if let Ok(db) = &div_b {
                        rt.DrawLine(
                            D2D_POINT_2F {
                                x: ox + left_extra + sdx,
                                y: oy + 14.0,
                            },
                            D2D_POINT_2F {
                                x: ox + left_extra + sdx,
                                y: oy + ph - 14.0,
                            },
                            db,
                            1.0,
                            None,
                        );
                    }
                    if let Ok(mb) = &muted_b {
                        let st_str = format!(
                            "CPU {}% · RAM {}% · {}",
                            self.sys_monitor.stats.cpu_pct,
                            self.sys_monitor.stats.ram_pct,
                            self.sys_monitor.stats.net_label
                        );
                        let sw: Vec<u16> = OsStr::new(&st_str).encode_wide().collect();
                        rt.DrawText(
                            &sw,
                            &self.pct_fmt,
                            &D2D_RECT_F {
                                left: ox + left_extra + sx,
                                top: oy,
                                right: ox + left_extra + sx + 162.0,
                                bottom: oy + ph - 1.0,
                            },
                            mb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                // Right hairline divider `|` (anchored to right edge for symmetric morph)
                if let Some(r_off) = layout.right_div_off {
                    if let Ok(db) = &div_b {
                        rt.DrawLine(
                            D2D_POINT_2F {
                                x: body_right - r_off,
                                y: oy + 14.0,
                            },
                            D2D_POINT_2F {
                                x: body_right - r_off,
                                y: oy + ph - 14.0,
                            },
                            db,
                            1.0,
                            None,
                        );
                    }
                }

                // Battery icon (+ optional percentage)
                if let Some(b_off) = layout.bat_off {
                    let bat_color = if self.charging {
                        D2D1_COLOR_F {
                            r: 0.22,
                            g: 0.86,
                            b: 0.44,
                            a: 0.98 * ctrl_alpha,
                        }
                    } else if self.battery_pct <= 15 {
                        D2D1_COLOR_F {
                            r: 0.95,
                            g: 0.28,
                            b: 0.30,
                            a: 0.98 * ctrl_alpha,
                        }
                    } else if self.battery_pct <= 25 {
                        D2D1_COLOR_F {
                            r: 1.0,
                            g: 0.72,
                            b: 0.25,
                            a: 0.98 * ctrl_alpha,
                        }
                    } else {
                        D2D1_COLOR_F {
                            r: 0.92,
                            g: 0.95,
                            b: 0.98,
                            a: 0.95 * ctrl_alpha,
                        }
                    };
                    if let Ok(bb) = rt.CreateSolidColorBrush(&bat_color, None) {
                        let bx = body_right - b_off;
                        let by = cy - 7.5;
                        let bw = 25.0;
                        let bh = 15.0;
                        rt.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: bx,
                                    top: by,
                                    right: bx + bw,
                                    bottom: by + bh,
                                },
                                radiusX: 3.4,
                                radiusY: 3.4,
                            },
                            &bb,
                            1.6,
                            None,
                        );
                        rt.FillRectangle(
                            &D2D_RECT_F {
                                left: bx + bw + 1.4,
                                top: cy - 3.0,
                                right: bx + bw + 4.0,
                                bottom: cy + 3.0,
                            },
                            &bb,
                        );
                        let fill_w = ((bw - 4.8) * (self.battery_pct as f32 / 100.0)).max(3.0);
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: bx + 2.4,
                                    top: by + 2.4,
                                    right: bx + 2.4 + fill_w,
                                    bottom: by + bh - 2.4,
                                },
                                radiusX: 1.6,
                                radiusY: 1.6,
                            },
                            &bb,
                        );
                    }
                    if let Some(p_off) = layout.bat_pct_off {
                        if let Ok(wb) = &white_b {
                            let pct_str = format!("{}%", self.battery_pct);
                            let pw_vec: Vec<u16> = OsStr::new(&pct_str).encode_wide().collect();
                            rt.DrawText(
                                &pw_vec,
                                &self.pct_fmt,
                                &D2D_RECT_F {
                                    left: body_right - p_off,
                                    top: oy,
                                    right: body_right - p_off + 38.0,
                                    bottom: oy + ph - 1.0,
                                },
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }

                // Right `^` collapse chevron (optional)
                if let Some(col_off) = layout.collapse_off {
                    if let Ok(mb) = &muted_b {
                        let rx = body_right - col_off;
                        rt.DrawLine(
                            D2D_POINT_2F { x: rx - 6.0, y: cy + 3.0 },
                            D2D_POINT_2F { x: rx, y: cy - 3.2 },
                            mb,
                            1.8,
                            None,
                        );
                        rt.DrawLine(
                            D2D_POINT_2F { x: rx, y: cy - 3.2 },
                            D2D_POINT_2F { x: rx + 6.0, y: cy + 3.0 },
                            mb,
                            1.8,
                            None,
                        );
                    }
                }

                // Right-side Background Apps chevron (`>` / `<` or rotating `>` -> `∨`) + horizontal icons
                if let Some(tr_off) = layout.tray_right_off {
                    let tr_l = body_right - tr_off;
                    if let Ok(mb) = &muted_b {
                        let cx = tr_l + 17.0;
                        if self.tray_expand_style == TrayExpandStyle::Vertical {
                            let max_drop =
                                (self.bg_apps.len().clamp(1, 10) as f32) * V_TRAY_ROW_H + 12.0;
                            let p = (self.display_drop / max_drop).clamp(0.0, 1.0);
                            let theta = p * std::f32::consts::FRAC_PI_2;
                            let (sn, cs) = theta.sin_cos();
                            let rot = |dx: f32, dy: f32| D2D_POINT_2F {
                                x: cx + dx * cs - dy * sn,
                                y: cy + dx * sn + dy * cs,
                            };
                            let p_top = rot(-3.0, -5.5);
                            let p_mid = rot(3.0, 0.0);
                            let p_bot = rot(-3.0, 5.5);
                            rt.DrawLine(p_top, p_mid, mb, 1.8, None);
                            rt.DrawLine(p_mid, p_bot, mb, 1.8, None);
                        } else if self.tray_expanded {
                            // `<` when expanded on right
                            rt.DrawLine(
                                D2D_POINT_2F { x: cx + 3.0, y: cy - 5.8 },
                                D2D_POINT_2F { x: cx - 3.0, y: cy },
                                mb,
                                1.8,
                                None,
                            );
                            rt.DrawLine(
                                D2D_POINT_2F { x: cx - 3.0, y: cy },
                                D2D_POINT_2F { x: cx + 3.0, y: cy + 5.8 },
                                mb,
                                1.8,
                                None,
                            );
                        } else {
                            // `>` when collapsed on right
                            rt.DrawLine(
                                D2D_POINT_2F { x: cx - 3.0, y: cy - 5.8 },
                                D2D_POINT_2F { x: cx + 3.0, y: cy },
                                mb,
                                1.8,
                                None,
                            );
                            rt.DrawLine(
                                D2D_POINT_2F { x: cx + 3.0, y: cy },
                                D2D_POINT_2F { x: cx - 3.0, y: cy + 5.8 },
                                mb,
                                1.8,
                                None,
                            );
                        }
                    }

                    if right_extra > 2.0 && !self.bg_apps.is_empty() {
                        let max_extra = (self.bg_apps.len() as f32) * TRAY_SLOT_W + 6.0;
                        let opacity = (right_extra / max_extra.max(1.0)).clamp(0.0, 1.0);
                        rt.PushAxisAlignedClip(
                            &D2D_RECT_F {
                                left: tr_l + 32.0,
                                top: oy,
                                right: (tr_l + 32.0 + right_extra).max(tr_l + 32.0),
                                bottom: oy + ph,
                            },
                            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                        for (i, app) in self.bg_apps.iter().enumerate() {
                            let icx = tr_l + 36.0 + (i as f32) * TRAY_SLOT_W + (TRAY_SLOT_W - 2.0) * 0.5;
                            let icy = oy + ph * 0.5;
                            let sz = 25.0 * (0.75 + 0.25 * opacity);
                            let dst = D2D_RECT_F {
                                left: icx - sz * 0.5,
                                top: icy - sz * 0.5,
                                right: icx + sz * 0.5,
                                bottom: icy + sz * 0.5,
                            };
                            if let Some(bmp) = Self::get_or_create_bitmap(
                                rt,
                                &mut self.bitmap_cache,
                                &mut self.icon_cache,
                                app,
                            ) {
                                rt.DrawBitmap(
                                    &bmp,
                                    Some(&dst),
                                    opacity,
                                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                    None,
                                );
                            }
                        }
                        rt.PopAxisAlignedClip();
                    }
                }

                rt.PopAxisAlignedClip();
            }

            // Vertical Background Apps Dropdown (smooth slide + bloom + staggered rows!)
            if self.tray_expand_style == TrayExpandStyle::Vertical
                && self.display_drop > 2.0
                && !self.bg_apps.is_empty()
            {
                let max_drop = (self.bg_apps.len().min(10) as f32) * V_TRAY_ROW_H + 12.0;
                let p = (self.display_drop / max_drop.max(1.0)).clamp(0.0, 1.0);
                let opacity = p.powf(0.75);
                let vw = V_TRAY_W * (0.92 + 0.08 * p);
                let vh = (max_drop * (0.86 + 0.14 * p)).min(self.display_drop.max(44.0));
                let vx = if self.tray_position == TrayPosition::Right {
                    (ox + pw - vw - 4.0).max(ox + 4.0)
                } else {
                    ox + 4.0
                };
                let vy = oy + ph + V_TRAY_GAP - (1.0 - p) * 14.0;

                // Soft shadow
                if let Ok(sh) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 0.24 * opacity,
                    },
                    None,
                ) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: vx - 2.0,
                                top: vy + 1.0,
                                right: vx + vw + 2.0,
                                bottom: vy + vh + 4.0,
                            },
                            radiusX: 18.0,
                            radiusY: 18.0,
                        },
                        &sh,
                    );
                }

                let drop_rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: vx + 0.5,
                        top: vy + 0.5,
                        right: vx + vw - 0.5,
                        bottom: vy + vh - 0.5,
                    },
                    radiusX: 16.0,
                    radiusY: 16.0,
                };
                let drop_bg_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F {
                            r: c_top[0],
                            g: c_top[1],
                            b: c_top[2],
                            a: c_top[3] * opacity,
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.55,
                        color: D2D1_COLOR_F {
                            r: c_mid[0],
                            g: c_mid[1],
                            b: c_mid[2],
                            a: c_mid[3] * opacity,
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: D2D1_COLOR_F {
                            r: c_bot[0],
                            g: c_bot[1],
                            b: c_bot[2],
                            a: c_bot[3] * opacity,
                        },
                    },
                ];
                if let Ok(sc) = rt.CreateGradientStopCollection(
                    &drop_bg_stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) {
                    let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: 0.0, y: vy },
                        endPoint: D2D_POINT_2F { x: 0.0, y: vy + vh },
                    };
                    if let Ok(bg) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                        rt.FillRoundedRectangle(&drop_rr, &bg);
                    }
                }
                let drop_border_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F {
                            r: b_top[0],
                            g: b_top[1],
                            b: b_top[2],
                            a: b_top[3] * opacity,
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: D2D1_COLOR_F {
                            r: b_bot[0],
                            g: b_bot[1],
                            b: b_bot[2],
                            a: b_bot[3] * opacity,
                        },
                    },
                ];
                if let Ok(sc) = rt.CreateGradientStopCollection(
                    &drop_border_stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) {
                    let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: 0.0, y: vy },
                        endPoint: D2D_POINT_2F { x: 0.0, y: vy + vh },
                    };
                    if let Ok(bb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                        rt.DrawRoundedRectangle(&drop_rr, &bb, 1.05, None);
                    }
                }

                rt.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: vx + 2.0,
                        top: vy + 2.0,
                        right: vx + vw - 2.0,
                        bottom: (vy + vh - 2.0).max(vy + 2.0),
                    },
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );

                let row_hover_b = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.14 * opacity,
                    },
                    None,
                );

                for (i, app) in self.bg_apps.iter().take(10).enumerate() {
                    let row_p = ((p * 1.35) - (i as f32) * 0.055).clamp(0.0, 1.0);
                    let row_off = (1.0 - row_p) * 8.0;
                    let ry = vy + 6.0 + (i as f32) * V_TRAY_ROW_H + row_off;
                    let row_r = D2D_RECT_F {
                        left: vx + 6.0,
                        top: ry + 2.0,
                        right: vx + vw - 6.0,
                        bottom: ry + V_TRAY_ROW_H - 2.0,
                    };
                    if self.hovered == Some(TopHit::TrayApp(i)) {
                        if let Ok(hb) = &row_hover_b {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: row_r,
                                    radiusX: 10.0,
                                    radiusY: 10.0,
                                },
                                hb,
                            );
                        }
                    }
                    let sz = 22.0 * (0.88 + 0.12 * row_p);
                    let icx = row_r.left + 19.0;
                    let icy = (row_r.top + row_r.bottom) * 0.5;
                    let dst = D2D_RECT_F {
                        left: icx - sz * 0.5,
                        top: icy - sz * 0.5,
                        right: icx + sz * 0.5,
                        bottom: icy + sz * 0.5,
                    };
                    if let Some(bmp) = Self::get_or_create_bitmap(
                        rt,
                        &mut self.bitmap_cache,
                        &mut self.icon_cache,
                        app,
                    ) {
                        rt.DrawBitmap(
                            &bmp,
                            Some(&dst),
                            row_p,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                    if let Ok(nb) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 0.94,
                            g: 0.96,
                            b: 0.99,
                            a: 0.96 * row_p,
                        },
                        None,
                    ) {
                        let nw: Vec<u16> = OsStr::new(&app.name).encode_wide().collect();
                        rt.DrawText(
                            &nw,
                            &self.tray_name_fmt,
                            &D2D_RECT_F {
                                left: row_r.left + 38.0,
                                top: row_r.top,
                                right: row_r.right - 8.0,
                                bottom: row_r.bottom,
                            },
                            &nb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
                rt.PopAxisAlignedClip();
            }
            }

            let _ = rt.EndDraw(None, None);
        }

        surf.present(self.hwnd, self.pos_x, self.pos_y);
    }
}

fn draw_weather_icon(
    rt: &ID2D1DCRenderTarget,
    kind: WeatherKind,
    cx: f32,
    cy: f32,
    alpha: f32,
) {
    unsafe {
        let sun_c = D2D1_COLOR_F {
            r: 1.0,
            g: 0.82,
            b: 0.28,
            a: 0.96 * alpha,
        };
        let cloud_c = D2D1_COLOR_F {
            r: 0.86,
            g: 0.90,
            b: 0.96,
            a: 0.94 * alpha,
        };
        let rain_c = D2D1_COLOR_F {
            r: 0.42,
            g: 0.76,
            b: 1.0,
            a: 0.95 * alpha,
        };
        match kind {
            WeatherKind::Clear => {
                if let Ok(sb) = rt.CreateSolidColorBrush(&sun_c, None) {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: cx, y: cy },
                            radiusX: 5.2,
                            radiusY: 5.2,
                        },
                        &sb,
                    );
                }
            }
            WeatherKind::PartlyCloudy => {
                if let Ok(sb) = rt.CreateSolidColorBrush(&sun_c, None) {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: cx - 3.0,
                                y: cy - 3.0,
                            },
                            radiusX: 4.0,
                            radiusY: 4.0,
                        },
                        &sb,
                    );
                }
                if let Ok(cb) = rt.CreateSolidColorBrush(&cloud_c, None) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cx - 5.5,
                                top: cy - 1.5,
                                right: cx + 7.5,
                                bottom: cy + 5.5,
                            },
                            radiusX: 3.5,
                            radiusY: 3.5,
                        },
                        &cb,
                    );
                }
            }
            WeatherKind::Cloudy | WeatherKind::Fog => {
                if let Ok(cb) = rt.CreateSolidColorBrush(&cloud_c, None) {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: cx - 1.5,
                                y: cy - 2.0,
                            },
                            radiusX: 4.4,
                            radiusY: 4.0,
                        },
                        &cb,
                    );
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cx - 7.0,
                                top: cy - 1.5,
                                right: cx + 7.0,
                                bottom: cy + 5.0,
                            },
                            radiusX: 3.2,
                            radiusY: 3.2,
                        },
                        &cb,
                    );
                }
            }
            WeatherKind::Rain | WeatherKind::Storm | WeatherKind::Snow => {
                if let Ok(cb) = rt.CreateSolidColorBrush(&cloud_c, None) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cx - 6.5,
                                top: cy - 5.5,
                                right: cx + 6.5,
                                bottom: cy + 1.0,
                            },
                            radiusX: 3.2,
                            radiusY: 3.2,
                        },
                        &cb,
                    );
                }
                let drop_c = if kind == WeatherKind::Snow {
                    cloud_c
                } else if kind == WeatherKind::Storm {
                    sun_c
                } else {
                    rain_c
                };
                if let Ok(rb) = rt.CreateSolidColorBrush(&drop_c, None) {
                    for dx in [-3.2_f32, 0.5, 4.0] {
                        rt.DrawLine(
                            D2D_POINT_2F {
                                x: cx + dx,
                                y: cy + 2.5,
                            },
                            D2D_POINT_2F {
                                x: cx + dx - 1.2,
                                y: cy + 6.5,
                            },
                            &rb,
                            1.5,
                            None,
                        );
                    }
                }
            }
        }
    }
}

fn format_italian_clock(fmt: ClockFormat, show_seconds: bool) -> String {
    let st: SYSTEMTIME = unsafe { GetLocalTime() };
    let dow = match st.wDayOfWeek {
        0 => "dom",
        1 => "lun",
        2 => "mar",
        3 => "mer",
        4 => "gio",
        5 => "ven",
        _ => "sab",
    };
    let mon = match st.wMonth {
        1 => "gen",
        2 => "feb",
        3 => "mar",
        4 => "apr",
        5 => "mag",
        6 => "giu",
        7 => "lug",
        8 => "ago",
        9 => "set",
        10 => "ott",
        11 => "nov",
        _ => "dic",
    };
    match fmt {
        ClockFormat::Full24h => {
            if show_seconds {
                format!(
                    "{} {:02} {}  {:02}:{:02}:{:02}",
                    dow, st.wDay, mon, st.wHour, st.wMinute, st.wSecond
                )
            } else {
                format!(
                    "{} {:02} {}  {:02}:{:02}",
                    dow, st.wDay, mon, st.wHour, st.wMinute
                )
            }
        }
        ClockFormat::Full12h => {
            let (h12, ampm) = match st.wHour {
                0 => (12, "AM"),
                1..=11 => (st.wHour, "AM"),
                12 => (12, "PM"),
                h => (h - 12, "PM"),
            };
            if show_seconds {
                format!(
                    "{} {:02} {}  {:02}:{:02}:{:02} {}",
                    dow, st.wDay, mon, h12, st.wMinute, st.wSecond, ampm
                )
            } else {
                format!(
                    "{} {:02} {}  {:02}:{:02} {}",
                    dow, st.wDay, mon, h12, st.wMinute, ampm
                )
            }
        }
        ClockFormat::TimeOnly24h => {
            if show_seconds {
                format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond)
            } else {
                format!("{:02}:{:02}", st.wHour, st.wMinute)
            }
        }
    }
}

static TOP_ISLAND_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct TopBusyGuard;

impl TopBusyGuard {
    #[inline]
    fn try_enter() -> Option<Self> {
        TOP_ISLAND_BUSY
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::Acquire,
                std::sync::atomic::Ordering::Relaxed,
            )
            .ok()
            .map(|_| Self)
    }
}

impl Drop for TopBusyGuard {
    #[inline]
    fn drop(&mut self) {
        TOP_ISLAND_BUSY.store(false, std::sync::atomic::Ordering::Release);
    }
}

unsafe extern "system" fn top_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TopIslandWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let Some(_guard) = TopBusyGuard::try_enter() else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    let top = &mut *ptr;

    match msg {
        WM_TIMER => {
            if wparam.0 == TIMER_TOP_ANIM {
                top.tick_anim();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            top.on_mouse_move(x, y);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            top.on_mouse_leave();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            top.on_left_up(x, y);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            top.on_right_up(x, y);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            top.on_mouse_wheel(delta);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
