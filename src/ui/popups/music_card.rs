use crate::core::config::{accent_rgb_key, AccentColor, BackgroundStyle, SurfaceMode, SurfaceStyleCfg};
use crate::core::layered::{trim_working_set, LayeredSurface};
use crate::core::win_utils::{
    apply_resize_cursor, apply_resize_drag, hit_test_resize_edges, is_alt_pressed,
    primary_monitor_rect,
};
use crate::system::audio_viz::{AudioVizSnapshot, VIZ_BANDS};
use crate::system::lyrics::LyricsSnapshot;
use crate::system::media::{MediaCommand, MediaState};
use crate::ui::chrome::{draw_surface, global_surface_cfg, SurfaceSpec};
use std::f32::consts::PI;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1PathGeometry, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetWindowLongPtrW, KillTimer, LoadCursorW,
    PostMessageW, RegisterClassW, SetCursor, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CREATESTRUCTW, CS_DBLCLKS, GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, IDC_HAND, MINMAXINFO,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, WINDOWPOS, WM_APP,
    WM_GETMINMAXINFO, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCCREATE, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WM_WINDOWPOSCHANGED, WM_WINDOWPOSCHANGING,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::Foundation::Numerics::Matrix3x2;

pub const WM_MUSIC_CARD_CMD: u32 = WM_APP + 10;
pub const MUSIC_CMD_PREV: usize = 1;
pub const MUSIC_CMD_PLAY_PAUSE: usize = 2;
pub const MUSIC_CMD_NEXT: usize = 3;
pub const MUSIC_CMD_REDOCK: usize = 4;
pub const MUSIC_CMD_POS_SAVED: usize = 5;
pub const MUSIC_CMD_VOL_UP: usize = 6;
pub const MUSIC_CMD_VOL_DOWN: usize = 7;

const TIMER_FLUID: usize = 1;
const TIMER_SAVE_BOUNDS: usize = 2;

const DEFAULT_CARD_W: i32 = 220;
const DEFAULT_CARD_H: i32 = 300;
const MIN_CARD_W: i32 = 170;
const MAX_CARD_W: i32 = 420;
const MIN_CARD_H: i32 = 230;
const MAX_CARD_H: i32 = 560;
const RESIZE_GRAB: f32 = 8.0;
const GRIP_SIZE: f32 = 16.0;
/// Generous transparent canvas margin so ferrofluid spikes, tendrils & droplets deform freely
const FLUID_PAD: i32 = 38;

/// Proportional layout snapshot computed deterministically from `(card_w, card_h)`.
#[derive(Clone, Copy)]
struct CardMetrics {
    scale: f32,
    radius: f32,
    art_radius: f32,
    art_rect: D2D_RECT_F,
    title_rect: D2D_RECT_F,
    artist_rect: D2D_RECT_F,
    prev_rect: D2D_RECT_F,
    play_rect: D2D_RECT_F,
    next_rect: D2D_RECT_F,
    redock_rect: D2D_RECT_F,
    lyrics_rect: D2D_RECT_F,
    grip_rect: D2D_RECT_F,
}

