use crate::core::config::{
    accent_rgb_key, AccentColor, BackgroundStyle, ClockFormat, PerchHeaderLayout, SurfaceStyleCfg,
    TopIslandConfig, TopIslandMode, TopIslandPosition,
};
use crate::core::icons::IconCache;
use crate::core::layered::{trim_working_set, LayeredSurface};
use crate::core::win_utils::BusyGuard;
use crate::system::lyrics::LyricsSnapshot;
use crate::system::media::MediaState;
use crate::system::sys_monitor::WeatherData;
use crate::system::tray_apps::{list_running_tray_apps, terminate_process_by_pid, BgTrayApp};
use crate::system::windows_tracker::{is_fullscreen_active, is_game_active, launch_app};
use crate::ui::chrome::{draw_surface, global_surface_cfg, SurfaceSpec};
use crate::ui::popups::control_center::{
    read_battery_status, TOP_CMD_MEDIA_NEXT, TOP_CMD_MEDIA_PLAY_PAUSE, TOP_CMD_MEDIA_PREV,
    TOP_CMD_OPEN_SETTINGS, TOP_CMD_TOGGLE_CALENDAR, TOP_CMD_TOGGLE_CC, TOP_CMD_TOGGLE_NOTE,
    TOP_CMD_TOGGLE_TIMER, TOP_CMD_TOGGLE_WEATHER, TOP_CMD_VOL_DOWN, TOP_CMD_VOL_UP,
    WM_TOP_ISLAND_CMD,
};
use crate::ui::popups::timer_popup::TimerSnapshot;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use windows::core::w;
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetWindowLongPtrW, KillTimer, LoadCursorW,
    PostMessageW, RegisterClassW, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CREATESTRUCTW, GWLP_USERDATA, HWND_TOPMOST, IDC_HAND, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SW_HIDE, SW_SHOWNOACTIVATE, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

const TIMER_PERCH_ANIM: usize = 1;
const SHADOW_PAD: i32 = 14;
const COMPACT_H: f32 = 34.0;
const EXPANDED_W: f32 = 468.0;
const EXPANDED_H: f32 = 144.0;

static PERCH_BUSY: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Eq)]
enum PerchHit {
    HeaderDate,
    HeaderWeather,
    HeaderTimer,
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    Action(usize), // 0=CC, 1=Cal, 2=Weather, 3=Timer, 4=Note, 5=BgApps, 6=Settings
    BgApp(usize),
    BgAppClose(usize),
}

struct PerchBanner {
    text: String,
    started: Instant,
    duration_ms: u64,
}

/// PixelPerch-inspired Dynamic Notch anchored flush at top-center of the primary monitor.
/// Shares all existing PillDock data sources (SMTC media, Live Lyrics, weather, timer, notifications)
/// and frees its DIB surface automatically whenever hidden or when `NotchStyle::Classic` is active.
pub struct PixelPerchNotch {
    pub hwnd: HWND,
    owner_hwnd: HWND,
    d2d_factory: ID2D1Factory,
    rt: ID2D1DCRenderTarget,
    title_fmt: IDWriteTextFormat,
    sub_fmt: IDWriteTextFormat,
    center_fmt: IDWriteTextFormat,
    small_fmt: IDWriteTextFormat,
    right_fmt: IDWriteTextFormat,
    surface: Option<LayeredSurface>,
    art_bitmap: Option<(String, ID2D1Bitmap)>,
    icon_cache: IconCache,
    icon_bitmaps: HashMap<String, ID2D1Bitmap>,
    bg_apps: Vec<BgTrayApp>,
    apps_expanded: bool,
    apps_drop_t: f32,

    visible: bool,
    tracking_mouse: bool,
    hovered: Option<PerchHit>,
    cursor_local: Option<(f32, f32)>,
    popup_open: bool,

    // Shared data snapshots
    media: Option<MediaState>,
    lyric_wide: Vec<u16>,
    lyric_track_key: String,
    lyric_line_idx: usize,
    lyric_anim: f32,
    weather: Option<WeatherData>,
    timer_snap: TimerSnapshot,
    banner: Option<PerchBanner>,
    battery_pct: i32,
    charging: bool,
    muted: bool,
    clock_str: String,
    date_str: String,

    // Styling (mirrors TopIslandConfig)
    bg_style: BackgroundStyle,
    bg_style_end: Option<BackgroundStyle>,
    bg_opacity: f32,
    position: TopIslandPosition,
    mode: TopIslandMode,
    clock_format: ClockFormat,
    show_seconds: bool,
    show_weather: bool,
    show_battery: bool,
    show_battery_pct: bool,
    show_tray_btn: bool,
    show_timer_btn: bool,
    show_live_lyrics: bool,
    scale: f32,
    header_layout: PerchHeaderLayout,
    show_quick_bar: bool,
    accent: AccentColor,
    accent_rgb_key: u32,
    surface_cfg: SurfaceStyleCfg,

    // Geometry & spring animation
    monitor_rect: RECT,
    pos_x: i32,
    pos_y: i32,
    cur_w: f32,
    cur_h: f32,
    target_hidden: bool,
    hide_progress: f32,
    target_expanded: bool,
    expand_t: f32,
    expand_vel: f32,
    eq_phase: f32,
    last_hover_at: Option<Instant>,
    anim_running: bool,
}

impl PixelPerchNotch {
    pub fn new(
        hinstance: HINSTANCE,
        owner_hwnd: HWND,
        d2d_factory: ID2D1Factory,
        rt: ID2D1DCRenderTarget,
        dwrite: &IDWriteFactory,
    ) -> windows::core::Result<Box<Self>> {
        let mk_fmt = |size: f32,
                      weight,
                      align|
         -> windows::core::Result<IDWriteTextFormat> {
            unsafe {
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
                Ok(f)
            }
        };

        let title_fmt = mk_fmt(13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let sub_fmt = mk_fmt(11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let center_fmt = mk_fmt(13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let small_fmt = mk_fmt(11.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let right_fmt = mk_fmt(11.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_TRAILING)?;

        let mut perch = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            owner_hwnd,
            d2d_factory,
            rt,
            title_fmt,
            sub_fmt,
            center_fmt,
            small_fmt,
            right_fmt,
            surface: None,
            art_bitmap: None,
            icon_cache: IconCache::new(),
            icon_bitmaps: HashMap::new(),
            bg_apps: Vec::new(),
            apps_expanded: false,
            apps_drop_t: 0.0,
            visible: false,
            tracking_mouse: false,
            hovered: None,
            cursor_local: None,
            popup_open: false,
            media: None,
            lyric_wide: Vec::new(),
            lyric_track_key: String::new(),
            lyric_line_idx: usize::MAX,
            lyric_anim: 1.0,
            weather: None,
            timer_snap: TimerSnapshot {
                active: false,
                running: false,
                remaining_secs: 0,
                total_secs: 0,
            },
            banner: None,
            battery_pct: 100,
            charging: true,
            muted: false,
            clock_str: String::new(),
            date_str: String::new(),
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            bg_opacity: 0.92,
            position: TopIslandPosition::Center,
            mode: TopIslandMode::CompactClock,
            clock_format: ClockFormat::Full24h,
            show_seconds: false,
            show_weather: true,
            show_battery: true,
            show_battery_pct: false,
            show_tray_btn: true,
            show_timer_btn: true,
            show_live_lyrics: true,
            scale: 1.0,
            header_layout: PerchHeaderLayout::Standard,
            show_quick_bar: true,
            accent: AccentColor::Ice,
            accent_rgb_key: accent_rgb_key(AccentColor::Ice),
            surface_cfg: global_surface_cfg(),
            monitor_rect: RECT::default(),
            pos_x: 0,
            pos_y: 0,
            cur_w: 224.0,
            cur_h: COMPACT_H,
            target_hidden: true,
            hide_progress: 1.0,
            target_expanded: false,
            expand_t: 0.0,
            expand_vel: 0.0,
            eq_phase: 0.0,
            last_hover_at: None,
            anim_running: false,
        });

        unsafe {
            let class_name = w!("PillDockPixelPerchClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(perch_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *perch as *mut PixelPerchNotch as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                class_name,
                w!("PillDock PixelPerch"),
                WS_POPUP,
                0,
                0,
                EXPANDED_W as i32 + SHADOW_PAD * 2,
                EXPANDED_H as i32 + SHADOW_PAD * 2,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            perch.hwnd = hwnd;
        }

        Ok(perch)
    }

    pub fn anchor_center_x(&self) -> i32 {
        let mon_w = self.monitor_rect.right - self.monitor_rect.left;
        let half = ((self.cur_w * self.scale) * 0.5).round() as i32;
        match self.position {
            TopIslandPosition::Left => self.monitor_rect.left + 16 + half,
            TopIslandPosition::Center => self.monitor_rect.left + mon_w / 2,
            TopIslandPosition::Right => self.monitor_rect.right - 16 - half,
        }
    }

    pub fn bottom_y(&self) -> i32 {
        // When an external popup opens, notch collapses to compact so popups anchor cleanly below
        self.monitor_rect.top + (COMPACT_H * self.scale).round() as i32 + 8
    }

    pub fn set_popup_open(&mut self, open: bool) {
        if self.popup_open != open {
            self.popup_open = open;
            if open {
                self.target_expanded = false;
                self.apps_expanded = false;
                self.ensure_anim_timer();
            }
        }
    }

    pub fn show_notification(&mut self, text: String, duration_ms: u64, accent: AccentColor) {
        self.accent = accent;
        self.accent_rgb_key = accent_rgb_key(accent);
        self.banner = Some(PerchBanner {
            text,
            started: Instant::now(),
            duration_ms: duration_ms.clamp(2000, 12000),
        });
        if self.target_hidden {
            self.target_hidden = false;
            self.show_if_needed();
        }
        self.ensure_anim_timer();
        if self.visible {
            self.render();
        }
    }

    pub fn dismiss_banner(&mut self) {
        if self.banner.take().is_some() && self.visible {
            self.render();
        }
    }

    pub fn set_timer_state(&mut self, snap: TimerSnapshot, finished: bool, accent: AccentColor) {
        let changed = snap != self.timer_snap;
        self.timer_snap = snap;
        self.accent = accent;
        if finished {
            self.show_notification("Timer terminato!".to_string(), 4200, accent);
        } else if changed && self.visible {
            self.render();
        }
    }

    pub fn set_media_and_lyrics(
        &mut self,
        media: Option<MediaState>,
        lyrics: Option<&LyricsSnapshot>,
        show_lyrics: bool,
    ) {
        let media_changed = match (&self.media, &media) {
            (Some(a), Some(b)) => a.track_key != b.track_key || a.is_playing != b.is_playing,
            (None, None) => false,
            _ => true,
        };
        self.media = media;
        self.show_live_lyrics = show_lyrics;

        let mut lyric_changed = false;
        if let Some(ls) = lyrics.filter(|s| show_lyrics && !s.current.is_empty()) {
            if self.lyric_track_key != ls.track_key || self.lyric_line_idx != ls.line_index {
                self.lyric_track_key.clear();
                self.lyric_track_key.push_str(&ls.track_key);
                self.lyric_line_idx = ls.line_index;
                self.lyric_wide.clear();
                self.lyric_wide
                    .extend(OsStr::new(&ls.current).encode_wide());
                self.lyric_anim = 0.0;
                lyric_changed = true;
            }
        } else if !self.lyric_wide.is_empty() {
            self.lyric_track_key.clear();
            self.lyric_line_idx = usize::MAX;
            self.lyric_wide.clear();
            self.lyric_anim = 1.0;
            lyric_changed = true;
        }

        if (media_changed || lyric_changed) && self.visible {
            self.ensure_anim_timer();
            self.render();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn poll(
        &mut self,
        cfg: &TopIslandConfig,
        hide_delay_ms: u64,
        hide_on_fullscreen: bool,
        muted: bool,
        weather: Option<WeatherData>,
        accent: AccentColor,
        ignore_hwnds: &[HWND],
        monitor_rect: RECT,
    ) {
        self.monitor_rect = monitor_rect;
        let new_scale = cfg.perch_scale.clamp(0.85, 1.30);
        let new_accent_key = accent_rgb_key(accent);
        let new_surface_cfg = global_surface_cfg();
        let style_changed = cfg.bg_style != self.bg_style
            || cfg.bg_style_end != self.bg_style_end
            || (cfg.bg_opacity.clamp(0.75, 0.96) - self.bg_opacity).abs() > 0.005
            || cfg.position != self.position
            || cfg.mode != self.mode
            || cfg.clock_format != self.clock_format
            || cfg.show_seconds != self.show_seconds
            || cfg.show_weather != self.show_weather
            || cfg.show_battery != self.show_battery
            || cfg.show_battery_pct != self.show_battery_pct
            || cfg.show_tray_btn != self.show_tray_btn
            || cfg.show_timer_btn != self.show_timer_btn
            || (new_scale - self.scale).abs() > 0.005
            || cfg.perch_header_layout != self.header_layout
            || cfg.perch_show_quick_bar != self.show_quick_bar
            || new_accent_key != self.accent_rgb_key
            || new_surface_cfg != self.surface_cfg;
        self.bg_style = cfg.bg_style;
        self.bg_style_end = cfg.bg_style_end;
        self.bg_opacity = cfg.bg_opacity.clamp(0.75, 0.96);
        self.position = cfg.position;
        self.mode = cfg.mode;
        self.clock_format = cfg.clock_format;
        self.show_seconds = cfg.show_seconds;
        self.show_weather = cfg.show_weather;
        self.show_battery = cfg.show_battery;
        self.show_battery_pct = cfg.show_battery_pct;
        self.show_tray_btn = cfg.show_tray_btn;
        self.show_timer_btn = cfg.show_timer_btn;
        self.scale = new_scale;
        self.header_layout = cfg.perch_header_layout;
        self.show_quick_bar = cfg.perch_show_quick_bar;
        self.accent = accent;
        self.accent_rgb_key = new_accent_key;
        self.surface_cfg = new_surface_cfg;
        self.muted = muted;
        self.weather = if cfg.show_weather { weather } else { None };
        if !self.show_quick_bar || !self.show_tray_btn {
            self.apps_expanded = false;
        }

        if !cfg.enabled {
            self.force_hide();
            return;
        }

        // Game Mode lock: completely invisible during fullscreen games
        if hide_on_fullscreen && is_game_active(ignore_hwnds, monitor_rect) {
            if !self.target_hidden {
                self.target_hidden = true;
                self.target_expanded = false;
                self.ensure_anim_timer();
            }
            return;
        }

        // Expire banner if needed
        if let Some(b) = &self.banner {
            if b.started.elapsed().as_millis() >= b.duration_ms as u128 {
                self.banner = None;
                self.render();
            }
        }

        let (pct, chg) = read_battery_status();
        self.battery_pct = pct;
        self.charging = chg;

        let (clk, dt) = format_clock_and_date(self.clock_format, self.show_seconds);
        let clock_changed = clk != self.clock_str || dt != self.date_str;
        self.clock_str = clk;
        self.date_str = dt;

        // Cursor detection for CompactClock / AlwaysFull / FullAutoHide modes
        let mut pt = POINT::default();
        let cursor_ok = unsafe { GetCursorPos(&mut pt) }.is_ok();
        let cx = self.anchor_center_x();
        let half_w = ((self.cur_w * self.scale) * 0.5) as i32 + 10;
        let at_top_edge = cursor_ok && pt.y <= self.monitor_rect.top + 6 && (pt.x - cx).abs() <= 180;
        let over_notch = cursor_ok
            && !self.popup_open
            && pt.x >= cx - half_w
            && pt.x <= cx + half_w
            && pt.y >= self.monitor_rect.top
            && pt.y <= self.monitor_rect.top + ((self.cur_h * self.scale) as i32) + 8;
        if over_notch || at_top_edge {
            self.last_hover_at = Some(Instant::now());
        }

        let fs_auto_hide =
            hide_on_fullscreen && is_fullscreen_active(ignore_hwnds, monitor_rect);

        let (want_hidden, want_expanded) = if self.banner.is_some() {
            (false, false)
        } else if fs_auto_hide || self.mode == TopIslandMode::FullAutoHide {
            let delay = hide_delay_ms.clamp(800, 3000) as u128;
            let keep_alive = self
                .last_hover_at
                .map(|t| t.elapsed().as_millis() < delay)
                .unwrap_or(false);
            if self.popup_open {
                (false, false)
            } else if at_top_edge || (self.visible && over_notch) || keep_alive {
                (false, true)
            } else {
                (true, false)
            }
        } else {
            match self.mode {
                TopIslandMode::AlwaysFull => (false, !self.popup_open),
                TopIslandMode::FullAutoHide => unreachable!(),
                TopIslandMode::CompactClock => {
                    if over_notch {
                        (false, true)
                    } else if self.target_expanded {
                        let elapsed = self
                            .last_hover_at
                            .map(|t| t.elapsed().as_millis())
                            .unwrap_or(999);
                        (false, elapsed <= 260)
                    } else {
                        (false, false)
                    }
                }
            }
        };

        if want_hidden != self.target_hidden {
            self.target_hidden = want_hidden;
            if !want_hidden {
                self.show_if_needed();
            }
            self.ensure_anim_timer();
        }
        if want_expanded != self.target_expanded {
            self.target_expanded = want_expanded;
            if !want_expanded {
                self.apps_expanded = false;
                self.hovered = None;
            }
            self.ensure_anim_timer();
        }
        if want_hidden && !self.visible {
            return;
        }

        // Keep gentle equalizer animating only while music is playing & notch is compact
        let playing = self.media.as_ref().map(|m| m.is_playing).unwrap_or(false);
        if playing && !self.target_hidden && self.expand_t < 0.98 {
            self.ensure_anim_timer();
        } else if (clock_changed || style_changed) && self.visible {
            self.render();
        }
    }

    pub fn force_hide(&mut self) {
        self.target_hidden = true;
        self.target_expanded = false;
        self.apps_expanded = false;
        self.apps_drop_t = 0.0;
        self.expand_t = 0.0;
        self.expand_vel = 0.0;
        self.hide_progress = 1.0;
        self.stop_anim_timer();
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.surface = None;
            self.art_bitmap = None;
            self.bg_apps.clear();
            self.icon_bitmaps.clear();
            trim_working_set();
        }
    }

    fn show_if_needed(&mut self) {
        if !self.visible {
            self.visible = true;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
            self.render();
        }
    }

    fn compact_width(&self) -> f32 {
        if self.banner.is_some() {
            return 336.0;
        }
        let playing = self.media.as_ref().map(|m| m.is_playing).unwrap_or(false);
        if playing {
            if self.show_live_lyrics && !self.lyric_wide.is_empty() {
                332.0
            } else {
                268.0
            }
        } else if self.timer_snap.active {
            262.0
        } else {
            218.0
        }
    }

    fn ensure_anim_timer(&mut self) {
        if !self.anim_running {
            unsafe {
                let _ = SetTimer(self.hwnd, TIMER_PERCH_ANIM, 16, None);
            }
            self.anim_running = true;
        }
    }

    fn stop_anim_timer(&mut self) {
        if self.anim_running {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_PERCH_ANIM);
            }
            self.anim_running = false;
        }
    }

    fn tick_animation(&mut self) {
        let mut active = false;

        // 1. Hide/show vertical slide
        let target_h = if self.target_hidden { 1.0_f32 } else { 0.0_f32 };
        let dh = target_h - self.hide_progress;
        if dh.abs() > 0.005 {
            self.hide_progress += dh * 0.24;
            active = true;
        } else {
            self.hide_progress = target_h;
        }

        // 2. Spring-damper expansion (compact <-> interactive hub)
        let target_e = if self.target_expanded && !self.target_hidden {
            1.0_f32
        } else {
            0.0_f32
        };
        let force = (target_e - self.expand_t) * 0.24;
        self.expand_vel = (self.expand_vel + force) * 0.66;
        self.expand_t = (self.expand_t + self.expand_vel).clamp(0.0, 1.06);
        if (target_e - self.expand_t).abs() > 0.004 || self.expand_vel.abs() > 0.004 {
            active = true;
        } else {
            self.expand_t = target_e;
            self.expand_vel = 0.0;
        }

        // 2b. Background apps drawer smooth expand/collapse
        let target_drop = if self.apps_expanded && self.target_expanded && !self.target_hidden {
            1.0_f32
        } else {
            0.0_f32
        };
        let dd = target_drop - self.apps_drop_t;
        if dd.abs() > 0.006 {
            self.apps_drop_t = (self.apps_drop_t + dd * 0.28).clamp(0.0, 1.0);
            active = true;
        } else if (self.apps_drop_t - target_drop).abs() > 0.0 {
            self.apps_drop_t = target_drop;
            if !self.apps_expanded {
                self.bg_apps.clear();
                self.icon_bitmaps.clear();
                trim_working_set();
            }
        }

        // 3. Lyric fade-in
        if self.lyric_anim < 1.0 {
            self.lyric_anim = (self.lyric_anim + 0.11).min(1.0);
            active = true;
        }

        // 4. Subtle equalizer wave only when playing & compact bar is visible
        let playing = self.media.as_ref().map(|m| m.is_playing).unwrap_or(false);
        if playing && !self.target_hidden && self.visible && self.expand_t < 0.98 {
            self.eq_phase = (self.eq_phase + 0.14) % (std::f32::consts::TAU);
            active = true;
        }

        if self.target_hidden && self.hide_progress >= 0.99 {
            self.force_hide();
            return;
        }

        self.render();

        if !active {
            self.stop_anim_timer();
        }
    }

    fn drawer_height(&self) -> f32 {
        if self.apps_drop_t <= 0.01 {
            return 0.0;
        }
        let rows = if self.bg_apps.is_empty() {
            1
        } else {
            self.bg_apps.len().min(8).div_ceil(2)
        };
        (rows as f32 * 34.0 + 12.0) * self.apps_drop_t
    }

    fn base_expanded_h(&self) -> f32 {
        match (self.media.is_some(), self.show_quick_bar) {
            (true, true) => EXPANDED_H,
            (true, false) => 102.0,
            (false, true) => 86.0,
            (false, false) => 42.0,
        }
    }

    fn bg_app_rects(&self) -> Vec<(D2D_RECT_F, D2D_RECT_F)> {
        if self.apps_drop_t < 0.5 || self.bg_apps.is_empty() {
            return Vec::new();
        }
        let ox = SHADOW_PAD as f32;
        let top0 = self.base_expanded_h() + 2.0;
        let pad_x = 14.0;
        let gap_x = 8.0;
        let col_w = (self.cur_w - pad_x * 2.0 - gap_x) * 0.5;
        let mut out = Vec::new();
        for (i, _) in self.bg_apps.iter().take(8).enumerate() {
            let col = (i % 2) as f32;
            let row = (i / 2) as f32;
            let x = ox + pad_x + col * (col_w + gap_x);
            let y = top0 + row * 34.0;
            let card = D2D_RECT_F {
                left: x,
                top: y,
                right: x + col_w,
                bottom: y + 28.0,
            };
            let close = D2D_RECT_F {
                left: card.right - 24.0,
                top: card.top + 4.0,
                right: card.right - 4.0,
                bottom: card.bottom - 4.0,
            };
            out.push((card, close));
        }
        out
    }

    fn hit_rects(&self) -> (D2D_RECT_F, D2D_RECT_F, D2D_RECT_F, D2D_RECT_F, D2D_RECT_F, D2D_RECT_F, [D2D_RECT_F; 7]) {
        let ox = SHADOW_PAD as f32;
        let oy = 0.0_f32;
        let w = self.cur_w;

        let (hdr_date, hdr_weather, hdr_timer) = match self.header_layout {
            PerchHeaderLayout::Standard => (
                D2D_RECT_F { left: ox + 16.0, top: oy + 6.0, right: ox + 178.0, bottom: oy + 32.0 },
                D2D_RECT_F { left: ox + 184.0, top: oy + 6.0, right: ox + 298.0, bottom: oy + 32.0 },
                D2D_RECT_F { left: ox + 300.0, top: oy + 6.0, right: ox + 378.0, bottom: oy + 32.0 },
            ),
            PerchHeaderLayout::Centered => (
                D2D_RECT_F { left: ox + 150.0, top: oy + 6.0, right: ox + 318.0, bottom: oy + 32.0 },
                D2D_RECT_F { left: ox + 16.0, top: oy + 6.0, right: ox + 146.0, bottom: oy + 32.0 },
                D2D_RECT_F { left: ox + 322.0, top: oy + 6.0, right: ox + 390.0, bottom: oy + 32.0 },
            ),
            PerchHeaderLayout::Reversed => (
                D2D_RECT_F { left: ox + w - 180.0, top: oy + 6.0, right: ox + w - 16.0, bottom: oy + 32.0 },
                D2D_RECT_F { left: ox + 94.0, top: oy + 6.0, right: ox + 216.0, bottom: oy + 32.0 },
                D2D_RECT_F { left: ox + 218.0, top: oy + 6.0, right: ox + 286.0, bottom: oy + 32.0 },
            ),
        };

        // Media transport buttons on the right side of the middle row
        let btn_cy = oy + 65.0;
        let prev = D2D_RECT_F {
            left: ox + w - 122.0,
            top: btn_cy - 15.0,
            right: ox + w - 92.0,
            bottom: btn_cy + 15.0,
        };
        let play = D2D_RECT_F {
            left: ox + w - 86.0,
            top: btn_cy - 17.0,
            right: ox + w - 52.0,
            bottom: btn_cy + 17.0,
        };
        let next = D2D_RECT_F {
            left: ox + w - 46.0,
            top: btn_cy - 15.0,
            right: ox + w - 16.0,
            bottom: btn_cy + 15.0,
        };

        // 7 quick action pills (or 6 evenly spaced when App/Tray button is hidden)
        let actions_y = if self.media.is_some() { 100.0 } else { 42.0 };
        let pad_x = 14.0;
        let gap = 5.0;
        let visible_count = if self.show_tray_btn { 7 } else { 6 };
        let avail = w - pad_x * 2.0 - gap * (visible_count as f32 - 1.0);
        let aw = avail / (visible_count as f32);
        let mut actions = [D2D_RECT_F::default(); 7];
        let mut vis_slot = 0usize;
        for (i, slot) in actions.iter_mut().enumerate() {
            if i == 5 && !self.show_tray_btn {
                continue;
            }
            let x = ox + pad_x + (vis_slot as f32) * (aw + gap);
            *slot = D2D_RECT_F {
                left: x,
                top: oy + actions_y,
                right: x + aw,
                bottom: oy + actions_y + 32.0,
            };
            vis_slot += 1;
        }

        (hdr_date, hdr_weather, hdr_timer, prev, play, next, actions)
    }

    fn hit_test(&self, x: i32, y: i32) -> Option<PerchHit> {
        if self.expand_t < 0.65 {
            return None;
        }
        // Map physical client coordinates back into logical unscaled notch coordinates
        let ox = SHADOW_PAD as f32;
        let fx = ox + (x as f32 - ox) / self.scale;
        let fy = (y as f32) / self.scale;
        let in_r = |r: D2D_RECT_F| fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom;
        let (hdr_date, hdr_weather, hdr_timer, prev, play, next, actions) = self.hit_rects();

        if in_r(hdr_date) {
            return Some(PerchHit::HeaderDate);
        }
        if self.weather.is_some() && in_r(hdr_weather) {
            return Some(PerchHit::HeaderWeather);
        }
        if (self.show_timer_btn || self.timer_snap.active) && in_r(hdr_timer) {
            return Some(PerchHit::HeaderTimer);
        }
        if self.media.is_some() {
            if in_r(prev) {
                return Some(PerchHit::MediaPrev);
            }
            if in_r(play) {
                return Some(PerchHit::MediaPlayPause);
            }
            if in_r(next) {
                return Some(PerchHit::MediaNext);
            }
        }
        if self.show_quick_bar {
            for (i, r) in actions.iter().enumerate() {
                if i == 5 && !self.show_tray_btn {
                    continue;
                }
                if in_r(*r) {
                    return Some(PerchHit::Action(i));
                }
            }
        }
        for (i, (card_r, close_r)) in self.bg_app_rects().into_iter().enumerate() {
            if in_r(close_r) {
                return Some(PerchHit::BgAppClose(i));
            }
            if in_r(card_r) {
                return Some(PerchHit::BgApp(i));
            }
        }
        None
    }

    fn send_cmd(&self, cmd: usize) {
        unsafe {
            let _ = PostMessageW(self.owner_hwnd, WM_TOP_ISLAND_CMD, WPARAM(cmd), LPARAM(0));
        }
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        self.last_hover_at = Some(Instant::now());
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
        if !self.popup_open && !self.target_expanded {
            self.target_expanded = true;
            self.ensure_anim_timer();
        }
        let ox = SHADOW_PAD as f32;
        self.cursor_local = Some((ox + (x as f32 - ox) / self.scale, (y as f32) / self.scale));
        let hit = self.hit_test(x, y);
        if hit != self.hovered || crate::ui::chrome::global_surface_cfg().cursor_specular {
            self.hovered = hit;
            self.render();
        }
    }

    fn on_mouse_leave(&mut self) {
        self.tracking_mouse = false;
        self.hovered = None;
        self.cursor_local = None;
        self.last_hover_at = Some(Instant::now());
        if self.visible {
            self.render();
        }
    }

    fn on_left_up(&mut self, x: i32, y: i32) {
        if self.expand_t < 0.65 {
            self.target_expanded = true;
            self.last_hover_at = Some(Instant::now());
            self.ensure_anim_timer();
            return;
        }
        if let Some(hit) = self.hit_test(x, y) {
            match hit {
                PerchHit::HeaderDate | PerchHit::Action(1) => {
                    self.target_expanded = false;
                    self.send_cmd(TOP_CMD_TOGGLE_CALENDAR);
                }
                PerchHit::HeaderWeather | PerchHit::Action(2) => {
                    self.target_expanded = false;
                    self.send_cmd(TOP_CMD_TOGGLE_WEATHER);
                }
                PerchHit::HeaderTimer | PerchHit::Action(3) => {
                    self.target_expanded = false;
                    self.send_cmd(TOP_CMD_TOGGLE_TIMER);
                }
                PerchHit::MediaPrev => self.send_cmd(TOP_CMD_MEDIA_PREV),
                PerchHit::MediaPlayPause => self.send_cmd(TOP_CMD_MEDIA_PLAY_PAUSE),
                PerchHit::MediaNext => self.send_cmd(TOP_CMD_MEDIA_NEXT),
                PerchHit::Action(0) => {
                    self.target_expanded = false;
                    self.send_cmd(TOP_CMD_TOGGLE_CC);
                }
                PerchHit::Action(4) => {
                    self.target_expanded = false;
                    self.apps_expanded = false;
                    self.send_cmd(TOP_CMD_TOGGLE_NOTE);
                }
                PerchHit::Action(5) => {
                    self.apps_expanded = !self.apps_expanded;
                    if self.apps_expanded {
                        self.bg_apps = list_running_tray_apps();
                    }
                    self.last_hover_at = Some(Instant::now());
                    self.ensure_anim_timer();
                    self.render();
                    return;
                }
                PerchHit::Action(6) => {
                    self.target_expanded = false;
                    self.apps_expanded = false;
                    self.send_cmd(TOP_CMD_OPEN_SETTINGS);
                }
                PerchHit::BgApp(idx) => {
                    if let Some(app) = self.bg_apps.get(idx) {
                        launch_app(&app.exe_path, "");
                    }
                    self.target_expanded = false;
                    self.apps_expanded = false;
                }
                PerchHit::BgAppClose(idx) => {
                    if let Some(app) = self.bg_apps.get(idx) {
                        terminate_process_by_pid(app.pid);
                        self.bg_apps.remove(idx);
                        if self.bg_apps.is_empty() {
                            self.apps_expanded = false;
                        }
                        self.render();
                    }
                    return;
                }
                PerchHit::Action(_) => {}
            }
            self.ensure_anim_timer();
        }
    }

    fn on_right_up(&mut self, x: i32, y: i32) {
        if let Some(PerchHit::BgApp(idx) | PerchHit::BgAppClose(idx)) = self.hit_test(x, y) {
            if let Some(app) = self.bg_apps.get(idx) {
                terminate_process_by_pid(app.pid);
                self.bg_apps.remove(idx);
                if self.bg_apps.is_empty() {
                    self.apps_expanded = false;
                }
                self.ensure_anim_timer();
                self.render();
                return;
            }
        }
        self.send_cmd(TOP_CMD_OPEN_SETTINGS);
    }

    fn on_mouse_wheel(&self, delta: i16) {
        if delta > 0 {
            self.send_cmd(TOP_CMD_VOL_UP);
        } else if delta < 0 {
            self.send_cmd(TOP_CMD_VOL_DOWN);
        }
    }

    fn render(&mut self) {
        if !self.visible {
            return;
        }
        let t = self.expand_t.clamp(0.0, 1.0);
        let cw = self.compact_width();
        let exp_h = self.base_expanded_h() + self.drawer_height();
        self.cur_w = cw + (EXPANDED_W - cw) * t;
        self.cur_h = COMPACT_H + (exp_h - COMPACT_H) * t;

        let sc = self.scale;
        let win_w = (self.cur_w * sc).ceil() as i32 + SHADOW_PAD * 2;
        let win_h = (self.cur_h * sc).ceil() as i32 + SHADOW_PAD;
        let cx = self.anchor_center_x();
        self.pos_x = cx - win_w / 2;
        let slide_off = ((self.cur_h * sc + 18.0) * self.hide_progress).round() as i32;
        self.pos_y = self.monitor_rect.top - slide_off;

        let recreate = self
            .surface
            .as_ref()
            .map(|s| s.width != win_w || s.height != win_h)
            .unwrap_or(true);
        if recreate {
            self.surface = LayeredSurface::new(win_w, win_h).ok();
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    self.pos_x,
                    self.pos_y,
                    win_w,
                    win_h,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
            }
        }
        if let Some(surf) = self.surface.as_mut() {
            surf.clear_transparent();
            if surf.bind(&self.rt).is_err() {
                return;
            }
        } else {
            return;
        }

        let rt = &self.rt;
        let ox = SHADOW_PAD as f32;
        let oy = 0.0_f32;
        let pw = self.cur_w;
        let ph = self.cur_h;
        let rad = 16.0 + 6.0 * t;

        unsafe {
            rt.BeginDraw();
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            rt.SetTransform(&Matrix3x2 {
                M11: sc,
                M12: 0.0,
                M21: 0.0,
                M22: sc,
                M31: ox * (1.0 - sc),
                M32: 0.0,
            });
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            // 1-2. Unified Surface Material (Classic / Frosted / LiquidGlass, flush top-attached notch)
            draw_surface(
                rt,
                Some(&self.d2d_factory),
                &SurfaceSpec {
                    rect: D2D_RECT_F {
                        left: ox,
                        top: oy,
                        right: ox + pw,
                        bottom: oy + ph,
                    },
                    radius: rad,
                    screen_rect: RECT {
                        left: self.pos_x + ox.round() as i32,
                        top: self.pos_y,
                        right: self.pos_x + (ox + pw * sc).round() as i32,
                        bottom: self.pos_y + (ph * sc).round() as i32,
                    },
                    monitor_rect: self.monitor_rect,
                    bg_style: self.bg_style,
                    bg_style_end: self.bg_style_end,
                    opacity: self.bg_opacity,
                    accent_rgb: self.accent.rgb(),
                    cursor_local: self.cursor_local,
                    flush_top: true,
                    draw_shadow: true,
                },
                None,
            );

            let (ar, ag, ab) = self.accent.rgb();
            let accent_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F { r: ar, g: ag, b: ab, a: 0.96 },
                None,
            );
            let white_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F { r: 0.96, g: 0.97, b: 0.99, a: 0.96 },
                None,
            );
            let muted_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F { r: 0.72, g: 0.76, b: 0.84, a: 0.88 },
                None,
            );