impl CardMetrics {
    fn compute(card_w: i32, card_h: i32) -> Self {
        let ox = FLUID_PAD as f32;
        let oy = FLUID_PAD as f32;
        let cw = card_w as f32;
        let ch = card_h as f32;
        let scale = ((cw / DEFAULT_CARD_W as f32).min(ch / DEFAULT_CARD_H as f32)).clamp(0.75, 1.95);
        let pad = (16.0 * scale).clamp(11.0, 28.0);
        let radius = (22.0 * scale).clamp(16.0, 34.0);
        let art_radius = (14.0 * scale).clamp(10.0, 22.0);

        let play_sz = (36.0 * scale).clamp(28.0, 56.0);
        let side_sz = (28.0 * scale).clamp(22.0, 44.0);
        let btn_gap = (16.0 * scale).clamp(10.0, 28.0);
        let bottom_pad = (14.0 * scale).clamp(10.0, 24.0);
        let cx = ox + cw * 0.5;
        let row_cy = oy + ch - bottom_pad - play_sz * 0.5;

        let play_rect = D2D_RECT_F {
            left: cx - play_sz * 0.5,
            top: row_cy - play_sz * 0.5,
            right: cx + play_sz * 0.5,
            bottom: row_cy + play_sz * 0.5,
        };
        let prev_rect = D2D_RECT_F {
            left: play_rect.left - btn_gap - side_sz,
            top: row_cy - side_sz * 0.5,
            right: play_rect.left - btn_gap,
            bottom: row_cy + side_sz * 0.5,
        };
        let next_rect = D2D_RECT_F {
            left: play_rect.right + btn_gap,
            top: row_cy - side_sz * 0.5,
            right: play_rect.right + btn_gap + side_sz,
            bottom: row_cy + side_sz * 0.5,
        };

        let artist_h = (17.0 * scale).clamp(13.0, 28.0);
        let title_h = (21.0 * scale).clamp(16.0, 34.0);
        let artist_bot = play_rect.top - (8.0 * scale).clamp(5.0, 14.0);
        let artist_top = artist_bot - artist_h;
        let title_bot = artist_top - (1.0 * scale).clamp(0.0, 3.0);
        let title_top = title_bot - title_h;

        let title_rect = D2D_RECT_F {
            left: ox + pad,
            top: title_top,
            right: ox + cw - pad,
            bottom: title_bot,
        };
        let artist_rect = D2D_RECT_F {
            left: ox + pad,
            top: artist_top,
            right: ox + cw - pad,
            bottom: artist_bot,
        };

        let art_gap = (8.0 * scale).clamp(5.0, 14.0);
        let art_avail_h = (title_top - (oy + pad) - art_gap).max(56.0);
        let art_avail_w = (cw - pad * 2.0).max(56.0);
        let art_sz = art_avail_w.min(art_avail_h);
        let art_left = ox + (cw - art_sz) * 0.5;
        let art_top = oy + pad + ((art_avail_h - art_sz) * 0.5).max(0.0);
        let art_rect = D2D_RECT_F {
            left: art_left,
            top: art_top,
            right: art_left + art_sz,
            bottom: art_top + art_sz,
        };

        let corner_btn = (24.0 * scale).clamp(20.0, 36.0);
        let inset = (6.0 * scale).clamp(4.0, 10.0);
        let redock_rect = D2D_RECT_F {
            left: art_rect.right - corner_btn - inset,
            top: art_rect.top + inset,
            right: art_rect.right - inset,
            bottom: art_rect.top + inset + corner_btn,
        };
        let lyrics_rect = D2D_RECT_F {
            left: art_rect.left + inset,
            top: art_rect.top + inset,
            right: art_rect.left + inset + corner_btn,
            bottom: art_rect.top + inset + corner_btn,
        };

        let grip_rect = D2D_RECT_F {
            left: ox + cw - GRIP_SIZE - 4.0,
            top: oy + ch - GRIP_SIZE - 4.0,
            right: ox + cw - 4.0,
            bottom: oy + ch - 4.0,
        };

        Self {
            scale,
            radius,
            art_radius,
            art_rect,
            title_rect,
            artist_rect,
            prev_rect,
            play_rect,
            next_rect,
            redock_rect,
            lyrics_rect,
            grip_rect,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CardButton {
    Prev,
    PlayPause,
    Next,
    Redock,
    LyricsToggle,
}

pub struct MusicCardWindow {
    pub hwnd: HWND,
    owner_hwnd: HWND,
    d2d_factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    rt: ID2D1DCRenderTarget,
    title_format: IDWriteTextFormat,
    artist_format: IDWriteTextFormat,
    lyric_active_fmt: IDWriteTextFormat,
    lyric_dim_fmt: IDWriteTextFormat,
    last_font_scale: f32,
    surface: Option<LayeredSurface>,
    art_bitmap: Option<(String, ID2D1Bitmap)>,
    media_state: Option<MediaState>,

    pub detached: bool,
    visible: bool,
    pub pos_x: i32,
    pub pos_y: i32,
    pub card_w: i32,
    pub card_h: i32,

    hovered_btn: Option<CardButton>,
    card_hovered: bool,
    cursor_local: Option<(f32, f32)>,
    tracking_mouse: bool,
    bg_style: BackgroundStyle,
    bg_style_end: Option<BackgroundStyle>,
    bg_opacity: f32,
    accent: AccentColor,
    accent_rgb_key: u32,
    surface_cfg: SurfaceStyleCfg,
    monitor_rect: RECT,

    // Drag, edge-resize & external AHK sync state
    dragging: bool,
    drag_offset_x: i32,
    drag_offset_y: i32,
    resizing_edges: u8,
    hover_resize_edges: u8,
    resize_start_mouse: POINT,
    resize_start_bounds: (i32, i32, i32, i32),
    in_internal_present: bool,
    dock_snap_y: i32,

    // Ferrofluid spring-damper physics state
    last_pos_x: f32,
    last_pos_y: f32,
    vel_x: f32,
    vel_y: f32,
    wobble_x: f32,
    wobble_y: f32,
    wobble_vx: f32,
    wobble_vy: f32,
    fluid_energy: f32, // 0.0 = calm resting card, 1.0+ = intense ferrofluid spikes & droplets
    dock_pull: f32,    // 0.0..1.0 downward magnetic tendril pull toward the dock
    pop_scale: f32,    // elastic pop-in scale on detach / snap-out on attach
    pop_vel: f32,
    phase: f32,
    snapping_back: bool,
    anim_running: bool,
    viz: AudioVizSnapshot,
    viz_intensity: f32,

    // Synchronized 3-line Live Lyrics overlay state (pre-encoded UTF-16 -> zero render allocs)
    lyrics_enabled: bool,
    lyrics_overlay_on: bool,
    lyric_track_key: String,
    lyric_line_idx: usize,
    lyric_prev_wide: Vec<u16>,
    lyric_cur_wide: Vec<u16>,
    lyric_next_wide: Vec<u16>,
    lyric_anim: f32,
}

impl MusicCardWindow {
    pub fn new(
        hinstance: HINSTANCE,
        owner_hwnd: HWND,
        d2d_factory: ID2D1Factory,
        rt: ID2D1DCRenderTarget,
        dwrite: &IDWriteFactory,
    ) -> windows::core::Result<Box<Self>> {
        let (title_format, artist_format, lyric_active_fmt, lyric_dim_fmt) =
            Self::create_text_formats(dwrite, 1.0)?;

        let mut card = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            owner_hwnd,
            d2d_factory,
            dwrite: dwrite.clone(),
            rt,
            title_format,
            artist_format,
            lyric_active_fmt,
            lyric_dim_fmt,
            last_font_scale: 1.0,
            surface: None,
            art_bitmap: None,
            media_state: None,
            detached: false,
            visible: false,
            pos_x: 100,
            pos_y: 100,
            card_w: DEFAULT_CARD_W,
            card_h: DEFAULT_CARD_H,
            hovered_btn: None,
            card_hovered: false,
            cursor_local: None,
            tracking_mouse: false,
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            bg_opacity: 0.90,
            accent: AccentColor::Ice,
            accent_rgb_key: accent_rgb_key(AccentColor::Ice),
            surface_cfg: global_surface_cfg(),
            monitor_rect: primary_monitor_rect(),
            dragging: false,
            drag_offset_x: 0,
            drag_offset_y: 0,
            resizing_edges: 0,
            hover_resize_edges: 0,
            resize_start_mouse: POINT::default(),
            resize_start_bounds: (100, 100, DEFAULT_CARD_W, DEFAULT_CARD_H),
            in_internal_present: false,
            dock_snap_y: 900,
            last_pos_x: 100.0,
            last_pos_y: 100.0,
            vel_x: 0.0,
            vel_y: 0.0,
            wobble_x: 0.0,
            wobble_y: 0.0,
            wobble_vx: 0.0,
            wobble_vy: 0.0,
            fluid_energy: 0.0,
            dock_pull: 0.0,
            pop_scale: 1.0,
            pop_vel: 0.0,
            phase: 0.0,
            snapping_back: false,
            anim_running: false,
            viz: AudioVizSnapshot::default(),
            viz_intensity: 1.0,
            lyrics_enabled: true,
            lyrics_overlay_on: true,
            lyric_track_key: String::new(),
            lyric_line_idx: usize::MAX,
            lyric_prev_wide: Vec::new(),
            lyric_cur_wide: Vec::new(),
            lyric_next_wide: Vec::new(),
            lyric_anim: 1.0,
        });

        unsafe {
            let class_name = w!("PillDockMusicCardClass");
            let wc = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(music_card_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *card as *mut MusicCardWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                class_name,
                w!("PillDock Music"),
                WS_POPUP,
                0,
                0,
                DEFAULT_CARD_W + FLUID_PAD * 2,
                DEFAULT_CARD_H + FLUID_PAD * 2,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            card.hwnd = hwnd;
        }

        Ok(card)
    }

    fn create_text_formats(
        dwrite: &IDWriteFactory,
        scale: f32,
    ) -> windows::core::Result<(
        IDWriteTextFormat,
        IDWriteTextFormat,
        IDWriteTextFormat,
        IDWriteTextFormat,
    )> {
        let make = |size: f32, weight, wrap| unsafe {
            let f = dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("it-IT"),
            )?;
            let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(wrap);
            Ok::<_, windows::core::Error>(f)
        };
        Ok((
            make(
                (14.5 * scale).clamp(11.5, 24.0),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            )?,
            make(
                (12.0 * scale).clamp(9.5, 19.0),
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            )?,
            make(
                (13.0 * scale).clamp(10.0, 21.0),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_WORD_WRAPPING_WRAP,
            )?,
            make(
                (11.0 * scale).clamp(8.5, 17.5),
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_WORD_WRAPPING_WRAP,
            )?,
        ))
    }

    fn ensure_text_formats(&mut self, scale: f32) {
        if (scale - self.last_font_scale).abs() < 0.03 {
            return;
        }
        if let Ok((t, a, la, ld)) = Self::create_text_formats(&self.dwrite, scale) {
            self.title_format = t;
            self.artist_format = a;
            self.lyric_active_fmt = la;
            self.lyric_dim_fmt = ld;
            self.last_font_scale = scale;
        }
    }

    pub fn set_saved_size(&mut self, width: Option<i32>, height: Option<i32>) {
        let nw = width.unwrap_or(DEFAULT_CARD_W).clamp(MIN_CARD_W, MAX_CARD_W);
        let nh = height.unwrap_or(DEFAULT_CARD_H).clamp(MIN_CARD_H, MAX_CARD_H);
        if nw != self.card_w || nh != self.card_h {
            self.card_w = nw;
            self.card_h = nh;
            self.surface = None;
        }
    }

    fn schedule_debounced_save(&self) {
        unsafe {
            SetTimer(self.hwnd, TIMER_SAVE_BOUNDS, 300, None);
        }
    }

    pub fn set_theme(
        &mut self,
        bg_style: BackgroundStyle,
        bg_style_end: Option<BackgroundStyle>,
        bg_opacity: f32,
        accent: AccentColor,
        monitor_rect: RECT,
    ) {
        let new_accent_key = accent_rgb_key(accent);
        let new_surface = global_surface_cfg();
        let changed = self.bg_style != bg_style
            || self.bg_style_end != bg_style_end
            || (self.bg_opacity - bg_opacity).abs() > 0.005
            || self.accent_rgb_key != new_accent_key
            || self.surface_cfg != new_surface;
        self.bg_style = bg_style;
        self.bg_style_end = bg_style_end;
        self.bg_opacity = bg_opacity.clamp(0.75, 0.96);
        self.accent = accent;
        self.accent_rgb_key = new_accent_key;
        self.surface_cfg = new_surface;
        self.monitor_rect = monitor_rect;
        if changed && self.visible {
            self.render();
        }
    }

    pub fn restore_detached_state(
        &mut self,
        x: Option<i32>,
        y: Option<i32>,
        width: Option<i32>,
        height: Option<i32>,
        monitor_rect: RECT,
    ) {
        self.set_saved_size(width, height);
        let win_w = self.card_w + FLUID_PAD * 2;
        let win_h = self.card_h + FLUID_PAD * 2;
        self.detached = true;
        self.monitor_rect = monitor_rect;
        self.dock_snap_y = monitor_rect.bottom - 95;
        self.pos_x = x
            .unwrap_or(monitor_rect.right - win_w - 24)
            .clamp(monitor_rect.left, monitor_rect.right - win_w);
        self.pos_y = y
            .unwrap_or(monitor_rect.bottom - win_h - 110)
            .clamp(monitor_rect.top, monitor_rect.bottom - win_h);
        self.last_pos_x = self.pos_x as f32;
        self.last_pos_y = self.pos_y as f32;
    }

    pub fn detach_at(
        &mut self,
        center_x: i32,
        center_y: i32,
        monitor_rect: RECT,
        media: Option<MediaState>,
        begin_drag: bool,
    ) {
        self.detached = true;
        self.snapping_back = false;
        self.media_state = media;
        self.monitor_rect = monitor_rect;
        self.dock_snap_y = monitor_rect.bottom - 95;

        let win_w = self.card_w + FLUID_PAD * 2;
        let win_h = self.card_h + FLUID_PAD * 2;
        self.pos_x = (center_x - win_w / 2).clamp(monitor_rect.left, monitor_rect.right - win_w);
        self.pos_y = (center_y - win_h / 2).clamp(monitor_rect.top, monitor_rect.bottom - win_h);
        self.last_pos_x = self.pos_x as f32;
        self.last_pos_y = self.pos_y as f32;

        if self.media_state.is_none() {
            if self.visible {
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
                self.visible = false;
            }
            return;
        }

        // Strong ferrofluid detach impulse: liquid pop + downward magnetic neck pull
        self.fluid_energy = 1.35;
        self.dock_pull = 1.0;
        self.pop_scale = 0.68;
        self.pop_vel = 0.14;
        self.wobble_x = 0.0;
        self.wobble_y = 22.0;
        self.wobble_vy = -8.0;
        self.vel_x = 0.0;
        self.vel_y = -18.0;

        self.render();
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
            if !self.visible {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                self.visible = true;
            }
            if begin_drag {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                self.dragging = true;
                self.drag_offset_x = pt.x - self.pos_x;
                self.drag_offset_y = pt.y - self.pos_y;
                SetCapture(self.hwnd);
            }
        }
        self.ensure_anim_timer();
    }

    pub fn begin_redock_animation(&mut self) {
        if !self.detached || self.snapping_back {
            return;
        }
        self.snapping_back = true;
        self.dragging = false;
        self.fluid_energy = 1.3;
        self.dock_pull = 1.0;
        self.pop_vel = -0.10;
        self.ensure_anim_timer();
    }

    pub fn redock(&mut self) {
        self.detached = false;
        self.dragging = false;
        self.snapping_back = false;
        self.stop_anim_timer();
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_SAVE_BOUNDS);
        }
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
        }
        self.surface = None;
        self.art_bitmap = None;
        trim_working_set();
    }

    pub fn update_viz(&mut self, snap: AudioVizSnapshot, intensity: f32) {
        let was_active = self.viz.active;
        let int_changed = (self.viz_intensity - intensity).abs() > 0.01;
        self.viz = snap;
        self.viz_intensity = intensity.clamp(0.2, 2.0);
        if snap.active {
            self.phase = (self.phase + 0.09 + snap.energy * 0.14 * self.viz_intensity) % (2.0 * PI);
        }
        if self.visible && (snap.active || was_active || int_changed) {
            self.render();
        }
    }

    pub fn update_lyrics(&mut self, enabled: bool, snap: Option<&LyricsSnapshot>) {
        let enable_changed = self.lyrics_enabled != enabled;
        self.lyrics_enabled = enabled;
        if let Some(ls) = snap.filter(|s| enabled && !s.current.is_empty()) {
            let changed = enable_changed
                || self.lyric_track_key != ls.track_key
                || self.lyric_line_idx != ls.line_index;
            if changed {
                self.lyric_track_key.clear();
                self.lyric_track_key.push_str(&ls.track_key);
                self.lyric_line_idx = ls.line_index;
                self.lyric_prev_wide.clear();
                self.lyric_prev_wide
                    .extend(OsStr::new(&ls.prev).encode_wide());
                self.lyric_cur_wide.clear();
                self.lyric_cur_wide
                    .extend(OsStr::new(&ls.current).encode_wide());
                self.lyric_next_wide.clear();
                self.lyric_next_wide
                    .extend(OsStr::new(&ls.next).encode_wide());
                self.lyric_anim = 0.0;
                if self.visible && self.lyrics_overlay_on {
                    self.ensure_anim_timer();
                    self.render();
                }
            }
        } else if !self.lyric_cur_wide.is_empty() || enable_changed {
            self.lyric_track_key.clear();
            self.lyric_line_idx = usize::MAX;
            self.lyric_prev_wide.clear();
            self.lyric_cur_wide.clear();
            self.lyric_next_wide.clear();
            self.lyric_anim = 1.0;
            if self.visible {
                self.render();
            }
        }
    }

    pub fn update_media(&mut self, media: Option<MediaState>, monitor_rect: RECT) {
        self.dock_snap_y = monitor_rect.bottom - 95;
        let changed = match (&self.media_state, &media) {
            (None, None) => false,
            (Some(a), Some(b)) => a.track_key != b.track_key || a.is_playing != b.is_playing,
            _ => true,
        };
        self.media_state = media;

        if !self.detached {
            return;
        }

        if self.media_state.is_none() {
            if self.visible {
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
                self.visible = false;
            }
        } else {
            if changed || !self.visible {
                self.render();
            }
            if !self.visible {
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
                self.visible = true;
            }
        }
    }

    fn ensure_anim_timer(&mut self) {
        if !self.anim_running {
            self.anim_running = true;
            unsafe {
                SetTimer(self.hwnd, TIMER_FLUID, 16, None);
            }
        }
    }

    fn stop_anim_timer(&mut self) {
        if self.anim_running {
            self.anim_running = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_FLUID);
            }
        }
    }

    fn tick_fluid(&mut self) {
        self.phase += 0.22;

        // Instantaneous velocity from window motion
        let dx = self.pos_x as f32 - self.last_pos_x;
        let dy = self.pos_y as f32 - self.last_pos_y;
        self.last_pos_x = self.pos_x as f32;
        self.last_pos_y = self.pos_y as f32;

        self.vel_x = self.vel_x * 0.72 + dx * 0.55;
        self.vel_y = self.vel_y * 0.72 + dy * 0.55;
        let speed = (self.vel_x * self.vel_x + self.vel_y * self.vel_y).sqrt();

        // Feed velocity into ferrofluid energy & spring-damper wobble
        let target_energy = (speed / 22.0).clamp(0.0, 1.35);
        if target_energy > self.fluid_energy {
            self.fluid_energy += (target_energy - self.fluid_energy) * 0.35;
        } else {
            self.fluid_energy *= 0.90;
        }

        // Elastic spring-damper for liquid inertia wobble
        let target_wx = (-self.vel_x * 1.15).clamp(-24.0, 24.0);
        let target_wy = (-self.vel_y * 1.15).clamp(-24.0, 24.0);
        let stiffness = 0.24;
        let damping = 0.72;
        self.wobble_vx = (self.wobble_vx + (target_wx - self.wobble_x) * stiffness) * damping;
        self.wobble_vy = (self.wobble_vy + (target_wy - self.wobble_y) * stiffness) * damping;
        self.wobble_x += self.wobble_vx;
        self.wobble_y += self.wobble_vy;

        // Magnetic dock pull when dragging near bottom edge
        let card_bottom = self.pos_y + FLUID_PAD + self.card_h;
        let near_dock = if self.snapping_back {
            1.0
        } else if self.dragging && card_bottom > self.dock_snap_y - 75 {
            ((card_bottom - (self.dock_snap_y - 75)) as f32 / 90.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.dock_pull += (near_dock - self.dock_pull) * 0.25;
        if near_dock > 0.1 {
            self.fluid_energy = self.fluid_energy.max(near_dock * 0.95);
        }

        // Elastic pop scale (on detach or snap-back shrink)
        if self.snapping_back {
            self.pop_scale -= 0.09;
            self.pos_y += 14;
            self.wobble_y += 3.5;
            if self.pop_scale <= 0.35 {
                self.snapping_back = false;
                self.send_owner_cmd(MUSIC_CMD_REDOCK);
                return;
            }
        } else {
            let pop_force = (1.0 - self.pop_scale) * 0.28;
            self.pop_vel = (self.pop_vel + pop_force) * 0.68;
            self.pop_scale += self.pop_vel;
        }

        if self.lyric_anim < 1.0 {
            self.lyric_anim = (self.lyric_anim + 0.11).min(1.0);
        }

        self.render();

        // Stop 60fps timer when completely settled (0% CPU at rest!)
        let settled = !self.dragging
            && !self.snapping_back
            && self.lyric_anim >= 1.0
            && self.fluid_energy < 0.015
            && self.dock_pull < 0.015
            && self.wobble_x.abs() < 0.15
            && self.wobble_y.abs() < 0.15
            && self.wobble_vx.abs() < 0.1
            && self.wobble_vy.abs() < 0.1
            && (self.pop_scale - 1.0).abs() < 0.005
            && self.pop_vel.abs() < 0.005;

        if settled {
            self.fluid_energy = 0.0;
            self.dock_pull = 0.0;
            self.wobble_x = 0.0;
            self.wobble_y = 0.0;
            self.pop_scale = 1.0;
            self.render();
            self.stop_anim_timer();
        }
    }

    fn hit_resize_edges(&self, fx: f32, fy: f32) -> u8 {
        let ox = FLUID_PAD as f32;
        let oy = FLUID_PAD as f32;
        hit_test_resize_edges(
            fx,
            fy,
            ox,
            oy,
            ox + self.card_w as f32,
            oy + self.card_h as f32,
            RESIZE_GRAB,
            GRIP_SIZE,
        )
    }

    fn hit_test_btn(&self, x: i32, y: i32) -> Option<CardButton> {
        let fx = x as f32;
        let fy = y as f32;
        let m = CardMetrics::compute(self.card_w, self.card_h);
        let in_r = |r: D2D_RECT_F| fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom;
        if in_r(m.prev_rect) {
            Some(CardButton::Prev)
        } else if in_r(m.play_rect) {
            Some(CardButton::PlayPause)
        } else if in_r(m.next_rect) {
            Some(CardButton::Next)
        } else if in_r(m.redock_rect) {
            Some(CardButton::Redock)
        } else if self.lyrics_enabled && !self.lyric_cur_wide.is_empty() && in_r(m.lyrics_rect) {
            Some(CardButton::LyricsToggle)
        } else {
            None
        }
    }

    fn on_set_cursor(&self) -> bool {
        let edges = if self.resizing_edges != 0 {
            self.resizing_edges
        } else {
            self.hover_resize_edges
        };
        if edges != 0 {
            return apply_resize_cursor(edges);
        }
        let cid = if self.hovered_btn.is_some() {
            IDC_HAND
        } else {
            IDC_ARROW
        };
        unsafe {
            if let Ok(cur) = LoadCursorW(None, cid) {
                SetCursor(cur);
                return true;
            }
        }
        false
    }

    fn on_left_down(&mut self, x: i32, y: i32) {
        if is_alt_pressed() {
            return;
        }
        let fx = x as f32;
        let fy = y as f32;

        // 1. Edge / corner resize (priority over drag, except explicit buttons)
        if self.hit_test_btn(x, y).is_none() {
            let edges = self.hit_resize_edges(fx, fy);
            if edges != 0 {
                let mut pt = POINT::default();
                if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                    self.resizing_edges = edges;
                    self.resize_start_mouse = pt;
                    self.resize_start_bounds = (self.pos_x, self.pos_y, self.card_w, self.card_h);
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    return;
                }
            }
        } else {
            return;
        }

        // 2. Body drag
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        self.dragging = true;
        self.drag_offset_x = pt.x - self.pos_x;
        self.drag_offset_y = pt.y - self.pos_y;
        self.fluid_energy = self.fluid_energy.max(0.45);
        unsafe {
            SetCapture(self.hwnd);
        }
        self.ensure_anim_timer();
    }

    fn on_left_dblclk(&mut self, x: i32, y: i32) {
        if is_alt_pressed() {
            return;
        }
        let m = CardMetrics::compute(self.card_w, self.card_h);
        let fx = x as f32;
        let fy = y as f32;
        if fx >= m.grip_rect.left - 4.0
            && fx <= m.grip_rect.right + 4.0
            && fy >= m.grip_rect.top - 4.0
            && fy <= m.grip_rect.bottom + 4.0
        {
            self.card_w = DEFAULT_CARD_W;
            self.card_h = DEFAULT_CARD_H;
            self.surface = None;
            self.render();
            self.send_owner_cmd(MUSIC_CMD_POS_SAVED);
        }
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
            self.card_hovered = true;
            if !self.anim_running {
                self.render();
            }
        }

        if self.resizing_edges != 0 {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                let dx = pt.x - self.resize_start_mouse.x;
                let dy = pt.y - self.resize_start_mouse.y;
                let (sx, sy, sw, sh) = self.resize_start_bounds;
                let (nx, ny, nw, nh) = apply_resize_drag(
                    self.resizing_edges,
                    sx,
                    sy,
                    sw,
                    sh,
                    dx,
                    dy,
                    MIN_CARD_W,
                    MAX_CARD_W,
                    MIN_CARD_H,
                    MAX_CARD_H,
                );
                if nx != self.pos_x || ny != self.pos_y || nw != self.card_w || nh != self.card_h {
                    if nw != self.card_w || nh != self.card_h {
                        self.surface = None;
                    }
                    self.pos_x = nx;
                    self.pos_y = ny;
                    self.last_pos_x = nx as f32;
                    self.last_pos_y = ny as f32;
                    self.card_w = nw;
                    self.card_h = nh;
                    self.render();
                }
            }
            return;
        }

        if self.dragging {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                self.pos_x = pt.x - self.drag_offset_x;
                self.pos_y = pt.y - self.drag_offset_y;
                self.ensure_anim_timer();
            }
            return;
        }

        let fx = x as f32;
        let fy = y as f32;
        let hit = self.hit_test_btn(x, y);
        let edges = if hit.is_none() {
            self.hit_resize_edges(fx, fy)
        } else {
            0
        };
        let prev_cur = self.cursor_local;
        self.cursor_local = Some((fx, fy));
        let scfg = global_surface_cfg();
        let spec_moved = scfg.mode == SurfaceMode::LiquidGlass
            && scfg.cursor_specular
            && prev_cur
                .map(|(px, py)| (px - fx).abs() + (py - fy).abs() >= 4.0)
                .unwrap_or(true);
        if hit != self.hovered_btn || edges != self.hover_resize_edges || spec_moved {
            self.hovered_btn = hit;
            self.hover_resize_edges = edges;
            self.on_set_cursor();
            self.render();
        }
    }

    fn on_left_up(&mut self, x: i32, y: i32) {
        if self.resizing_edges != 0 {
            self.resizing_edges = 0;
            unsafe {
                let _ = ReleaseCapture();
            }
            self.send_owner_cmd(MUSIC_CMD_POS_SAVED);
            self.render();
            return;
        }
        if self.dragging {
            self.dragging = false;
            unsafe {
                let _ = ReleaseCapture();
            }
            let card_bottom_y = self.pos_y + FLUID_PAD + self.card_h;
            if card_bottom_y >= self.dock_snap_y {
                self.begin_redock_animation();
            } else {
                // Elastic release ripple + persist new desktop position
                self.fluid_energy = self.fluid_energy.max(0.55);
                self.send_owner_cmd(MUSIC_CMD_POS_SAVED);
                self.ensure_anim_timer();
            }
            return;
        }
        if is_alt_pressed() {
            return;
        }

        if let Some(btn) = self.hit_test_btn(x, y) {
            match btn {
                CardButton::Prev => self.send_owner_cmd(MUSIC_CMD_PREV),
                CardButton::PlayPause => self.send_owner_cmd(MUSIC_CMD_PLAY_PAUSE),
                CardButton::Next => self.send_owner_cmd(MUSIC_CMD_NEXT),
                CardButton::Redock => self.begin_redock_animation(),
                CardButton::LyricsToggle => {
                    self.lyrics_overlay_on = !self.lyrics_overlay_on;
                    self.render();
                }
            }
        }
    }

    fn on_right_up(&mut self) {
        if is_alt_pressed() {
            return;
        }
        self.begin_redock_animation();
    }

    fn on_mouse_leave(&mut self) {
        self.tracking_mouse = false;
        self.card_hovered = false;
        self.hovered_btn = None;
        self.hover_resize_edges = 0;
        self.cursor_local = None;
        if !self.anim_running {
            self.render();
        }
    }

    fn on_get_minmax_info(&self, mmi: &mut MINMAXINFO) {
        mmi.ptMinTrackSize.x = MIN_CARD_W + FLUID_PAD * 2;
        mmi.ptMinTrackSize.y = MIN_CARD_H + FLUID_PAD * 2;
        mmi.ptMaxTrackSize.x = MAX_CARD_W + FLUID_PAD * 2;
        mmi.ptMaxTrackSize.y = MAX_CARD_H + FLUID_PAD * 2;
    }

    fn on_window_pos_changing(&self, wp: &mut WINDOWPOS) {
        if self.in_internal_present {
            return;
        }
        if (wp.flags.0 & SWP_NOSIZE.0) == 0 {
            wp.cx = wp
                .cx
                .clamp(MIN_CARD_W + FLUID_PAD * 2, MAX_CARD_W + FLUID_PAD * 2);
            wp.cy = wp
                .cy
                .clamp(MIN_CARD_H + FLUID_PAD * 2, MAX_CARD_H + FLUID_PAD * 2);
        }
    }

    fn on_window_pos_changed(&mut self, wp: &WINDOWPOS) {
        if self.in_internal_present || !self.visible {
            return;
        }
        let mut pos_changed = false;
        let mut size_changed = false;

        if (wp.flags.0 & SWP_NOMOVE.0) == 0 && (wp.x != self.pos_x || wp.y != self.pos_y) {
            self.pos_x = wp.x;
            self.pos_y = wp.y;
            self.last_pos_x = wp.x as f32;
            self.last_pos_y = wp.y as f32;
            pos_changed = true;
        }
        if (wp.flags.0 & SWP_NOSIZE.0) == 0 {
            let nw = (wp.cx - FLUID_PAD * 2).clamp(MIN_CARD_W, MAX_CARD_W);
            let nh = (wp.cy - FLUID_PAD * 2).clamp(MIN_CARD_H, MAX_CARD_H);
            if nw != self.card_w || nh != self.card_h {
                self.card_w = nw;
                self.card_h = nh;
                self.surface = None;
                size_changed = true;
            }
        }
        if size_changed {
            self.render();
        }
        if pos_changed || size_changed {
            self.schedule_debounced_save();
        }
    }

    fn send_owner_cmd(&self, cmd: usize) {
        unsafe {
            let _ = PostMessageW(self.owner_hwnd, WM_MUSIC_CARD_CMD, WPARAM(cmd), LPARAM(0));
        }
    }

    /// Builds a smooth closed organic ferrofluid PathGeometry around the card perimeter.
    unsafe fn build_ferrofluid_geometry(
        &self,
        ox: f32,
        oy: f32,
        cw: f32,
        ch: f32,
        corner_r: f32,
        expand: f32,
    ) -> Option<ID2D1PathGeometry> {
        let cx = ox + cw * 0.5;
        let cy = oy + ch * 0.5;
        let hw = cw * 0.5 * self.pop_scale + expand;
        let hh = ch * 0.5 * self.pop_scale + expand;
        let r = (corner_r * self.pop_scale + expand * 0.5).min(hw).min(hh);

        let n = 40usize;
        let mut pts = Vec::with_capacity(n);
        let audio_e = if self.viz.active {
            (self.viz.energy * self.viz_intensity).clamp(0.0, 2.0)
        } else {
            0.0
        };
        let energy = (self.fluid_energy + audio_e * 0.85).clamp(0.0, 2.0);

        for i in 0..n {
            let angle = (i as f32 / n as f32) * 2.0 * PI;
            let ca = angle.cos();
            let sa = angle.sin();

            // Exact point on a rounded rectangle at ray angle `angle`
            let (bx, by) = rounded_rect_ray_point(hw, hh, r, ca, sa);

            // 1. Directional inertia lag (trailing edge stretches like magnetic liquid)
            let dot_w = ca * self.wobble_x + sa * self.wobble_y;
            let lag_push = if dot_w > 0.0 {
                dot_w * 0.65
            } else {
                dot_w * 0.22
            };

            // 2. Multi-harmonic ferrofluid magnetic spikes (drag + live audio bands!)
            let band_idx = (i * VIZ_BANDS / n) % VIZ_BANDS;
            let band_val = if self.viz.active {
                self.viz.bands[band_idx] * self.viz_intensity
            } else {
                0.0
            };
            let spike_wave = (angle * 5.0 + self.phase).sin() * 0.55
                + (angle * 8.0 - self.phase * 1.35).sin() * 0.30
                + (angle * 3.0 + self.phase * 0.7).cos() * 0.15;
            let drag_amp = self.fluid_energy.clamp(0.0, 1.4)
                * 8.5
                * (0.45 + 0.55 * (dot_w.max(0.0) / 14.0).min(1.0));
            let audio_amp = (band_val * 9.5 + audio_e * 4.5).min(18.0);
            let radial_audio = (0.35 + 0.65 * (0.5 + 0.5 * spike_wave)) * audio_amp;

            // 3. Downward magnetic bridge pull when detaching or approaching the dock
            let bottom_focus = sa.max(0.0).powi(4);
            let pull_y = self.dock_pull * bottom_focus * 26.0;
            let pull_pinch = self.dock_pull * bottom_focus * 10.0 * ca;

            let radial = lag_push + spike_wave * drag_amp + radial_audio;
            let px = cx + bx + ca * radial - pull_pinch + self.wobble_x * 0.12;
            let py = cy + by + sa * radial + pull_y + self.wobble_y * 0.12;
            pts.push(D2D_POINT_2F { x: px, y: py });
        }
        let _ = energy;

        let geo = self.d2d_factory.CreatePathGeometry().ok()?;
        let sink = geo.Open().ok()?;
        sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);

        // Smooth closed Catmull-Rom spline converted to cubic Bezier segments
        let tension = 1.0 / 6.0;
        for i in 0..n {
            let p0 = pts[(i + n - 1) % n];
            let p1 = pts[i];
            let p2 = pts[(i + 1) % n];
            let p3 = pts[(i + 2) % n];

            let c1 = D2D_POINT_2F {
                x: p1.x + (p2.x - p0.x) * tension,
                y: p1.y + (p2.y - p0.y) * tension,
            };
            let c2 = D2D_POINT_2F {
                x: p2.x - (p3.x - p1.x) * tension,
                y: p2.y - (p3.y - p1.y) * tension,
            };
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: c1,
                point2: c2,
                point3: p2,
            });
        }

        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        let _ = sink.Close();
        Some(geo)
    }

    fn render(&mut self) {
        let win_w = self.card_w + FLUID_PAD * 2;
        let win_h = self.card_h + FLUID_PAD * 2;
        let m = CardMetrics::compute(self.card_w, self.card_h);
        self.ensure_text_formats(m.scale);

        let need_new_surf = match &self.surface {
            Some(s) => s.width != win_w || s.height != win_h,
            None => true,
        };
        if need_new_surf {
            self.surface = LayeredSurface::new(win_w, win_h).ok();
        }
        let ox = FLUID_PAD as f32;
        let oy = FLUID_PAD as f32;
        let cw = self.card_w as f32;
        let ch = self.card_h as f32;
        let radius = m.radius;
        let is_fluid = self.fluid_energy > 0.02
            || self.viz.active
            || self.dock_pull > 0.02
            || (self.pop_scale - 1.0).abs() > 0.005;

        let (fluid_sh_geo, fluid_body_geo) = if is_fluid {
            unsafe {
                (
                    self.build_ferrofluid_geometry(ox, oy + 4.0, cw, ch, radius, 4.5),
                    self.build_ferrofluid_geometry(ox, oy, cw, ch, radius, 0.0),
                )
            }
        } else {
            (None, None)
        };

        let Some(surf) = self.surface.as_mut() else {
            return;
        };

        surf.clear_transparent();
        if surf.bind(&self.rt).is_err() {
            return;
        }

        unsafe {
            let rt = &self.rt;
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            // 0. Subtle adaptive ambient backlight glow behind the card (derived from album cover)
            let (ar, ag, ab) = self
                .media_state
                .as_ref()
                .map(|m| m.accent_rgb)
                .unwrap_or((0.35, 0.55, 0.95));
            let glow_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: ar,
                        g: ag,
                        b: ab,
                        a: 0.30,
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 0.58,
                    color: D2D1_COLOR_F {
                        r: ar,
                        g: ag,
                        b: ab,
                        a: 0.11,
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: ar,
                        g: ag,
                        b: ab,
                        a: 0.0,
                    },
                },
            ];
            if let Ok(gsc) = rt.CreateGradientStopCollection(
                &glow_stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let gcx = ox + cw * 0.5 + self.wobble_x * 0.2;
                let gcy = oy + ch * 0.42 + self.wobble_y * 0.2;
                let rx = (cw * 0.5 + FLUID_PAD as f32 - 2.0) * self.pop_scale;
                let ry = (ch * 0.5 + FLUID_PAD as f32 - 2.0) * self.pop_scale;
                let rgp = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: D2D_POINT_2F { x: gcx, y: gcy },
                    gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                    radiusX: rx,
                    radiusY: ry,
                };
                if let Ok(glow_brush) = rt.CreateRadialGradientBrush(&rgp, None, &gsc) {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: gcx, y: gcy },
                            radiusX: rx,
                            radiusY: ry,
                        },
                        &glow_brush,
                    );
                }
            }

            // 1. Trailing ferrofluid droplets & magnetic bridge droplets (when moving / detaching / snapping)
            if self.fluid_energy > 0.14 || self.dock_pull > 0.14 {
                let cx = ox + cw * 0.5;
                let cy = oy + ch * 0.5;
                let drop_fill = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.055,
                        g: 0.060,
                        b: 0.075,
                        a: (0.88 * self.fluid_energy.max(self.dock_pull)).min(0.92),
                    },
                    None,
                );
                let drop_rim = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: (0.28 * self.fluid_energy.max(self.dock_pull)).min(0.32),
                    },
                    None,
                );

                // Trailing droplets behind velocity vector
                let vlen = (self.wobble_x * self.wobble_x + self.wobble_y * self.wobble_y).sqrt();
                if vlen > 2.5 {
                    let nx = self.wobble_x / vlen;
                    let ny = self.wobble_y / vlen;
                    let px = -ny;
                    let py = nx;
                    for (k, (dist_f, side_f, rad)) in [
                        (1.02, -0.32, 8.5),
                        (1.06, 0.28, 7.0),
                        (1.12, 0.02, 5.2),
                    ]
                    .iter()
                    .enumerate()
                    {
                        let jitter = (self.phase * 1.4 + k as f32 * 2.1).sin() * 4.0;
                        let edge_x = cx + nx * (cw * 0.46 * dist_f) + px * (cw * 0.25 * side_f + jitter);
                        let edge_y = cy + ny * (ch * 0.46 * dist_f) + py * (ch * 0.25 * side_f + jitter);
                        let r_d = rad * self.fluid_energy.clamp(0.3, 1.15);
                        let ell = D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: edge_x,
                                y: edge_y,
                            },
                            radiusX: r_d,
                            radiusY: r_d * 0.85,
                        };
                        if let Ok(df) = &drop_fill {
                            rt.FillEllipse(&ell, df);
                        }
                        if let Ok(dr) = &drop_rim {
                            rt.DrawEllipse(&ell, dr, 1.0, None);
                        }
                    }
                }

                // Magnetic downward droplets when pulling out of / snapping into the dock
                if self.dock_pull > 0.18 {
                    for (k, (y_extra, x_off, rad)) in
                        [(16.0, -14.0, 6.5), (24.0, 0.0, 8.0), (18.0, 15.0, 5.5)]
                            .iter()
                            .enumerate()
                    {
                        let sway = (self.phase * 1.8 + k as f32 * 1.7).sin() * 3.0;
                        let ell = D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: cx + x_off + sway,
                                y: oy + ch * self.pop_scale + y_extra * self.dock_pull,
                            },
                            radiusX: rad * self.dock_pull,
                            radiusY: (rad * 1.25) * self.dock_pull,
                        };
                        if let Ok(df) = &drop_fill {
                            rt.FillEllipse(&ell, df);
                        }
                        if let Ok(dr) = &drop_rim {
                            rt.DrawEllipse(&ell, dr, 1.0, None);
                        }
                    }
                }
            }

            // 2. Unified Surface Material (Classic / Frosted / LiquidGlass + ferrofluid geometry)
            let (acc_r, acc_g, acc_b) = self.accent.rgb();
            let card_rect = D2D_RECT_F {
                left: ox + 0.5,
                top: oy + 0.5,
                right: ox + cw - 0.5,
                bottom: oy + ch - 0.5,
            };
            if is_fluid {
                if let Some(sh_geo) = &fluid_sh_geo {
                    if let Ok(sh_b) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 0.0,
                            g: 0.0,
                            b: 0.0,
                            a: 0.24,
                        },
                        None,
                    ) {
                        rt.FillGeometry(sh_geo, &sh_b, None);
                    }
                }
            }
            draw_surface(
                rt,
                Some(&self.d2d_factory),
                &SurfaceSpec {
                    rect: card_rect,
                    radius,
                    screen_rect: RECT {
                        left: self.pos_x + ox.round() as i32,
                        top: self.pos_y + oy.round() as i32,
                        right: self.pos_x + (ox + cw).round() as i32,
                        bottom: self.pos_y + (oy + ch).round() as i32,
                    },
                    monitor_rect: self.monitor_rect,
                    bg_style: self.bg_style,
                    bg_style_end: self.bg_style_end,
                    opacity: (self.bg_opacity + 0.04).clamp(0.76, 0.96),
                    accent_rgb: (
                        (acc_r * 0.65 + ar * 0.35).clamp(0.0, 1.0),
                        (acc_g * 0.65 + ag * 0.35).clamp(0.0, 1.0),
                        (acc_b * 0.65 + ab * 0.35).clamp(0.0, 1.0),
                    ),
                    cursor_local: self.cursor_local,
                    flush_top: false,
                    draw_shadow: !is_fluid,
                },
                if is_fluid { fluid_body_geo.as_ref() } else { None },
            );
            // Subtle album-art tint wash over top half so each track breathes subtly
            let tint_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: ar,
                        g: ag,
                        b: ab,
                        a: 0.10,
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: ar,
                        g: ag,
                        b: ab,
                        a: 0.0,
                    },
                },
            ];
            if let Ok(sc) = rt.CreateGradientStopCollection(
                &tint_stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: 0.0, y: oy },
                    endPoint: D2D_POINT_2F {
                        x: 0.0,
                        y: oy + ch * 0.65,
                    },
                };
                if let Ok(tb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                    if let Some(body_geo) = fluid_body_geo.as_ref().filter(|_| is_fluid) {
                        rt.FillGeometry(body_geo, &tb, None);
                    } else {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: card_rect,
                                radiusX: radius,
                                radiusY: radius,
                            },
                            &tb,
                        );
                    }
                }
            }

            // 3. Apply gentle elastic transform for inner content during pop/drag
            let center_x = ox + cw * 0.5;
            let center_y = oy + ch * 0.5;
            let s = self.pop_scale.clamp(0.3, 1.15);
            let tx = center_x * (1.0 - s) + self.wobble_x * 0.14;
            let ty = center_y * (1.0 - s) + self.wobble_y * 0.14;
            let xform = Matrix3x2 {
                M11: s,
                M12: 0.0,
                M21: 0.0,
                M22: s,
                M31: tx,
                M32: ty,
            };
            rt.SetTransform(&xform);

            // 4. Proportional Rounded Album Cover at Top
            let art_rect = m.art_rect;
            let art_rr = D2D1_ROUNDED_RECT {
                rect: art_rect,
                radiusX: m.art_radius,
                radiusY: m.art_radius,
            };

            if let Some(ms) = &self.media_state {
                if let Some(art) = &ms.album_art {
                    let needs_upload = match &self.art_bitmap {
                        Some((k, _)) => k != &ms.track_key,
                        None => true,
                    };
                    if needs_upload {
                        let props = D2D1_BITMAP_PROPERTIES {
                            pixelFormat: D2D1_PIXEL_FORMAT {
                                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                            },
                            dpiX: 96.0,
                            dpiY: 96.0,
                        };
                        if let Ok(bmp) = rt.CreateBitmap(
                            D2D_SIZE_U {
                                width: art.width,
                                height: art.height,
                            },
                            Some(art.bgra.as_ptr() as *const std::ffi::c_void),
                            art.width * 4,
                            &props,
                        ) {
                            self.art_bitmap = Some((ms.track_key.clone(), bmp));
                        }
                    }
                    if let Some((_, bmp)) = &self.art_bitmap {
                        // Clip album art cleanly to rounded corners
                        if let (Ok(clip_geo), Ok(layer)) = (
                            self.d2d_factory.CreateRoundedRectangleGeometry(&art_rr),
                            rt.CreateLayer(None),
                        ) {
                            let lp = D2D1_LAYER_PARAMETERS {
                                contentBounds: art_rect,
                                geometricMask: std::mem::ManuallyDrop::new(Some(clip_geo.into())),
                                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                                maskTransform: Matrix3x2::identity(),
                                opacity: 1.0,
                                opacityBrush: std::mem::ManuallyDrop::new(None),
                                layerOptions: D2D1_LAYER_OPTIONS_NONE,
                            };
                            rt.PushLayer(&lp, &layer);
                            rt.DrawBitmap(
                                bmp,
                                Some(&art_rect),
                                1.0,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                            rt.PopLayer();
                            let _ = std::mem::ManuallyDrop::into_inner(lp.geometricMask);
                        } else {
                            rt.DrawBitmap(
                                bmp,
                                Some(&art_rect),
                                1.0,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                        }
                    }
                } else if let Ok(ph) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.14,
                        g: 0.16,
                        b: 0.20,
                        a: 1.0,
                    },
                    None,
                ) {
                    rt.FillRoundedRectangle(&art_rr, &ph);
                }

                // Subtle rounded rim around album cover
                if let Ok(fb) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.14,
                    },
                    None,
                ) {
                    rt.DrawRoundedRectangle(&art_rr, &fb, 1.0, None);
                }

                // 4b. Synchronized 3-line Live Lyrics overlay over album art (prev / active / next)
                let has_lyrics = self.lyrics_enabled && !self.lyric_cur_wide.is_empty();
                if has_lyrics && self.lyrics_overlay_on {
                    if let Ok(scrim) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 0.04,
                            g: 0.05,
                            b: 0.08,
                            a: 0.74,
                        },
                        None,
                    ) {
                        rt.FillRoundedRectangle(&art_rr, &scrim);
                    }

                    rt.PushAxisAlignedClip(&art_rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    let p = self.lyric_anim.clamp(0.0, 1.0);
                    let ease = 1.0 - (1.0 - p) * (1.0 - p) * (1.0 - p);
                    let art_h = (art_rect.bottom - art_rect.top).max(56.0);
                    let dy = (art_h * 0.055) * (1.0 - ease);
                    let pad_x = (10.0 * m.scale).clamp(6.0, 18.0);
                    let lx = art_rect.left + pad_x;
                    let rx = art_rect.right - pad_x;
                    let top = art_rect.top;

                    // Subtle highlight pill behind active line (proportional to cover height)
                    if let Ok(hi) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: ms.accent_rgb.0,
                            g: ms.accent_rgb.1,
                            b: ms.accent_rgb.2,
                            a: 0.22 * ease,
                        },
                        None,
                    ) {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: art_rect.left + pad_x * 0.8,
                                    top: top + art_h * 0.34 + dy,
                                    right: art_rect.right - pad_x * 0.8,
                                    bottom: top + art_h * 0.66 + dy,
                                },
                                radiusX: (10.0 * m.scale).clamp(7.0, 16.0),
                                radiusY: (10.0 * m.scale).clamp(7.0, 16.0),
                            },
                            &hi,
                        );
                    }

                    // Previous line (dimmed)
                    if !self.lyric_prev_wide.is_empty() {
                        if let Ok(db) = rt.CreateSolidColorBrush(
                            &D2D1_COLOR_F {
                                r: 0.80,
                                g: 0.84,
                                b: 0.92,
                                a: 0.44,
                            },
                            None,
                        ) {
                            rt.DrawText(
                                &self.lyric_prev_wide,
                                &self.lyric_dim_fmt,
                                &D2D_RECT_F {
                                    left: lx,
                                    top: top + art_h * 0.12 + dy * 0.6,
                                    right: rx,
                                    bottom: top + art_h * 0.33 + dy * 0.6,
                                },
                                &db,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }

                    // Active line (bright highlighted)
                    if let Ok(ab) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 0.98,
                            g: 0.99,
                            b: 1.0,
                            a: 0.98 * (0.45 + 0.55 * ease),
                        },
                        None,
                    ) {
                        rt.DrawText(
                            &self.lyric_cur_wide,
                            &self.lyric_active_fmt,
                            &D2D_RECT_F {
                                left: lx,
                                top: top + art_h * 0.34 + dy,
                                right: rx,
                                bottom: top + art_h * 0.66 + dy,
                            },
                            &ab,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    // Next line (dimmed)
                    if !self.lyric_next_wide.is_empty() {
                        if let Ok(nb) = rt.CreateSolidColorBrush(
                            &D2D1_COLOR_F {
                                r: 0.80,
                                g: 0.84,
                                b: 0.92,
                                a: 0.52,
                            },
                            None,
                        ) {
                            rt.DrawText(
                                &self.lyric_next_wide,
                                &self.lyric_dim_fmt,
                                &D2D_RECT_F {
                                    left: lx,
                                    top: top + art_h * 0.67 + dy * 0.6,
                                    right: rx,
                                    bottom: top + art_h * 0.89 + dy * 0.6,
                                },
                                &nb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }

                    rt.PopAxisAlignedClip();
                }

                // Top-left `♪` Live Lyrics toggle pill (shown on hover or when overlay is active)
                if has_lyrics && (self.card_hovered || self.lyrics_overlay_on) {
                    let lr = m.lyrics_rect;
                    let l_hov = self.hovered_btn == Some(CardButton::LyricsToggle);
                    let l_rad = (lr.right - lr.left) * 0.5;
                    if let Ok(bg) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: if self.lyrics_overlay_on { ms.accent_rgb.0 } else { 0.05 },
                            g: if self.lyrics_overlay_on { ms.accent_rgb.1 } else { 0.06 },
                            b: if self.lyrics_overlay_on { ms.accent_rgb.2 } else { 0.08 },
                            a: if l_hov { 0.88 } else { 0.72 },
                        },
                        None,
                    ) {
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F {
                                    x: (lr.left + lr.right) * 0.5,
                                    y: (lr.top + lr.bottom) * 0.5,
                                },
                                radiusX: l_rad,
                                radiusY: l_rad,
                            },
                            &bg,
                        );
                    }
                    if let Ok(fg) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 0.98,
                            g: 0.99,
                            b: 1.0,
                            a: 0.96,
                        },
                        None,
                    ) {
                        const NOTE: [u16; 1] = [0x266A];
                        rt.DrawText(
                            &NOTE,
                            &self.artist_format,
                            &lr,
                            &fg,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                // 5. Centered Title & Artist below cover
                if let Ok(tb) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.96,
                        g: 0.97,
                        b: 0.99,
                        a: 1.0,
                    },
                    None,
                ) {
                    let wide: Vec<u16> = OsStr::new(&ms.title).encode_wide().collect();
                    rt.DrawText(
                        &wide,
                        &self.title_format,
                        &m.title_rect,
                        &tb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                if !ms.artist.is_empty() {
                    if let Ok(ab) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 0.65,
                            g: 0.68,
                            b: 0.75,
                            a: 0.92,
                        },
                        None,
                    ) {
                        let wide: Vec<u16> = OsStr::new(&ms.artist).encode_wide().collect();
                        rt.DrawText(
                            &wide,
                            &self.artist_format,
                            &m.artist_rect,
                            &ab,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                // 6. Centered Transport Controls at Bottom + Hover Re-dock Button on Cover Top-Right
                let (prev_r, play_r, next_r, redock_r) =
                    (m.prev_rect, m.play_rect, m.next_rect, m.redock_rect);
                let hover_bg = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.20,
                    },
                    None,
                );
                let play_bg = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.13,
                    },
                    None,
                );
                let redock_bg = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.05,
                        g: 0.06,
                        b: 0.08,
                        a: 0.72,
                    },
                    None,
                );
                let glyph = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.96,
                        g: 0.97,
                        b: 1.0,
                        a: 0.96,
                    },
                    None,
                );

                for (kind, r) in [
                    (CardButton::Prev, prev_r),
                    (CardButton::PlayPause, play_r),
                    (CardButton::Next, next_r),
                    (CardButton::Redock, redock_r),
                ] {
                    if kind == CardButton::Redock && !self.card_hovered && !self.dragging {
                        continue;
                    }
                    let bx = (r.left + r.right) * 0.5;
                    let by = (r.top + r.bottom) * 0.5;
                    let rad = (r.right - r.left) * 0.5;

                    let ell = D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: bx, y: by },
                        radiusX: rad,
                        radiusY: rad,
                    };

                    if self.hovered_btn == Some(kind) {
                        if let Ok(hb) = &hover_bg {
                            rt.FillEllipse(&ell, hb);
                        }
                    } else if kind == CardButton::PlayPause {
                        if let Ok(pb) = &play_bg {
                            rt.FillEllipse(&ell, pb);
                        }
                    } else if kind == CardButton::Redock {
                        if let Ok(rb) = &redock_bg {
                            rt.FillEllipse(&ell, rb);
                        }
                    }

                    if let Ok(gb) = &glyph {
                        let gs = m.scale;
                        let sw = (1.7 * gs).clamp(1.3, 2.6);
                        match kind {
                            CardButton::Prev => {
                                rt.DrawLine(
                                    D2D_POINT_2F {
                                        x: bx - 5.2 * gs,
                                        y: by - 5.2 * gs,
                                    },
                                    D2D_POINT_2F {
                                        x: bx - 5.2 * gs,
                                        y: by + 5.2 * gs,
                                    },
                                    gb,
                                    sw,
                                    None,
                                );
                                draw_tri(
                                    &self.d2d_factory,
                                    rt,
                                    gb,
                                    D2D_POINT_2F {
                                        x: bx - 3.2 * gs,
                                        y: by,
                                    },
                                    D2D_POINT_2F {
                                        x: bx + 5.2 * gs,
                                        y: by - 5.2 * gs,
                                    },
                                    D2D_POINT_2F {
                                        x: bx + 5.2 * gs,
                                        y: by + 5.2 * gs,
                                    },
                                );
                            }
                            CardButton::PlayPause => {
                                if ms.is_playing {
                                    rt.FillRectangle(
                                        &D2D_RECT_F {
                                            left: bx - 4.6 * gs,
                                            top: by - 6.2 * gs,
                                            right: bx - 1.5 * gs,
                                            bottom: by + 6.2 * gs,
                                        },
                                        gb,
                                    );
                                    rt.FillRectangle(
                                        &D2D_RECT_F {
                                            left: bx + 1.5 * gs,
                                            top: by - 6.2 * gs,
                                            right: bx + 4.6 * gs,
                                            bottom: by + 6.2 * gs,
                                        },
                                        gb,
                                    );
                                } else {
                                    draw_tri(
                                        &self.d2d_factory,
                                        rt,
                                        gb,
                                        D2D_POINT_2F {
                                            x: bx - 4.0 * gs,
                                            y: by - 6.4 * gs,
                                        },
                                        D2D_POINT_2F {
                                            x: bx + 6.6 * gs,
                                            y: by,
                                        },
                                        D2D_POINT_2F {
                                            x: bx - 4.0 * gs,
                                            y: by + 6.4 * gs,
                                        },
                                    );
                                }
                            }
                            CardButton::Next => {
                                draw_tri(
                                    &self.d2d_factory,
                                    rt,
                                    gb,
                                    D2D_POINT_2F {
                                        x: bx - 5.2 * gs,
                                        y: by - 5.2 * gs,
                                    },
                                    D2D_POINT_2F {
                                        x: bx + 3.2 * gs,
                                        y: by,
                                    },
                                    D2D_POINT_2F {
                                        x: bx - 5.2 * gs,
                                        y: by + 5.2 * gs,
                                    },
                                );
                                rt.DrawLine(
                                    D2D_POINT_2F {
                                        x: bx + 5.2 * gs,
                                        y: by - 5.2 * gs,
                                    },
                                    D2D_POINT_2F {
                                        x: bx + 5.2 * gs,
                                        y: by + 5.2 * gs,
                                    },
                                    gb,
                                    sw,
                                    None,
                                );
                            }
                            CardButton::LyricsToggle => {}
                            CardButton::Redock => {
                                let rsw = (1.5 * gs).clamp(1.2, 2.2);
                                rt.DrawLine(
                                    D2D_POINT_2F { x: bx, y: by - 4.2 * gs },
                                    D2D_POINT_2F { x: bx, y: by + 2.4 * gs },
                                    gb,
                                    rsw,
                                    None,
                                );
                                rt.DrawLine(
                                    D2D_POINT_2F {
                                        x: bx - 3.2 * gs,
                                        y: by - 0.6 * gs,
                                    },
                                    D2D_POINT_2F { x: bx, y: by + 2.4 * gs },
                                    gb,
                                    rsw,
                                    None,
                                );
                                rt.DrawLine(
                                    D2D_POINT_2F {
                                        x: bx + 3.2 * gs,
                                        y: by - 0.6 * gs,
                                    },
                                    D2D_POINT_2F { x: bx, y: by + 2.4 * gs },
                                    gb,
                                    rsw,
                                    None,
                                );
                                rt.DrawLine(
                                    D2D_POINT_2F {
                                        x: bx - 4.2 * gs,
                                        y: by + 4.8 * gs,
                                    },
                                    D2D_POINT_2F {
                                        x: bx + 4.2 * gs,
                                        y: by + 4.8 * gs,
                                    },
                                    gb,
                                    rsw,
                                    None,
                                );
                            }
                        }
                    }
                }
            }

            // 7. Subtle bottom-right resize grip on hover (double-click to reset 220x300)
            if self.card_hovered || self.resizing_edges != 0 {
                let gr = m.grip_rect;
                if let Ok(grip_b) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: if self.hover_resize_edges != 0 || self.resizing_edges != 0 {
                            0.46
                        } else {
                            0.22
                        },
                    },
                    None,
                ) {
                    rt.DrawLine(
                        D2D_POINT_2F { x: gr.right - 9.0, y: gr.bottom - 2.0 },
                        D2D_POINT_2F { x: gr.right - 2.0, y: gr.bottom - 9.0 },
                        &grip_b,
                        1.3,
                        None,
                    );
                    rt.DrawLine(
                        D2D_POINT_2F { x: gr.right - 5.0, y: gr.bottom - 2.0 },
                        D2D_POINT_2F { x: gr.right - 2.0, y: gr.bottom - 5.0 },
                        &grip_b,
                        1.3,
                        None,
                    );
                }
            }

            rt.SetTransform(&Matrix3x2::identity());
            let _ = rt.EndDraw(None, None);
        }

        self.in_internal_present = true;
        surf.present(self.hwnd, self.pos_x, self.pos_y);
        self.in_internal_present = false;
    }
}