            // Upload album art bitmap only when track changes
            if let Some(ms) = &self.media {
                if let Some(art) = &ms.album_art {
                    let needs = self
                        .art_bitmap
                        .as_ref()
                        .map(|(k, _)| k != &ms.track_key)
                        .unwrap_or(true);
                    if needs {
                        let props = D2D1_BITMAP_PROPERTIES {
                            pixelFormat: D2D1_PIXEL_FORMAT {
                                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                            },
                            dpiX: 96.0,
                            dpiY: 96.0,
                        };
                        if let Ok(bmp) = rt.CreateBitmap(
                            D2D_SIZE_U { width: art.width, height: art.height },
                            Some(art.bgra.as_ptr() as *const std::ffi::c_void),
                            art.width * 4,
                            &props,
                        ) {
                            self.art_bitmap = Some((ms.track_key.clone(), bmp));
                        }
                    }
                }
            } else if self.art_bitmap.is_some() {
                self.art_bitmap = None;
            }

            // 3. Compact Mode content (fades out cleanly as notch expands)
            if t < 0.45 {
                let ca = (1.0 - t / 0.45).clamp(0.0, 1.0);
                let c_white = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F { r: 0.96, g: 0.97, b: 0.99, a: 0.96 * ca },
                    None,
                );
                let c_accent = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F { r: ar, g: ag, b: ab, a: 0.96 * ca },
                    None,
                );
                let c_muted = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F { r: 0.76, g: 0.80, b: 0.88, a: 0.88 * ca },
                    None,
                );

                if let Some(b) = &self.banner {
                    if let Ok(ab_br) = &c_accent {
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F { x: ox + 18.0, y: oy + COMPACT_H * 0.5 },
                                radiusX: 4.0,
                                radiusY: 4.0,
                            },
                            ab_br,
                        );
                    }
                    if let Ok(wb) = &c_white {
                        let wide: Vec<u16> = OsStr::new(&b.text).encode_wide().collect();
                        rt.DrawText(
                            &wide,
                            &self.title_fmt,
                            &D2D_RECT_F {
                                left: ox + 28.0,
                                top: oy,
                                right: ox + pw - 14.0,
                                bottom: oy + COMPACT_H,
                            },
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                } else if let Some(ms) = self.media.as_ref().filter(|m| m.is_playing) {
                    // Mini album art on the left
                    let mini_r = D2D_RECT_F {
                        left: ox + 12.0,
                        top: oy + 7.0,
                        right: ox + 32.0,
                        bottom: oy + 27.0,
                    };
                    if let Some((_, bmp)) = &self.art_bitmap {
                        let rr = D2D1_ROUNDED_RECT { rect: mini_r, radiusX: 5.0, radiusY: 5.0 };
                        if let (Ok(geo), Ok(layer)) = (
                            self.d2d_factory.CreateRoundedRectangleGeometry(&rr),
                            rt.CreateLayer(None),
                        ) {
                            let lp = D2D1_LAYER_PARAMETERS {
                                contentBounds: mini_r,
                                geometricMask: std::mem::ManuallyDrop::new(Some(geo.into())),
                                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                                maskTransform: Matrix3x2::identity(),
                                opacity: ca,
                                opacityBrush: std::mem::ManuallyDrop::new(None),
                                layerOptions: D2D1_LAYER_OPTIONS_NONE,
                            };
                            rt.PushLayer(&lp, &layer);
                            rt.DrawBitmap(
                                bmp,
                                Some(&mini_r),
                                1.0,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                            rt.PopLayer();
                            let _ = std::mem::ManuallyDrop::into_inner(lp.geometricMask);
                        }
                    }

                    // Center: Live Lyric line (with subtle slide-in) or Track Title
                    if let Ok(wb) = &c_white {
                        let dy = 6.0 * (1.0 - self.lyric_anim);
                        let tr = D2D_RECT_F {
                            left: ox + 38.0,
                            top: oy + dy,
                            right: ox + pw - 36.0,
                            bottom: oy + COMPACT_H + dy,
                        };
                        if self.show_live_lyrics && !self.lyric_wide.is_empty() {
                            rt.DrawText(
                                &self.lyric_wide,
                                &self.center_fmt,
                                &tr,
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        } else {
                            let tw: Vec<u16> = OsStr::new(&ms.title).encode_wide().collect();
                            rt.DrawText(
                                &tw,
                                &self.center_fmt,
                                &tr,
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }

                    // Right: 3 animated equalizer bars
                    if let Ok(eb) = &c_accent {
                        for i in 0..3 {
                            let h = 5.0
                                + 9.0
                                    * (0.5 + 0.5 * (self.eq_phase + i as f32 * 1.9).sin());
                            let bx = ox + pw - 26.0 + (i as f32) * 5.0;
                            let by = oy + (COMPACT_H - h) * 0.5;
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: bx,
                                        top: by,
                                        right: bx + 2.6,
                                        bottom: by + h,
                                    },
                                    radiusX: 1.3,
                                    radiusY: 1.3,
                                },
                                eb,
                            );
                        }
                    }
                } else {
                    // Idle compact notch respecting header_layout & visibility toggles
                    let label = match self.header_layout {
                        PerchHeaderLayout::Standard => {
                            if self.timer_snap.active {
                                format!("{}  ·  ⏱ {}", self.clock_str, self.timer_snap.label())
                            } else if let Some(w) = &self.weather {
                                format!("{}  ·  {}", self.clock_str, w.temp_str)
                            } else {
                                self.clock_str.clone()
                            }
                        }
                        PerchHeaderLayout::Centered => {
                            if let Some(w) = &self.weather {
                                format!("{}  ·  {}", w.temp_str, self.clock_str)
                            } else if self.timer_snap.active {
                                format!("⏱ {}  ·  {}", self.timer_snap.label(), self.clock_str)
                            } else {
                                self.clock_str.clone()
                            }
                        }
                        PerchHeaderLayout::Reversed => {
                            if let Some(w) = &self.weather {
                                format!("{}  ·  {}", w.temp_str, self.clock_str)
                            } else {
                                self.clock_str.clone()
                            }
                        }
                    };
                    let right_pad = if self.show_battery { 36.0 } else { 14.0 };
                    let left_pad = if self.show_battery && self.header_layout == PerchHeaderLayout::Reversed {
                        36.0
                    } else {
                        14.0
                    };
                    if let Ok(wb) = &c_white {
                        let wide: Vec<u16> = OsStr::new(&label).encode_wide().collect();
                        rt.DrawText(
                            &wide,
                            &self.center_fmt,
                            &D2D_RECT_F {
                                left: ox + left_pad,
                                top: oy,
                                right: ox + pw - if self.header_layout == PerchHeaderLayout::Reversed { 14.0 } else { right_pad },
                                bottom: oy + COMPACT_H,
                            },
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    // Compact battery badge (right for Standard/Centered, left for Reversed)
                    if self.show_battery {
                        if let Ok(mb) = &c_muted {
                            let b_str = if self.show_battery_pct {
                                format!("{}%", self.battery_pct)
                            } else if self.charging {
                                "⚡".to_string()
                            } else {
                                "▮".to_string()
                            };
                            let bw: Vec<u16> = OsStr::new(&b_str).encode_wide().collect();
                            let b_rect = if self.header_layout == PerchHeaderLayout::Reversed {
                                D2D_RECT_F { left: ox + 8.0, top: oy, right: ox + 40.0, bottom: oy + COMPACT_H }
                            } else {
                                D2D_RECT_F { left: ox + pw - 40.0, top: oy, right: ox + pw - 8.0, bottom: oy + COMPACT_H }
                            };
                            rt.DrawText(
                                &bw,
                                &self.small_fmt,
                                &b_rect,
                                if self.charging {
                                    c_accent.as_ref().unwrap_or(mb)
                                } else {
                                    mb
                                },
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }
            }

            // 4. Expanded Interactive Hub (fades in smoothly when t > 0.35)
            if t > 0.35 {
                let ea = ((t - 0.35) / 0.65).clamp(0.0, 1.0);
                rt.PushAxisAlignedClip(
                    &D2D_RECT_F { left: ox + 2.0, top: oy, right: ox + pw - 2.0, bottom: oy + ph - 2.0 },
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );

                let (hdr_date, hdr_weather, hdr_timer, prev_r, play_r, next_r, actions) =
                    self.hit_rects();

                let pill_bg = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.08 * ea },
                    None,
                );
                let pill_hov = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.18 * ea },
                    None,
                );

                // Row 1: Date/Clock | Weather | Timer | Battery (positioned per header_layout)
                if let Ok(wb) = &white_b {
                    let dt_str = if self.clock_format == ClockFormat::TimeOnly24h {
                        self.clock_str.clone()
                    } else {
                        format!("{}  ·  {}", self.date_str, self.clock_str)
                    };
                    let wide: Vec<u16> = OsStr::new(&dt_str).encode_wide().collect();
                    let dt_fmt = match self.header_layout {
                        PerchHeaderLayout::Standard => &self.title_fmt,
                        PerchHeaderLayout::Centered => &self.center_fmt,
                        PerchHeaderLayout::Reversed => &self.right_fmt,
                    };
                    rt.DrawText(
                        &wide,
                        dt_fmt,
                        &hdr_date,
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                if let (Some(w), Ok(mb)) = (&self.weather, &muted_b) {
                    let ws = if !w.city.is_empty() && w.city != "Meteo locale" {
                        format!("{} {}", w.temp_str, w.city)
                    } else {
                        format!("{} {}", w.temp_str, w.condition)
                    };
                    let wide: Vec<u16> = OsStr::new(&ws).encode_wide().collect();
                    rt.DrawText(
                        &wide,
                        &self.sub_fmt,
                        &hdr_weather,
                        mb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                if self.timer_snap.active {
                    if let Ok(ab_br) = &accent_b {
                        let ts = format!("⏱ {}", self.timer_snap.label());
                        let wide: Vec<u16> = OsStr::new(&ts).encode_wide().collect();
                        rt.DrawText(
                            &wide,
                            &self.small_fmt,
                            &hdr_timer,
                            ab_br,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
                if self.show_battery {
                    if let Ok(mb) = &muted_b {
                        let bat = if self.show_battery_pct {
                            format!(
                                "{}{}%",
                                if self.charging { "⚡ " } else { "" },
                                self.battery_pct
                            )
                        } else if self.charging {
                            "⚡ Carica".to_string()
                        } else {
                            "▮ Batt.".to_string()
                        };
                        let wide: Vec<u16> = OsStr::new(&bat).encode_wide().collect();
                        let (b_rect, b_fmt) = if self.header_layout == PerchHeaderLayout::Reversed {
                            (
                                D2D_RECT_F { left: ox + 16.0, top: oy + 6.0, right: ox + 86.0, bottom: oy + 32.0 },
                                &self.sub_fmt,
                            )
                        } else {
                            (
                                D2D_RECT_F { left: ox + pw - 86.0, top: oy + 6.0, right: ox + pw - 16.0, bottom: oy + 32.0 },
                                &self.right_fmt,
                            )
                        };
                        rt.DrawText(
                            &wide,
                            b_fmt,
                            &b_rect,
                            if self.charging {
                                accent_b.as_ref().unwrap_or(mb)
                            } else {
                                mb
                            },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                // Row 2: Media Player or Quick Search Pill
                if let Some(ms) = &self.media {
                    // Glass media strip background
                    if let Ok(pb) = &pill_bg {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: ox + 14.0,
                                    top: oy + 38.0,
                                    right: ox + pw - 14.0,
                                    bottom: oy + 92.0,
                                },
                                radiusX: 14.0,
                                radiusY: 14.0,
                            },
                            pb,
                        );
                    }
                    // Album cover 44x44
                    let art_r = D2D_RECT_F {
                        left: ox + 20.0,
                        top: oy + 43.0,
                        right: ox + 64.0,
                        bottom: oy + 87.0,
                    };
                    if let Some((_, bmp)) = &self.art_bitmap {
                        let rr = D2D1_ROUNDED_RECT { rect: art_r, radiusX: 9.0, radiusY: 9.0 };
                        if let (Ok(geo), Ok(layer)) = (
                            self.d2d_factory.CreateRoundedRectangleGeometry(&rr),
                            rt.CreateLayer(None),
                        ) {
                            let lp = D2D1_LAYER_PARAMETERS {
                                contentBounds: art_r,
                                geometricMask: std::mem::ManuallyDrop::new(Some(geo.into())),
                                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                                maskTransform: Matrix3x2::identity(),
                                opacity: ea,
                                opacityBrush: std::mem::ManuallyDrop::new(None),
                                layerOptions: D2D1_LAYER_OPTIONS_NONE,
                            };
                            rt.PushLayer(&lp, &layer);
                            rt.DrawBitmap(
                                bmp,
                                Some(&art_r),
                                1.0,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                            rt.PopLayer();
                            let _ = std::mem::ManuallyDrop::into_inner(lp.geometricMask);
                        }
                    }

                    // Track title & artist (or live lyric line)
                    let text_r = ox + pw - 130.0;
                    if let Ok(wb) = &white_b {
                        let tw: Vec<u16> = OsStr::new(&ms.title).encode_wide().collect();
                        rt.DrawText(
                            &tw,
                            &self.title_fmt,
                            &D2D_RECT_F {
                                left: ox + 74.0,
                                top: oy + 44.0,
                                right: text_r,
                                bottom: oy + 65.0,
                            },
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    if self.show_live_lyrics && !self.lyric_wide.is_empty() {
                        if let Ok(ab_br) = &accent_b {
                            rt.DrawText(
                                &self.lyric_wide,
                                &self.sub_fmt,
                                &D2D_RECT_F {
                                    left: ox + 74.0,
                                    top: oy + 65.0,
                                    right: text_r,
                                    bottom: oy + 85.0,
                                },
                                ab_br,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    } else if let Ok(mb) = &muted_b {
                        let aw: Vec<u16> = OsStr::new(&ms.artist).encode_wide().collect();
                        rt.DrawText(
                            &aw,
                            &self.sub_fmt,
                            &D2D_RECT_F {
                                left: ox + 74.0,
                                top: oy + 65.0,
                                right: text_r,
                                bottom: oy + 85.0,
                            },
                            mb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    // Transport buttons (Prev / Play-Pause / Next)
                    for (kind, r, glyph_txt) in [
                        (PerchHit::MediaPrev, prev_r, "⏮"),
                        (
                            PerchHit::MediaPlayPause,
                            play_r,
                            if ms.is_playing { "⏸" } else { "▶" },
                        ),
                        (PerchHit::MediaNext, next_r, "⏭"),
                    ] {
                        let is_hov = self.hovered == Some(kind);
                        let is_play = kind == PerchHit::MediaPlayPause;
                        let bg = if is_play {
                            accent_b.as_ref().ok()
                        } else if is_hov {
                            pill_hov.as_ref().ok()
                        } else {
                            pill_bg.as_ref().ok()
                        };
                        if let Some(b) = bg {
                            let rad_b = (r.right - r.left) * 0.5;
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT { rect: r, radiusX: rad_b, radiusY: rad_b },
                                b,
                            );
                        }
                        if let Ok(wb) = &white_b {
                            let gw: Vec<u16> = OsStr::new(glyph_txt).encode_wide().collect();
                            rt.DrawText(
                                &gw,
                                &self.center_fmt,
                                &r,
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }

                // Row 3: 7 Quick Action Pills (optional)
                if self.show_quick_bar {
                    let labels = [
                        if self.muted { "Muto" } else { "Controlli" },
                        "Calendario",
                        "Meteo",
                        "Timer",
                        "Note",
                        if self.apps_expanded { "App ▴" } else { "App ▾" },
                        "Opzioni",
                    ];
                    for (i, (r, lbl)) in actions.iter().zip(labels.iter()).enumerate() {
                        if i == 5 && !self.show_tray_btn {
                            continue;
                        }
                        let is_hov = self.hovered == Some(PerchHit::Action(i));
                        let is_active_apps = i == 5 && self.apps_expanded;
                        let bg = if is_active_apps {
                            accent_b.as_ref().ok()
                        } else if is_hov {
                            pill_hov.as_ref().ok()
                        } else {
                            pill_bg.as_ref().ok()
                        };
                        if let Some(b) = bg {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT { rect: *r, radiusX: 10.0, radiusY: 10.0 },
                                b,
                            );
                        }
                        if let Ok(wb) = &white_b {
                            let lw: Vec<u16> = OsStr::new(lbl).encode_wide().collect();
                            rt.DrawText(
                                &lw,
                                &self.small_fmt,
                                r,
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }

                // Row 4: Expandable Background Apps Drawer (2-column grid with icons + `×` close)
                if self.apps_drop_t > 0.35 {
                    let da = ((self.apps_drop_t - 0.35) / 0.65).clamp(0.0, 1.0) * ea;
                    if self.bg_apps.is_empty() {
                        if let Ok(mb) = &muted_b {
                            let msg = "Nessuna app in background rilevata";
                            let mw: Vec<u16> = OsStr::new(msg).encode_wide().collect();
                            let top0 = self.base_expanded_h() + 4.0;
                            rt.DrawText(
                                &mw,
                                &self.small_fmt,
                                &D2D_RECT_F {
                                    left: ox + 16.0,
                                    top: top0,
                                    right: ox + pw - 16.0,
                                    bottom: top0 + 26.0,
                                },
                                mb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    } else {
                        let app_rects = self.bg_app_rects();
                        let apps_snapshot: Vec<(String, String)> = self
                            .bg_apps
                            .iter()
                            .take(app_rects.len())
                            .map(|a| (a.exe_path.clone(), a.name.clone()))
                            .collect();
                        for (i, ((exe, name), (card_r, close_r))) in
                            apps_snapshot.iter().zip(app_rects.iter()).enumerate()
                        {
                            let row_hov = matches!(
                                self.hovered,
                                Some(PerchHit::BgApp(k)) | Some(PerchHit::BgAppClose(k)) if k == i
                            );
                            let close_hov = self.hovered == Some(PerchHit::BgAppClose(i));
                            if let Ok(bg) = if row_hov { &pill_hov } else { &pill_bg } {
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT { rect: *card_r, radiusX: 9.0, radiusY: 9.0 },
                                    bg,
                                );
                            }
                            // Upload icon bitmap once per exe_path
                            if !self.icon_bitmaps.contains_key(exe) {
                                if let Some(icon) = self.icon_cache.get_or_load(exe, exe, None) {
                                    let props = D2D1_BITMAP_PROPERTIES {
                                        pixelFormat: D2D1_PIXEL_FORMAT {
                                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                                        },
                                        dpiX: 96.0,
                                        dpiY: 96.0,
                                    };
                                    if let Ok(bmp) = rt.CreateBitmap(
                                        D2D_SIZE_U { width: icon.width, height: icon.height },
                                        Some(icon.bgra.as_ptr() as *const std::ffi::c_void),
                                        icon.width * 4,
                                        &props,
                                    ) {
                                        self.icon_bitmaps.insert(exe.clone(), bmp);
                                    }
                                }
                            }
                            if let Some(bmp) = self.icon_bitmaps.get(exe) {
                                let ir = D2D_RECT_F {
                                    left: card_r.left + 7.0,
                                    top: card_r.top + 5.0,
                                    right: card_r.left + 25.0,
                                    bottom: card_r.top + 23.0,
                                };
                                rt.DrawBitmap(
                                    bmp,
                                    Some(&ir),
                                    da,
                                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                    None,
                                );
                            }
                            if let Ok(wb) = &white_b {
                                let nw: Vec<u16> = OsStr::new(name).encode_wide().collect();
                                rt.DrawText(
                                    &nw,
                                    &self.sub_fmt,
                                    &D2D_RECT_F {
                                        left: card_r.left + 30.0,
                                        top: card_r.top,
                                        right: close_r.left - 2.0,
                                        bottom: card_r.bottom,
                                    },
                                    wb,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                            if row_hov {
                                if close_hov {
                                    if let Ok(rb) = rt.CreateSolidColorBrush(
                                        &D2D1_COLOR_F { r: 0.90, g: 0.28, b: 0.30, a: 0.85 * da },
                                        None,
                                    ) {
                                        rt.FillRoundedRectangle(
                                            &D2D1_ROUNDED_RECT { rect: *close_r, radiusX: 6.0, radiusY: 6.0 },
                                            &rb,
                                        );
                                    }
                                }
                                if let Ok(wb) = &white_b {
                                    let xw: Vec<u16> = OsStr::new("×").encode_wide().collect();
                                    rt.DrawText(
                                        &xw,
                                        &self.small_fmt,
                                        close_r,
                                        wb,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                }
                            }
                        }
                    }
                }

                rt.PopAxisAlignedClip();
            }

            rt.SetTransform(&Matrix3x2::identity());
            let _ = rt.EndDraw(None, None);
        }

        if let Some(surf) = &self.surface {
            surf.present(self.hwnd, self.pos_x, self.pos_y);
        }
    }
}

fn format_clock_and_date(fmt: ClockFormat, show_seconds: bool) -> (String, String) {
    let st = unsafe { GetLocalTime() };
    let days = ["dom", "lun", "mar", "mer", "gio", "ven", "sab"];
    let months = [
        "gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic",
    ];
    let dow = days.get(st.wDayOfWeek as usize).copied().unwrap_or("");
    let mon = months
        .get((st.wMonth as usize).saturating_sub(1))
        .copied()
        .unwrap_or("");
    let date = format!("{} {} {}", dow, st.wDay, mon);
    let time = match fmt {
        ClockFormat::Full12h => {
            let suffix = if st.wHour >= 12 { "PM" } else { "AM" };
            let h12 = match st.wHour % 12 {
                0 => 12,
                h => h,
            };
            if show_seconds {
                format!("{:02}:{:02}:{:02} {}", h12, st.wMinute, st.wSecond, suffix)
            } else {
                format!("{:02}:{:02} {}", h12, st.wMinute, suffix)
            }
        }
        ClockFormat::Full24h | ClockFormat::TimeOnly24h => {
            if show_seconds {
                format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond)
            } else {
                format!("{:02}:{:02}", st.wHour, st.wMinute)
            }
        }
    };
    (time, date)
}

unsafe extern "system" fn perch_wnd_proc(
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
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PixelPerchNotch;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let Some(_guard) = BusyGuard::try_enter(&PERCH_BUSY) else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    let perch = &mut *ptr;

    match msg {
        WM_TIMER => {
            if wparam.0 == TIMER_PERCH_ANIM {
                perch.tick_animation();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            perch.on_mouse_move(x, y);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            perch.on_mouse_leave();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            perch.on_left_up(x, y);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            perch.on_right_up(x, y);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            perch.on_mouse_wheel(delta);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