/// Computes the exact intersection of a ray `(ca, sa)` from origin with a centered rounded rectangle.
fn rounded_rect_ray_point(hw: f32, hh: f32, r: f32, ca: f32, sa: f32) -> (f32, f32) {
    let tx = if ca.abs() > 1e-5 {
        hw / ca.abs()
    } else {
        f32::MAX
    };
    let ty = if sa.abs() > 1e-5 {
        hh / sa.abs()
    } else {
        f32::MAX
    };
    let t = tx.min(ty);
    let mut x = ca * t;
    let mut y = sa * t;

    let ix = hw - r;
    let iy = hh - r;
    if x.abs() > ix && y.abs() > iy {
        let sx = x.signum();
        let sy = y.signum();
        let cx = sx * ix;
        let cy = sy * iy;
        // Ray-circle intersection for the corner arc
        let b = -(ca * cx + sa * cy);
        let c = cx * cx + cy * cy - r * r;
        let disc = (b * b - c).max(0.0).sqrt();
        let tc = -b + disc;
        x = ca * tc;
        y = sa * tc;
    }
    (x, y)
}

pub fn decode_owner_cmd(wparam: usize) -> Option<MediaCommand> {
    match wparam {
        MUSIC_CMD_PREV => Some(MediaCommand::Previous),
        MUSIC_CMD_PLAY_PAUSE => Some(MediaCommand::TogglePlayPause),
        MUSIC_CMD_NEXT => Some(MediaCommand::Next),
        _ => None,
    }
}

unsafe fn draw_tri(
    factory: &ID2D1Factory,
    rt: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    p0: D2D_POINT_2F,
    p1: D2D_POINT_2F,
    p2: D2D_POINT_2F,
) {
    if let Ok(geo) = factory.CreatePathGeometry() {
        if let Ok(sink) = geo.Open() {
            sink.BeginFigure(p0, D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(p1);
            sink.AddLine(p2);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            rt.FillGeometry(&geo, brush, None);
        }
    }
}

unsafe extern "system" fn music_card_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut MusicCardWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let card = &mut *ptr;

    match msg {
        WM_TIMER => {
            if wparam.0 == TIMER_FLUID {
                card.tick_fluid();
            } else if wparam.0 == TIMER_SAVE_BOUNDS {
                let _ = KillTimer(hwnd, TIMER_SAVE_BOUNDS);
                card.send_owner_cmd(MUSIC_CMD_POS_SAVED);
            }
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            if lparam.0 != 0 {
                let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
                card.on_get_minmax_info(mmi);
            }
            LRESULT(0)
        }
        WM_WINDOWPOSCHANGING => {
            if lparam.0 != 0 {
                let wp = &mut *(lparam.0 as *mut WINDOWPOS);
                card.on_window_pos_changing(wp);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_WINDOWPOSCHANGED => {
            if lparam.0 != 0 {
                let wp = &*(lparam.0 as *const WINDOWPOS);
                card.on_window_pos_changed(wp);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SETCURSOR => {
            if card.on_set_cursor() {
                return LRESULT(1);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDBLCLK => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            card.on_left_dblclk(x, y);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            card.on_left_down(x, y);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            card.on_mouse_move(x, y);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            card.on_left_up(x, y);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            card.on_right_up();
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            if delta > 0 {
                card.send_owner_cmd(MUSIC_CMD_VOL_UP);
            } else if delta < 0 {
                card.send_owner_cmd(MUSIC_CMD_VOL_DOWN);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            card.on_mouse_leave();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
