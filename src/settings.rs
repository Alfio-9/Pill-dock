use crate::config::{
    AccentColor, AltTabStyle, AppearanceConfig, AutoHideMode, BackgroundStyle, BehaviorConfig,
    ClockFormat, DockClickAction, DockConfig, IndicatorStyle, MusicCardCorner, MusicPosition,
    RadialMenuConfig, ThemePreset, TopIslandConfig, TopIslandMode, TopIslandPosition,
    TrayExpandStyle, TrayPosition,
};
use crate::layered::{trim_working_set, LayeredSurface};
use crate::windows_tracker::launch_app;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DCRenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetWindowLongPtrW, LoadCursorW, PostMessageW,
    RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CREATESTRUCTW, GWLP_USERDATA, HWND_TOPMOST, IDC_HAND, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOW,
    WM_APP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

pub const WM_SETTINGS_CHANGED: u32 = WM_APP + 20;
pub const WM_SETTINGS_TEST_NOTIF: u32 = WM_APP + 21;
pub const WM_SETTINGS_REFRESH_WALLPAPER: u32 = WM_APP + 22;

const PANEL_W: i32 = 660;
const PANEL_H: i32 = 636;
const SHADOW_PAD: i32 = 16;
const CONTENT_TOP_OFF: f32 = 100.0;
const CONTENT_BOT_OFF: f32 = PANEL_H as f32 - 14.0;
const VIEWPORT_H: f32 = CONTENT_BOT_OFF - CONTENT_TOP_OFF;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Dock,
    Pillola,
    Start,
    Radiale,
    Effetti,
    Sistema,
}

#[derive(Clone, Copy, PartialEq, Eq)]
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
    WallpaperBoost,
    AltTabCardWidth,
    AltTabOpacity,
}

pub struct SettingsWindow {
    pub hwnd: HWND,
    owner_hwnd: HWND,
    rt: ID2D1DCRenderTarget,
    header_fmt: IDWriteTextFormat,
    section_fmt: IDWriteTextFormat,
    label_fmt: IDWriteTextFormat,
    desc_fmt: IDWriteTextFormat,
    val_fmt: IDWriteTextFormat,
    center_fmt: IDWriteTextFormat,
    surface: Option<LayeredSurface>,

    pub config: DockConfig,
    tab: SettingsTab,
    scroll_y: f32,
    autostart: bool,
    visible: bool,
    pos_x: i32,
    pos_y: i32,

    dragging_window: bool,
    drag_offset_x: i32,
    drag_offset_y: i32,
    active_slider: Option<SliderId>,
    hover_close: bool,
    dock_bg_edit_right: bool,
    top_bg_edit_right: bool,
    start_bg_edit_right: bool,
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

        let header_fmt =
            make_fmt(19.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let section_fmt =
            make_fmt(12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let label_fmt =
            make_fmt(14.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let desc_fmt =
            make_fmt(12.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let val_fmt =
            make_fmt(12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let center_fmt =
            make_fmt(13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;

        let mut win = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            owner_hwnd,
            rt,
            header_fmt,
            section_fmt,
            label_fmt,
            desc_fmt,
            val_fmt,
            center_fmt,
            surface: None,
            config,
            tab: SettingsTab::Dock,
            scroll_y: 0.0,
            autostart: is_autostart_enabled(),
            visible: false,
            pos_x: 200,
            pos_y: 160,
            dragging_window: false,
            drag_offset_x: 0,
            drag_offset_y: 0,
            active_slider: None,
            hover_close: false,
            dock_bg_edit_right: false,
            top_bg_edit_right: false,
            start_bg_edit_right: false,
        });

        unsafe {
            let class_name = w!("PillDockSettingsClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(settings_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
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
                PANEL_W + SHADOW_PAD * 2,
                PANEL_H + SHADOW_PAD * 2,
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

        let mon_w = monitor_rect.right - monitor_rect.left;
        let mon_h = monitor_rect.bottom - monitor_rect.top;
        self.pos_x = monitor_rect.left + (mon_w - PANEL_W) / 2 - SHADOW_PAD;
        self.pos_y = monitor_rect.top + (mon_h - PANEL_H) / 2 - SHADOW_PAD;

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
            self.active_slider = None;
            self.surface = None;
            trim_working_set();
        }
    }

    pub fn render_now(&mut self) {
        if self.visible {
            self.render();
        }
    }

    fn content_height(tab: SettingsTab) -> f32 {
        match tab {
            SettingsTab::Dock => 1056.0,
            SettingsTab::Pillola => 1546.0,
            SettingsTab::Start => 880.0,
            SettingsTab::Radiale => 520.0,
            SettingsTab::Effetti => 2700.0,
            SettingsTab::Sistema => 320.0,
        }
    }

    fn max_scroll(&self) -> f32 {
        (Self::content_height(self.tab) - VIEWPORT_H).max(0.0)
    }

    fn in_rect(r: D2D_RECT_F, fx: f32, fy: f32) -> bool {
        fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom
    }

    fn close_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + PANEL_W as f32 - 42.0,
            top: oy + 14.0,
            right: ox + PANEL_W as f32 - 16.0,
            bottom: oy + 40.0,
        }
    }

    fn tab_rect(idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32 + 18.0;
        let oy = SHADOW_PAD as f32 + 56.0;
        let total = PANEL_W as f32 - 36.0;
        let w = (total - 20.0) / 6.0;
        let x = ox + (idx as f32) * (w + 4.0);
        D2D_RECT_F {
            left: x,
            top: oy,
            right: x + w,
            bottom: oy + 36.0,
        }
    }

    fn radial_prev_rect(idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let y = base_y + 114.0 + (idx as f32) * 52.0;
        D2D_RECT_F {
            left: ox + 220.0,
            top: y,
            right: ox + 252.0,
            bottom: y + 32.0,
        }
    }

    fn radial_next_rect(idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let y = base_y + 114.0 + (idx as f32) * 52.0;
        D2D_RECT_F {
            left: ox + 498.0,
            top: y,
            right: ox + 530.0,
            bottom: y + 32.0,
        }
    }

    fn radial_browse_rect(idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let y = base_y + 114.0 + (idx as f32) * 52.0;
        D2D_RECT_F {
            left: ox + 538.0,
            top: y,
            right: ox + PANEL_W as f32 - 34.0,
            bottom: y + 32.0,
        }
    }

    fn radial_reset_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        D2D_RECT_F {
            left: ox + 18.0,
            top: base_y + 452.0,
            right: ox + 178.0,
            bottom: base_y + 488.0,
        }
    }

    // All content-space coordinates are relative to `base_y = SHADOW_PAD + CONTENT_TOP_OFF`
    fn slider_track_rect(id: SliderId) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let y = base_y
            + match id {
                // Tab: Dock
                SliderId::DockHeight => 58.0,
                SliderId::DockIconSize => 106.0,
                SliderId::DockItemWidth => 154.0,
                SliderId::DockBottomMargin => 202.0,
                SliderId::DockRoundness => 250.0,
                SliderId::DockOpacity => 298.0,
                SliderId::HideDelay => 758.0,
                // Tab: Pillola
                SliderId::TopHeight => 932.0,
                SliderId::TopOpacity => 982.0,
                SliderId::NotifDuration => 1446.0,
                // Tab: Effetti
                SliderId::MagScale => 552.0,
                SliderId::MagTilt => 602.0,
                SliderId::AudioVizIntensity => 652.0,
                SliderId::BorderThickness => 854.0,
                SliderId::BorderGlow => 904.0,
                SliderId::FocusDimmerOpacity => 1044.0,
                SliderId::NoteWidth => 1624.0,
                SliderId::NoteHeight => 1674.0,
                SliderId::NoteFont => 1724.0,
                SliderId::NoteOpacity => 1774.0,
                SliderId::WallpaperBoost => 1982.0,
                SliderId::AltTabCardWidth => 2412.0,
                SliderId::AltTabOpacity => 2462.0,
                // Tab: Start
                SliderId::StartWidth => 226.0,
                SliderId::StartHeight => 276.0,
                SliderId::StartOpacity => 326.0,
            };
        D2D_RECT_F {
            left: ox + 32.0,
            top: y,
            right: ox + PANEL_W as f32 - 36.0,
            bottom: y + 6.0,
        }
    }

    fn seg_btn_rect(y_off: f32, count: usize, idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32 + 30.0;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let total = PANEL_W as f32 - 64.0;
        let gap = 6.0;
        let w = (total - gap * (count as f32 - 1.0)) / (count as f32);
        let x = ox + (idx as f32) * (w + gap);
        D2D_RECT_F {
            left: x,
            top: base_y + y_off,
            right: x + w,
            bottom: base_y + y_off + 36.0,
        }
    }

    fn bg_style_rect(y_off: f32, idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32 + 28.0;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let total = PANEL_W as f32 - 60.0;
        let w = (total - 25.0) / 6.0;
        let row = idx / 6;
        let col = idx % 6;
        let x = ox + (col as f32) * (w + 5.0);
        let y = base_y + y_off + (row as f32) * 64.0;
        D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + 58.0,
        }
    }

    fn toggle_rect_at(row_y_off: f32) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        D2D_RECT_F {
            left: ox + PANEL_W as f32 - 78.0,
            top: base_y + row_y_off + 10.0,
            right: ox + PANEL_W as f32 - 34.0,
            bottom: base_y + row_y_off + 34.0,
        }
    }

    fn swatch_rect(idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32 + 28.0;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF + 1144.0;
        let total = PANEL_W as f32 - 60.0;
        let w = (total - 25.0) / 6.0;
        let x = ox + (idx as f32) * (w + 5.0);
        D2D_RECT_F {
            left: x,
            top: base_y,
            right: x + w,
            bottom: base_y + 64.0,
        }
    }

    fn reset_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + 18.0,
            top: oy + PANEL_H as f32 - 54.0,
            right: ox + 226.0,
            bottom: oy + PANEL_H as f32 - 18.0,
        }
    }

    fn json_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + PANEL_W as f32 - 186.0,
            top: oy + PANEL_H as f32 - 54.0,
            right: ox + PANEL_W as f32 - 18.0,
            bottom: oy + PANEL_H as f32 - 18.0,
        }
    }

    fn slider_info(&self, id: SliderId) -> (&'static str, String, f32) {
        match id {
            SliderId::DockHeight => (
                "Altezza",
                format!("{} px", self.config.appearance.height),
                ((self.config.appearance.height - 42) as f32 / 30.0).clamp(0.0, 1.0),
            ),
            SliderId::DockIconSize => (
                "Icone",
                format!("{} px", self.config.appearance.icon_size.round() as i32),
                ((self.config.appearance.icon_size - 22.0) / 22.0).clamp(0.0, 1.0),
            ),
            SliderId::DockItemWidth => (
                "Spaziatura",
                format!("{} px", self.config.appearance.item_width.round() as i32),
                ((self.config.appearance.item_width - 38.0) / 26.0).clamp(0.0, 1.0),
            ),
            SliderId::DockBottomMargin => (
                "Margine",
                format!("{} px", self.config.appearance.bottom_margin),
                ((self.config.appearance.bottom_margin - 4) as f32 / 36.0).clamp(0.0, 1.0),
            ),
            SliderId::DockRoundness => (
                "Angoli",
                format!(
                    "{}%",
                    (self.config.appearance.corner_roundness * 100.0).round() as i32
                ),
                ((self.config.appearance.corner_roundness - 0.25) / 0.75).clamp(0.0, 1.0),
            ),
            SliderId::DockOpacity => (
                "Opacità",
                format!(
                    "{}%",
                    (self.config.appearance.bg_opacity * 100.0).round() as i32
                ),
                ((self.config.appearance.bg_opacity - 0.75) / 0.21).clamp(0.0, 1.0),
            ),
            SliderId::HideDelay => (
                "Ritardo",
                format!("{:.1} s", self.config.behavior.hide_delay_ms as f32 / 1000.0),
                ((self.config.behavior.hide_delay_ms as f32 - 800.0) / 2200.0).clamp(0.0, 1.0),
            ),
            SliderId::TopHeight => (
                "Altezza",
                format!("{} px", self.config.top_island.height),
                ((self.config.top_island.height - 42) as f32 / 30.0).clamp(0.0, 1.0),
            ),
            SliderId::TopOpacity => (
                "Opacità",
                format!(
                    "{}%",
                    (self.config.top_island.bg_opacity * 100.0).round() as i32
                ),
                ((self.config.top_island.bg_opacity - 0.75) / 0.21).clamp(0.0, 1.0),
            ),
            SliderId::MagScale => (
                "Ingrandimento",
                format!("{:.2}x", self.config.appearance.magnification_scale),
                ((self.config.appearance.magnification_scale - 1.0) / 0.70).clamp(0.0, 1.0),
            ),
            SliderId::MagTilt => (
                "Inclinazione icone",
                format!(
                    "{}%",
                    (self.config.appearance.magnification_tilt * 100.0).round() as i32
                ),
                (self.config.appearance.magnification_tilt / 2.0).clamp(0.0, 1.0),
            ),
            SliderId::AudioVizIntensity => (
                "Intensità Ferrofluid",
                format!(
                    "{}%",
                    (self.config.appearance.audio_visualizer_intensity * 100.0).round() as i32
                ),
                ((self.config.appearance.audio_visualizer_intensity - 0.20) / 1.80).clamp(0.0, 1.0),
            ),
            SliderId::BorderThickness => (
                "Spessore",
                format!("{:.1} px", self.config.appearance.border_thickness),
                ((self.config.appearance.border_thickness - 1.0) / 3.0).clamp(0.0, 1.0),
            ),
            SliderId::BorderGlow => (
                "Bagliore",
                format!(
                    "{}%",
                    (self.config.appearance.border_glow * 100.0).round() as i32
                ),
                self.config.appearance.border_glow.clamp(0.0, 1.0),
            ),
            SliderId::FocusDimmerOpacity => (
                "Oscuramento",
                format!(
                    "{}%",
                    (self.config.appearance.focus_dimmer_opacity * 100.0).round() as i32
                ),
                ((self.config.appearance.focus_dimmer_opacity - 0.05) / 0.45).clamp(0.0, 1.0),
            ),
            SliderId::NoteWidth => (
                "Larghezza",
                format!("{} px", self.config.sticky_note.width),
                ((self.config.sticky_note.width - 210) as f32 / 230.0).clamp(0.0, 1.0),
            ),
            SliderId::NoteHeight => (
                "Altezza",
                format!("{} px", self.config.sticky_note.height),
                ((self.config.sticky_note.height - 150) as f32 / 290.0).clamp(0.0, 1.0),
            ),
            SliderId::NoteFont => (
                "Testo",
                format!("{} px", self.config.sticky_note.font_size.round() as i32),
                ((self.config.sticky_note.font_size - 12.0) / 8.0).clamp(0.0, 1.0),
            ),
            SliderId::NoteOpacity => (
                "Opacità",
                format!("{}%", (self.config.sticky_note.opacity * 100.0).round() as i32),
                ((self.config.sticky_note.opacity - 0.55) / 0.41).clamp(0.0, 1.0),
            ),
            SliderId::StartWidth => (
                "Larghezza",
                format!("{} px", self.config.start_menu.width),
                ((self.config.start_menu.width - 440) as f32 / 280.0).clamp(0.0, 1.0),
            ),
            SliderId::StartHeight => (
                "Altezza",
                format!("{} px", self.config.start_menu.height),
                ((self.config.start_menu.height - 440) as f32 / 320.0).clamp(0.0, 1.0),
            ),
            SliderId::StartOpacity => (
                "Opacità",
                format!(
                    "{}%",
                    (self.config.start_menu.bg_opacity * 100.0).round() as i32
                ),
                ((self.config.start_menu.bg_opacity - 0.75) / 0.21).clamp(0.0, 1.0),
            ),
            SliderId::NotifDuration => (
                "Durata banner",
                format!("{:.1}s", self.config.top_island.notif_duration_ms as f32 / 1000.0),
                ((self.config.top_island.notif_duration_ms as f32 - 2500.0) / 7500.0).clamp(0.0, 1.0),
            ),
            SliderId::WallpaperBoost => (
                "Vivacità colore",
                format!(
                    "{}%",
                    (self.config.appearance.wallpaper_accent_boost * 100.0).round() as i32
                ),
                ((self.config.appearance.wallpaper_accent_boost - 0.80) / 1.00).clamp(0.0, 1.0),
            ),
            SliderId::AltTabCardWidth => (
                "Dimensione card",
                format!("{} px", self.config.alt_tab.card_width),
                ((self.config.alt_tab.card_width - 240) as f32 / 200.0).clamp(0.0, 1.0),
            ),
            SliderId::AltTabOpacity => (
                "Opacità",
                format!("{}%", (self.config.alt_tab.bg_opacity * 100.0).round() as i32),
                ((self.config.alt_tab.bg_opacity - 0.65) / 0.31).clamp(0.0, 1.0),
            ),
        }
    }

    fn apply_slider_frac(&mut self, id: SliderId, t: f32) {
        let t = t.clamp(0.0, 1.0);
        match id {
            SliderId::DockHeight => self.config.appearance.height = (42.0 + t * 30.0).round() as i32,
            SliderId::DockIconSize => self.config.appearance.icon_size = (22.0 + t * 22.0).round(),
            SliderId::DockItemWidth => self.config.appearance.item_width = (38.0 + t * 26.0).round(),
            SliderId::DockBottomMargin => {
                self.config.appearance.bottom_margin = (4.0 + t * 36.0).round() as i32
            }
            SliderId::DockRoundness => self.config.appearance.corner_roundness = 0.25 + t * 0.75,
            SliderId::DockOpacity => self.config.appearance.bg_opacity = 0.75 + t * 0.21,
            SliderId::HideDelay => {
                self.config.behavior.hide_delay_ms = (800.0 + (t * 22.0).round() * 100.0) as u64
            }
            SliderId::TopHeight => self.config.top_island.height = (42.0 + t * 30.0).round() as i32,
            SliderId::TopOpacity => self.config.top_island.bg_opacity = 0.75 + t * 0.21,
            SliderId::MagScale => {
                self.config.appearance.magnification_scale = 1.0 + (t * 70.0).round() / 100.0
            }
            SliderId::MagTilt => {
                self.config.appearance.magnification_tilt = (t * 20.0).round() / 10.0
            }
            SliderId::AudioVizIntensity => {
                self.config.appearance.audio_visualizer_intensity =
                    0.20 + (t * 36.0).round() * 0.05
            }
            SliderId::BorderThickness => {
                self.config.appearance.border_thickness = 1.0 + (t * 30.0).round() / 10.0
            }
            SliderId::BorderGlow => self.config.appearance.border_glow = t,
            SliderId::FocusDimmerOpacity => {
                self.config.appearance.focus_dimmer_opacity = 0.05 + t * 0.45
            }
            SliderId::NoteWidth => {
                self.config.sticky_note.width = (210.0 + t * 230.0).round() as i32
            }
            SliderId::NoteHeight => {
                self.config.sticky_note.height = (150.0 + t * 290.0).round() as i32
            }
            SliderId::NoteFont => {
                self.config.sticky_note.font_size = 12.0 + (t * 8.0).round()
            }
            SliderId::NoteOpacity => {
                self.config.sticky_note.opacity = 0.55 + t * 0.41
            }
            SliderId::StartWidth => {
                self.config.start_menu.width = (440.0 + t * 280.0).round() as i32
            }
            SliderId::StartHeight => {
                self.config.start_menu.height = (440.0 + t * 320.0).round() as i32
            }
            SliderId::StartOpacity => {
                self.config.start_menu.bg_opacity = 0.75 + t * 0.21
            }
            SliderId::NotifDuration => {
                self.config.top_island.notif_duration_ms = (2500.0 + (t * 15.0).round() * 500.0) as u64
            }
            SliderId::WallpaperBoost => {
                self.config.appearance.wallpaper_accent_boost = 0.80 + (t * 20.0).round() * 0.05
            }
            SliderId::AltTabCardWidth => {
                self.config.alt_tab.card_width = (240.0 + t * 200.0).round() as i32
            }
            SliderId::AltTabOpacity => {
                self.config.alt_tab.bg_opacity = 0.65 + t * 0.31
            }
        }
        self.notify_owner(false);
        self.render();
    }

    fn notify_owner(&self, save: bool) {
        unsafe {
            let _ = PostMessageW(
                self.owner_hwnd,
                WM_SETTINGS_CHANGED,
                WPARAM(if save { 1 } else { 0 }),
                LPARAM(0),
            );
        }
    }

    fn visible_sliders(&self) -> Vec<SliderId> {
        match self.tab {
            SettingsTab::Dock => vec![
                SliderId::DockHeight,
                SliderId::DockIconSize,
                SliderId::DockItemWidth,
                SliderId::DockBottomMargin,
                SliderId::DockRoundness,
                SliderId::DockOpacity,
                SliderId::HideDelay,
            ],
            SettingsTab::Pillola => vec![
                SliderId::TopHeight,
                SliderId::TopOpacity,
                SliderId::NotifDuration,
            ],
            SettingsTab::Start => vec![
                SliderId::StartWidth,
                SliderId::StartHeight,
                SliderId::StartOpacity,
            ],
            SettingsTab::Radiale => Vec::new(),
            SettingsTab::Effetti => vec![
                SliderId::MagScale,
                SliderId::MagTilt,
                SliderId::AudioVizIntensity,
                SliderId::BorderThickness,
                SliderId::BorderGlow,
                SliderId::FocusDimmerOpacity,
                SliderId::NoteWidth,
                SliderId::NoteHeight,
                SliderId::NoteFont,
                SliderId::NoteOpacity,
                SliderId::WallpaperBoost,
                SliderId::AltTabCardWidth,
                SliderId::AltTabOpacity,
            ],
            SettingsTab::Sistema => Vec::new(),
        }
    }

    fn on_mouse_wheel(&mut self, delta: i16) {
        let max_s = self.max_scroll();
        if max_s <= 0.0 {
            return;
        }
        let step = (delta as f32 / 120.0) * 52.0;
        let next = (self.scroll_y - step).clamp(0.0, max_s);
        if (next - self.scroll_y).abs() > 0.5 {
            self.scroll_y = next;
            self.render();
        }
    }

    fn on_left_down(&mut self, x: i32, y: i32) {
        let fx = x as f32;
        let fy = y as f32;

        // Close button
        if Self::in_rect(Self::close_btn_rect(), fx, fy) {
            self.close();
            return;
        }

        // 5 Tabs: Dock | Pillola | Radiale | Effetti | Sistema
        for (i, tab) in [
            (0, SettingsTab::Dock),
            (1, SettingsTab::Pillola),
            (2, SettingsTab::Start),
            (3, SettingsTab::Radiale),
            (4, SettingsTab::Effetti),
            (5, SettingsTab::Sistema),
        ] {
            if Self::in_rect(Self::tab_rect(i), fx, fy) {
                self.tab = tab;
                self.scroll_y = 0.0;
                self.render();
                return;
            }
        }

        // Footer buttons on Sistema tab (fixed outside scroll)
        if self.tab == SettingsTab::Sistema {
            if Self::in_rect(Self::reset_btn_rect(), fx, fy) {
                self.config.appearance = AppearanceConfig::default();
                self.config.behavior = BehaviorConfig::default();
                self.config.top_island = TopIslandConfig::default();
                self.config.radial_menu = RadialMenuConfig::default();
                self.notify_owner(true);
                self.render();
                return;
            }
            if Self::in_rect(Self::json_btn_rect(), fx, fy) {
                let path = DockConfig::config_path();
                launch_app(&path.to_string_lossy(), "");
                return;
            }
        }

        // Header drag
        if fy >= SHADOW_PAD as f32 && fy <= SHADOW_PAD as f32 + 50.0 {
            let mut pt = POINT::default();
            let _ = unsafe { GetCursorPos(&mut pt) };
            self.dragging_window = true;
            self.drag_offset_x = pt.x - self.pos_x;
            self.drag_offset_y = pt.y - self.pos_y;
            unsafe {
                SetCapture(self.hwnd);
            }
            return;
        }

        // Content viewport hit-testing (translated by scroll_y)
        let vp_top = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let vp_bot = SHADOW_PAD as f32 + CONTENT_BOT_OFF;
        if fy < vp_top || fy > vp_bot {
            return;
        }
        let cy = fy + self.scroll_y;

        // Sliders on current tab
        for id in self.visible_sliders() {
            let tr = Self::slider_track_rect(id);
            if fx >= tr.left - 8.0
                && fx <= tr.right + 8.0
                && cy >= tr.top - 12.0
                && cy <= tr.bottom + 12.0
            {
                self.active_slider = Some(id);
                let frac = (fx - tr.left) / (tr.right - tr.left);
                self.apply_slider_frac(id, frac);
                unsafe {
                    SetCapture(self.hwnd);
                }
                return;
            }
        }

        let hit_toggle = |row_y_off: f32| {
            let tr = Self::toggle_rect_at(row_y_off);
            fx >= SHADOW_PAD as f32 + 24.0
                && fx <= tr.right + 8.0
                && cy >= tr.top - 10.0
                && cy <= tr.bottom + 10.0
        };

        match self.tab {
            SettingsTab::Dock => {
                // Dock gradient mode selector (y_off = 368: Tinta unita | Sinistra | Destra)
                for i in 0..3 {
                    if Self::in_rect(Self::seg_btn_rect(368.0, 3, i), fx, cy) {
                        match i {
                            0 => {
                                self.config.appearance.bg_style_end = None;
                                self.dock_bg_edit_right = false;
                            }
                            1 => {
                                if self.config.appearance.bg_style_end.is_none() {
                                    let def = if self.config.appearance.bg_style == BackgroundStyle::IceBlue {
                                        BackgroundStyle::Midnight
                                    } else {
                                        BackgroundStyle::IceBlue
                                    };
                                    self.config.appearance.bg_style_end = Some(def);
                                }
                                self.dock_bg_edit_right = false;
                            }
                            _ => {
                                if self.config.appearance.bg_style_end.is_none() {
                                    let def = if self.config.appearance.bg_style == BackgroundStyle::IceBlue {
                                        BackgroundStyle::Midnight
                                    } else {
                                        BackgroundStyle::IceBlue
                                    };
                                    self.config.appearance.bg_style_end = Some(def);
                                }
                                self.dock_bg_edit_right = true;
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Background styles (y_off = 412)
                for (i, &style) in BackgroundStyle::ALL.iter().enumerate() {
                    if Self::in_rect(Self::bg_style_rect(412.0, i), fx, cy) {
                        if self.config.appearance.bg_style_end.is_some() && self.dock_bg_edit_right {
                            self.config.appearance.bg_style_end = Some(style);
                        } else {
                            self.config.appearance.bg_style = style;
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Indicator styles (y_off = 588)
                for (i, ind) in [
                    (0, IndicatorStyle::Dot),
                    (1, IndicatorStyle::Bar),
                    (2, IndicatorStyle::Glow),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(588.0, 3, i), fx, cy) {
                        self.config.appearance.indicator_style = ind;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Auto-hide mode (y_off = 678)
                for (i, mode) in [
                    (0, AutoHideMode::AlwaysHide),
                    (1, AutoHideMode::Smart),
                    (2, AutoHideMode::AlwaysVisible),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(678.0, 3, i), fx, cy) {
                        self.config.behavior.auto_hide_mode = mode;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Click action on focused app (y_off = 814)
                for (i, act) in [
                    (0, DockClickAction::Minimize),
                    (1, DockClickAction::NewWindow),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(814.0, 2, i), fx, cy) {
                        self.config.behavior.click_action = act;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Animations toggles (886, 934, 982)
                for (i, row_y) in [(0, 886.0), (1, 934.0), (2, 982.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.appearance.bounce_enabled =
                                    !self.config.appearance.bounce_enabled
                            }
                            1 => {
                                self.config.appearance.cursor_glow_enabled =
                                    !self.config.appearance.cursor_glow_enabled
                            }
                            _ => {
                                self.config.appearance.hover_preview_enabled =
                                    !self.config.appearance.hover_preview_enabled
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
            }
            SettingsTab::Pillola => {
                // Enable top island toggle (y_off = 10)
                if hit_toggle(10.0) {
                    self.config.top_island.enabled = !self.config.top_island.enabled;
                    self.config.appearance.show_top_island = self.config.top_island.enabled;
                    self.notify_owner(true);
                    self.render();
                    return;
                }
                // Position (y_off = 86)
                for (i, pos) in [
                    (0, TopIslandPosition::Left),
                    (1, TopIslandPosition::Center),
                    (2, TopIslandPosition::Right),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(86.0, 3, i), fx, cy) {
                        self.config.top_island.position = pos;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Visibility mode (y_off = 176)
                for (i, mode) in [
                    (0, TopIslandMode::CompactClock),
                    (1, TopIslandMode::AlwaysFull),
                    (2, TopIslandMode::FullAutoHide),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(176.0, 3, i), fx, cy) {
                        self.config.top_island.mode = mode;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Clock format (y_off = 266)
                for (i, fmt) in [
                    (0, ClockFormat::Full24h),
                    (1, ClockFormat::Full12h),
                    (2, ClockFormat::TimeOnly24h),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(266.0, 3, i), fx, cy) {
                        self.config.top_island.clock_format = fmt;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Show seconds toggle (y_off = 312)
                if hit_toggle(312.0) {
                    self.config.top_island.show_seconds = !self.config.top_island.show_seconds;
                    self.notify_owner(true);
                    self.render();
                    return;
                }
                // Visible elements toggles (384..720, 48px step)
                for (i, row_y) in [
                    (0, 384.0),
                    (1, 432.0),
                    (2, 480.0),
                    (3, 528.0),
                    (4, 576.0),
                    (5, 624.0),
                    (6, 672.0),
                    (7, 720.0),
                ] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.top_island.show_battery =
                                    !self.config.top_island.show_battery
                            }
                            1 => {
                                self.config.top_island.show_battery_pct =
                                    !self.config.top_island.show_battery_pct
                            }
                            2 => {
                                self.config.top_island.show_volume =
                                    !self.config.top_island.show_volume
                            }
                            3 => {
                                self.config.top_island.show_tray_btn =
                                    !self.config.top_island.show_tray_btn
                            }
                            4 => {
                                self.config.top_island.show_sys_monitor =
                                    !self.config.top_island.show_sys_monitor
                            }
                            5 => {
                                self.config.top_island.show_weather =
                                    !self.config.top_island.show_weather
                            }
                            6 => {
                                self.config.top_island.show_collapse_btn =
                                    !self.config.top_island.show_collapse_btn
                            }
                            _ => {
                                self.config.top_island.show_timer_btn =
                                    !self.config.top_island.show_timer_btn
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Background apps expand style (y_off = 794)
                for (i, st) in [
                    (0, TrayExpandStyle::Horizontal),
                    (1, TrayExpandStyle::Vertical),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(794.0, 2, i), fx, cy) {
                        self.config.top_island.tray_expand_style = st;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Background apps position (y_off = 840)
                for (i, tp) in [(0, TrayPosition::Left), (1, TrayPosition::Right)] {
                    if Self::in_rect(Self::seg_btn_rect(840.0, 2, i), fx, cy) {
                        self.config.top_island.tray_position = tp;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Top Island gradient mode selector (y_off = 1050: Tinta unita | Sinistra | Destra)
                for i in 0..3 {
                    if Self::in_rect(Self::seg_btn_rect(1050.0, 3, i), fx, cy) {
                        match i {
                            0 => {
                                self.config.top_island.bg_style_end = None;
                                self.top_bg_edit_right = false;
                            }
                            1 => {
                                if self.config.top_island.bg_style_end.is_none() {
                                    let def = if self.config.top_island.bg_style == BackgroundStyle::IceBlue {
                                        BackgroundStyle::Midnight
                                    } else {
                                        BackgroundStyle::IceBlue
                                    };
                                    self.config.top_island.bg_style_end = Some(def);
                                }
                                self.top_bg_edit_right = false;
                            }
                            _ => {
                                if self.config.top_island.bg_style_end.is_none() {
                                    let def = if self.config.top_island.bg_style == BackgroundStyle::IceBlue {
                                        BackgroundStyle::Midnight
                                    } else {
                                        BackgroundStyle::IceBlue
                                    };
                                    self.config.top_island.bg_style_end = Some(def);
                                }
                                self.top_bg_edit_right = true;
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Top Island Background styles (y_off = 1094)
                for (i, &style) in BackgroundStyle::ALL.iter().enumerate() {
                    if Self::in_rect(Self::bg_style_rect(1094.0, i), fx, cy) {
                        if self.config.top_island.bg_style_end.is_some() && self.top_bg_edit_right {
                            self.config.top_island.bg_style_end = Some(style);
                        } else {
                            self.config.top_island.bg_style = style;
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Windows Notifications toggles (1268, 1316, 1364)
                for (i, row_y) in [(0, 1268.0), (1, 1316.0), (2, 1364.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.top_island.show_win_notifications =
                                    !self.config.top_island.show_win_notifications
                            }
                            1 => {
                                self.config.top_island.notif_show_body =
                                    !self.config.top_island.notif_show_body
                            }
                            _ => {
                                self.config.top_island.notif_hide_native_toast =
                                    !self.config.top_island.notif_hide_native_toast
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Test notification button (1476)
                if Self::in_rect(Self::seg_btn_rect(1476.0, 1, 0), fx, cy) {
                    unsafe {
                        let _ = PostMessageW(
                            self.owner_hwnd,
                            WM_SETTINGS_TEST_NOTIF,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    return;
                }
            }
            SettingsTab::Start => {
                // Main Start toggles (14, 62, 110)
                for (i, row_y) in [(0, 14.0), (1, 62.0), (2, 110.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.start_menu.show_dock_button =
                                    !self.config.start_menu.show_dock_button
                            }
                            1 => {
                                self.config.start_menu.use_custom_start =
                                    !self.config.start_menu.use_custom_start
                            }
                            _ => {
                                self.config.start_menu.intercept_win_key =
                                    !self.config.start_menu.intercept_win_key
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Start gradient mode selector (392: Tinta unita | Sinistra | Destra)
                for i in 0..3 {
                    if Self::in_rect(Self::seg_btn_rect(392.0, 3, i), fx, cy) {
                        match i {
                            0 => {
                                self.config.start_menu.bg_style_end = None;
                                self.start_bg_edit_right = false;
                            }
                            1 => {
                                if self.config.start_menu.bg_style_end.is_none() {
                                    let def = if self.config.start_menu.bg_style
                                        == BackgroundStyle::IceBlue
                                    {
                                        BackgroundStyle::Midnight
                                    } else {
                                        BackgroundStyle::IceBlue
                                    };
                                    self.config.start_menu.bg_style_end = Some(def);
                                }
                                self.start_bg_edit_right = false;
                            }
                            _ => {
                                if self.config.start_menu.bg_style_end.is_none() {
                                    let def = if self.config.start_menu.bg_style
                                        == BackgroundStyle::IceBlue
                                    {
                                        BackgroundStyle::Midnight
                                    } else {
                                        BackgroundStyle::IceBlue
                                    };
                                    self.config.start_menu.bg_style_end = Some(def);
                                }
                                self.start_bg_edit_right = true;
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Start Background styles (436)
                for (i, &style) in BackgroundStyle::ALL.iter().enumerate() {
                    if Self::in_rect(Self::bg_style_rect(436.0, i), fx, cy) {
                        if self.config.start_menu.bg_style_end.is_some() && self.start_bg_edit_right
                        {
                            self.config.start_menu.bg_style_end = Some(style);
                        } else {
                            self.config.start_menu.bg_style = style;
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Pinned columns (614: 4 | 5 | 6)
                for (i, cols) in [(0, 4usize), (1, 5), (2, 6)] {
                    if Self::in_rect(Self::seg_btn_rect(614.0, 3, i), fx, cy) {
                        self.config.start_menu.pinned_cols = cols;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Layout toggles (664, 712, 760, 808)
                for (i, row_y) in [(0, 664.0), (1, 712.0), (2, 760.0), (3, 808.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.start_menu.show_search =
                                    !self.config.start_menu.show_search
                            }
                            1 => {
                                self.config.start_menu.show_pinned =
                                    !self.config.start_menu.show_pinned
                            }
                            2 => {
                                self.config.start_menu.show_all_apps =
                                    !self.config.start_menu.show_all_apps
                            }
                            _ => {
                                self.config.start_menu.show_footer =
                                    !self.config.start_menu.show_footer
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
            }
            SettingsTab::Radiale => {
                if hit_toggle(12.0) {
                    self.config.radial_menu.enabled = !self.config.radial_menu.enabled;
                    self.config.appearance.radial_menu_enabled = self.config.radial_menu.enabled;
                    self.notify_owner(true);
                    self.render();
                    return;
                }
                for i in 0..6 {
                    if Self::in_rect(Self::radial_prev_rect(i), fx, cy) {
                        self.config.radial_menu.slices[i].step_builtin(-1);
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                    if Self::in_rect(Self::radial_next_rect(i), fx, cy) {
                        self.config.radial_menu.slices[i].step_builtin(1);
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                    if Self::in_rect(Self::radial_browse_rect(i), fx, cy) {
                        if let Some(path) = pick_file_dialog(self.hwnd) {
                            self.config.radial_menu.slices[i].set_custom(path);
                            self.notify_owner(true);
                            self.render();
                        }
                        return;
                    }
                }
                if Self::in_rect(Self::radial_reset_rect(), fx, cy) {
                    self.config.radial_menu = RadialMenuConfig::default();
                    self.config.appearance.radial_menu_enabled = true;
                    self.notify_owner(true);
                    self.render();
                    return;
                }
            }
            SettingsTab::Effetti => {
                // 1-Click Theme Presets (y_off = 40)
                for (i, &preset) in ThemePreset::ALL.iter().enumerate() {
                    if Self::in_rect(Self::seg_btn_rect(40.0, 4, i), fx, cy) {
                        preset.apply(&mut self.config);
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Music module enable toggle (y_off = 126)
                if hit_toggle(126.0) {
                    self.config.appearance.show_music_pill =
                        !self.config.appearance.show_music_pill;
                    self.notify_owner(true);
                    self.render();
                    return;
                }
                // Music position (y_off = 198)
                for (i, pos) in [
                    (0, MusicPosition::DockLeft),
                    (1, MusicPosition::DockRight),
                    (2, MusicPosition::Floating),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(198.0, 3, i), fx, cy) {
                        self.config.music_card.position = pos;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Floating card corner snap presets (y_off = 244)
                for (i, corner) in [
                    (0, MusicCardCorner::TopLeft),
                    (1, MusicCardCorner::TopRight),
                    (2, MusicCardCorner::BottomLeft),
                    (3, MusicCardCorner::BottomRight),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(244.0, 4, i), fx, cy) {
                        self.config.music_card.position = MusicPosition::Floating;
                        self.config.music_card.corner = corner;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Modules toggles (316, 364, 412, 460)
                for (i, row_y) in [(0, 316.0), (1, 364.0), (2, 412.0), (3, 460.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.appearance.show_osd = !self.config.appearance.show_osd;
                            }
                            1 => {
                                self.config.appearance.magnification_enabled =
                                    !self.config.appearance.magnification_enabled;
                            }
                            2 => {
                                self.config.appearance.audio_visualizer_enabled =
                                    !self.config.appearance.audio_visualizer_enabled;
                            }
                            _ => {
                                self.config.appearance.island_events_enabled =
                                    !self.config.appearance.island_events_enabled;
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Window Border toggles (716, 764)
                for (i, row_y) in [(0, 716.0), (1, 764.0)] {
                    if hit_toggle(row_y) {
                        if i == 0 {
                            self.config.appearance.active_window_border =
                                !self.config.appearance.active_window_border;
                        } else {
                            self.config.appearance.border_aurora =
                                !self.config.appearance.border_aurora;
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Focus Dimmer toggle (968)
                if hit_toggle(968.0) {
                    self.config.appearance.focus_dimmer_enabled =
                        !self.config.appearance.focus_dimmer_enabled;
                    self.notify_owner(true);
                    self.render();
                    return;
                }
                // Accent swatches
                for (i, &color) in AccentColor::ALL.iter().enumerate() {
                    if Self::in_rect(Self::swatch_rect(i), fx, cy) {
                        self.config.appearance.accent_color = color;
                        self.config.appearance.wallpaper_accent_enabled = false;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Timer sound toggle (1272)
                if hit_toggle(1272.0) {
                    self.config.top_island.timer_sound = !self.config.top_island.timer_sound;
                    self.notify_owner(true);
                    self.render();
                    return;
                }
                // Timer presets (1346)
                for (i, presets) in [
                    (0, [5, 15, 25]),
                    (1, [10, 20, 45]),
                    (2, [15, 30, 60]),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(1346.0, 3, i), fx, cy) {
                        self.config.top_island.timer_presets = presets;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Sticky Note toggles (1444, 1492, 1540)
                for (i, row_y) in [(0, 1444.0), (1, 1492.0), (2, 1540.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => self.config.sticky_note.enabled = !self.config.sticky_note.enabled,
                            1 => {
                                self.config.sticky_note.always_on_top =
                                    !self.config.sticky_note.always_on_top
                            }
                            _ => self.config.sticky_note.locked = !self.config.sticky_note.locked,
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Wallpaper Dynamic Accent toggles (1854, 1902)
                for (i, row_y) in [(0, 1854.0), (1, 1902.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.appearance.wallpaper_accent_enabled =
                                    !self.config.appearance.wallpaper_accent_enabled
                            }
                            _ => {
                                self.config.appearance.wallpaper_accent_auto_refresh =
                                    !self.config.appearance.wallpaper_accent_auto_refresh
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Refresh wallpaper accent now button (2012)
                if Self::in_rect(Self::seg_btn_rect(2012.0, 1, 0), fx, cy) {
                    self.config.appearance.wallpaper_accent_enabled = true;
                    self.notify_owner(true);
                    unsafe {
                        let _ = PostMessageW(
                            self.owner_hwnd,
                            WM_SETTINGS_REFRESH_WALLPAPER,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    self.render();
                    return;
                }
                // Alt+Tab mode selector (2104: PillDock Glass | Windows nativo)
                for (i, use_glass) in [(0, true), (1, false)] {
                    if Self::in_rect(Self::seg_btn_rect(2104.0, 2, i), fx, cy) {
                        self.config.alt_tab.enabled = use_glass;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Alt+Tab Glass toggles (2148, 2196)
                for (i, row_y) in [(0, 2148.0), (1, 2196.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.alt_tab.live_previews =
                                    !self.config.alt_tab.live_previews
                            }
                            _ => {
                                self.config.alt_tab.show_close_btn =
                                    !self.config.alt_tab.show_close_btn
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Alt+Tab style selector (2272: Griglia | Panorama | Helix)
                for (i, st) in [
                    (0, AltTabStyle::Grid),
                    (1, AltTabStyle::Panorama),
                    (2, AltTabStyle::Helix),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(2272.0, 3, i), fx, cy) {
                        self.config.alt_tab.style = st;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Alt+Tab grid columns (2336)
                for (i, cols) in [(0, 3usize), (1, 4), (2, 5)] {
                    if Self::in_rect(Self::seg_btn_rect(2336.0, 3, i), fx, cy) {
                        self.config.alt_tab.max_columns = cols;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Alt+Tab background style (2526)
                for (i, &style) in BackgroundStyle::ALL.iter().enumerate() {
                    if Self::in_rect(Self::bg_style_rect(2526.0, i), fx, cy) {
                        self.config.alt_tab.bg_style = style;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
            }
            SettingsTab::Sistema => {
                for (i, row_y) in [(0, 14.0), (1, 74.0), (2, 122.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.behavior.hide_native_taskbar =
                                    !self.config.behavior.hide_native_taskbar
                            }
                            1 => {
                                self.config.behavior.hide_on_fullscreen =
                                    !self.config.behavior.hide_on_fullscreen
                            }
                            _ => {
                                self.autostart = !self.autostart;
                                set_autostart_enabled(self.autostart);
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
            }
        }
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        if self.dragging_window {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                self.pos_x = pt.x - self.drag_offset_x;
                self.pos_y = pt.y - self.drag_offset_y;
                if let Some(surf) = &self.surface {
                    surf.present(self.hwnd, self.pos_x, self.pos_y);
                }
            }
            return;
        }

        if let Some(id) = self.active_slider {
            let tr = Self::slider_track_rect(id);
            let frac = (x as f32 - tr.left) / (tr.right - tr.left);
            self.apply_slider_frac(id, frac);
            return;
        }

        let hc = Self::in_rect(Self::close_btn_rect(), x as f32, y as f32);
        if hc != self.hover_close {
            self.hover_close = hc;
            self.render();
        }
    }

    fn on_left_up(&mut self) {
        if self.dragging_window {
            self.dragging_window = false;
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        if self.active_slider.is_some() {
            self.active_slider = None;
            unsafe {
                let _ = ReleaseCapture();
            }
            self.notify_owner(true);
        }
    }

    fn render(&mut self) {
        let win_w = PANEL_W + SHADOW_PAD * 2;
        let win_h = PANEL_H + SHADOW_PAD * 2;
        if self.surface.is_none() {
            self.surface = LayeredSurface::new(win_w, win_h).ok();
        }

        let sliders: Vec<(SliderId, &'static str, String, f32)> = self
            .visible_sliders()
            .into_iter()
            .map(|id| {
                let (l, v, f) = self.slider_info(id);
                (id, l, v, f)
            })
            .collect();
        let max_s = self.max_scroll();
        let scroll = self.scroll_y.clamp(0.0, max_s);

        let Some(surf) = self.surface.as_mut() else {
            return;
        };
        surf.clear_transparent();
        if surf.bind(&self.rt).is_err() {
            return;
        }

        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = PANEL_W as f32;
        let ph = PANEL_H as f32;
        let radius = 22.0;
        let base_y = oy + CONTENT_TOP_OFF - scroll;

        let (ar, ag, ab) = self.config.appearance.effective_accent().rgb();
        let accent_is_light = (0.299 * ar + 0.587 * ag + 0.114 * ab) > 0.62;

        unsafe {
            let rt = &self.rt;
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            // 1. Soft shadow
            for (spread, y_off, alpha) in [(8.0, 6.0, 0.14), (4.0, 3.5, 0.22), (1.5, 1.5, 0.30)] {
                if let Ok(sh) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: alpha,
                    },
                    None,
                ) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: ox - spread,
                                top: oy - spread + y_off,
                                right: ox + pw + spread,
                                bottom: oy + ph + spread + y_off,
                            },
                            radiusX: radius + spread * 0.4,
                            radiusY: radius + spread * 0.4,
                        },
                        &sh,
                    );
                }
            }

            let panel_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: ox + 0.5,
                    top: oy + 0.5,
                    right: ox + pw - 0.5,
                    bottom: oy + ph - 0.5,
                },
                radiusX: radius,
                radiusY: radius,
            };

            // 2. Background gradient synced with Top Island theme
            let (c_top, c_mid, c_bot, b_top, b_bot, _, is_horiz) = self
                .config
                .top_island
                .bg_style
                .resolved_gradient(self.config.top_island.bg_style_end, 0.94);
            let bg_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: c_top[0],
                        g: c_top[1],
                        b: c_top[2],
                        a: (c_top[3] + 0.06).min(0.97),
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: D2D1_COLOR_F {
                        r: c_mid[0],
                        g: c_mid[1],
                        b: c_mid[2],
                        a: (c_mid[3] + 0.06).min(0.97),
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: c_bot[0],
                        g: c_bot[1],
                        b: c_bot[2],
                        a: (c_bot[3] + 0.06).min(0.98),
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
                    rt.FillRoundedRectangle(&panel_rr, &bg);
                }
            }

            // 3. Top-lit specular border synced with theme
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
                    rt.DrawRoundedRectangle(&panel_rr, &bb, 1.15, None);
                }
            }

            let white_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.96,
                    g: 0.97,
                    b: 1.0,
                    a: 0.98,
                },
                None,
            );
            let muted_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.65,
                    g: 0.69,
                    b: 0.76,
                    a: 0.92,
                },
                None,
            );
            let card_bg = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.055,
                },
                None,
            );
            let card_border = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.08,
                },
                None,
            );
            let track_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.14,
                },
                None,
            );
            let accent_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: ar,
                    g: ag,
                    b: ab,
                    a: 0.96,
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

            // 4. Header + close button
            if let Ok(wb) = &white_b {
                let title: Vec<u16> = OsStr::new("PillDock").encode_wide().collect();
                rt.DrawText(
                    &title,
                    &self.header_fmt,
                    &D2D_RECT_F {
                        left: ox + 22.0,
                        top: oy + 12.0,
                        right: ox + pw - 56.0,
                        bottom: oy + 42.0,
                    },
                    wb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            let cr = Self::close_btn_rect();
            let ccx = (cr.left + cr.right) * 0.5;
            let ccy = (cr.top + cr.bottom) * 0.5;
            let cbg = if self.hover_close {
                D2D1_COLOR_F {
                    r: 0.85,
                    g: 0.24,
                    b: 0.26,
                    a: 0.92,
                }
            } else {
                D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.10,
                }
            };
            if let Ok(cb) = rt.CreateSolidColorBrush(&cbg, None) {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: ccx, y: ccy },
                        radiusX: 12.0,
                        radiusY: 12.0,
                    },
                    &cb,
                );
            }
            if let Ok(wb) = &white_b {
                let d = 4.2;
                rt.DrawLine(
                    D2D_POINT_2F { x: ccx - d, y: ccy - d },
                    D2D_POINT_2F { x: ccx + d, y: ccy + d },
                    wb,
                    1.6,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: ccx + d, y: ccy - d },
                    D2D_POINT_2F { x: ccx - d, y: ccy + d },
                    wb,
                    1.6,
                    None,
                );
            }

            // 5. 4 Segmented Pill Tabs (Dock | Pillola | Effetti | Sistema)
            if let Ok(cb) = &card_bg {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: ox + 16.0,
                            top: oy + 54.0,
                            right: ox + pw - 16.0,
                            bottom: oy + 94.0,
                        },
                        radiusX: 20.0,
                        radiusY: 20.0,
                    },
                    cb,
                );
            }
            for (i, tab, lbl) in [
                (0, SettingsTab::Dock, "Dock"),
                (1, SettingsTab::Pillola, "Pillola"),
                (2, SettingsTab::Start, "Start"),
                (3, SettingsTab::Radiale, "Radiale"),
                (4, SettingsTab::Effetti, "Effetti"),
                (5, SettingsTab::Sistema, "Sistema"),
            ] {
                let tr = Self::tab_rect(i);
                let active = self.tab == tab;
                if active {
                    if let Ok(ab) = &accent_b {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: tr,
                                radiusX: 16.0,
                                radiusY: 16.0,
                            },
                            ab,
                        );
                    }
                }
                let text_b = if active {
                    if accent_is_light { &dark_b } else { &white_b }
                } else {
                    &muted_b
                };
                if let Ok(tb) = text_b {
                    let lw: Vec<u16> = OsStr::new(lbl).encode_wide().collect();
                    rt.DrawText(
                        &lw,
                        &self.center_fmt,
                        &tr,
                        tb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            // 6. Scrollable Content Viewport (clipped cleanly!)
            let vp_top = oy + CONTENT_TOP_OFF;
            let vp_bot = oy + CONTENT_BOT_OFF;
            rt.PushAxisAlignedClip(
                &D2D_RECT_F {
                    left: ox + 4.0,
                    top: vp_top,
                    right: ox + pw - 4.0,
                    bottom: vp_bot,
                },
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );

            // Helper: draw grouped card (y relative to base_y)
            let draw_card = |top_off: f32, bot_off: f32| {
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: ox + 18.0,
                        top: base_y + top_off,
                        right: ox + pw - 22.0,
                        bottom: base_y + bot_off,
                    },
                    radiusX: 16.0,
                    radiusY: 16.0,
                };
                if let Ok(cb) = &card_bg {
                    rt.FillRoundedRectangle(&rr, cb);
                }
                if let Ok(bd) = &card_border {
                    rt.DrawRoundedRectangle(&rr, bd, 1.0, None);
                }
            };

            let draw_section = |text: &str, top_off: f32| {
                if let Ok(mb) = &muted_b {
                    let w: Vec<u16> = OsStr::new(text).encode_wide().collect();
                    rt.DrawText(
                        &w,
                        &self.section_fmt,
                        &D2D_RECT_F {
                            left: ox + 32.0,
                            top: base_y + top_off,
                            right: ox + pw - 36.0,
                            bottom: base_y + top_off + 20.0,
                        },
                        mb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            };

            let draw_toggle = |tr: D2D_RECT_F, on: bool| {
                let h = tr.bottom - tr.top;
                let rr = D2D1_ROUNDED_RECT {
                    rect: tr,
                    radiusX: h * 0.5,
                    radiusY: h * 0.5,
                };
                if on {
                    if let Ok(ab) = &accent_b {
                        rt.FillRoundedRectangle(&rr, ab);
                    }
                } else if let Ok(tb) = &track_b {
                    rt.FillRoundedRectangle(&rr, tb);
                }
                let kx = if on {
                    tr.right - h * 0.5
                } else {
                    tr.left + h * 0.5
                };
                let knob_b = if on && accent_is_light {
                    &dark_b
                } else {
                    &white_b
                };
                if let Ok(kb) = knob_b {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: kx,
                                y: (tr.top + tr.bottom) * 0.5,
                            },
                            radiusX: h * 0.37,
                            radiusY: h * 0.37,
                        },
                        kb,
                    );
                }
            };

            let draw_toggle_row = |show_div: bool, row_y_off: f32, title: &str, desc: &str, on: bool| {
                let mut tr = Self::toggle_rect_at(row_y_off);
                tr.top -= scroll;
                tr.bottom -= scroll;
                let row_top = tr.top - 10.0;
                let has_desc = !desc.is_empty();
                if show_div {
                    if let Ok(bd) = &card_border {
                        rt.DrawLine(
                            D2D_POINT_2F {
                                x: ox + 30.0,
                                y: row_top - 1.0,
                            },
                            D2D_POINT_2F {
                                x: ox + pw - 34.0,
                                y: row_top - 1.0,
                            },
                            bd,
                            1.0,
                            None,
                        );
                    }
                }
                if let Ok(wb) = &white_b {
                    let tw: Vec<u16> = OsStr::new(title).encode_wide().collect();
                    let (t_top, t_bot) = if has_desc {
                        (row_top + 4.0, row_top + 24.0)
                    } else {
                        (tr.top - 2.0, tr.bottom + 2.0)
                    };
                    rt.DrawText(
                        &tw,
                        &self.label_fmt,
                        &D2D_RECT_F {
                            left: ox + 32.0,
                            top: t_top,
                            right: tr.left - 12.0,
                            bottom: t_bot,
                        },
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                if has_desc {
                    if let Ok(mb) = &muted_b {
                        let dw: Vec<u16> = OsStr::new(desc).encode_wide().collect();
                        rt.DrawText(
                            &dw,
                            &self.desc_fmt,
                            &D2D_RECT_F {
                                left: ox + 32.0,
                                top: row_top + 24.0,
                                right: tr.left - 12.0,
                                bottom: row_top + 42.0,
                            },
                            mb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
                draw_toggle(tr, on);
            };

            let draw_seg_row = |y_off: f32, items: &[(&str, bool)]| {
                let n = items.len();
                for (i, (lbl, active)) in items.iter().enumerate() {
                    let mut br = Self::seg_btn_rect(y_off, n, i);
                    br.top -= scroll;
                    br.bottom -= scroll;
                    let rr = D2D1_ROUNDED_RECT {
                        rect: br,
                        radiusX: 16.0,
                        radiusY: 16.0,
                    };
                    if *active {
                        if let Ok(ab) = &accent_b {
                            rt.FillRoundedRectangle(&rr, ab);
                        }
                    } else if let Ok(tb) = &track_b {
                        rt.FillRoundedRectangle(&rr, tb);
                    }
                    let tb = if *active {
                        if accent_is_light { &dark_b } else { &white_b }
                    } else {
                        &white_b
                    };
                    if let Ok(b) = tb {
                        let lw: Vec<u16> = OsStr::new(lbl).encode_wide().collect();
                        rt.DrawText(
                            &lw,
                            &self.center_fmt,
                            &br,
                            b,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
            };

            let draw_bg_picker = |y_off: f32, current: BackgroundStyle| {
                for (i, &style) in BackgroundStyle::ALL.iter().enumerate() {
                    let mut sr = Self::bg_style_rect(y_off, i);
                    sr.top -= scroll;
                    sr.bottom -= scroll;
                    let selected = style == current;
                    let rr = D2D1_ROUNDED_RECT {
                        rect: sr,
                        radiusX: 12.0,
                        radiusY: 12.0,
                    };
                    if selected {
                        if let Ok(tb) = &track_b {
                            rt.FillRoundedRectangle(&rr, tb);
                        }
                        if let Ok(ab) = &accent_b {
                            rt.DrawRoundedRectangle(&rr, ab, 1.4, None);
                        }
                    } else if let Ok(bd) = &card_border {
                        rt.DrawRoundedRectangle(&rr, bd, 1.0, None);
                    }
                    let cx = (sr.left + sr.right) * 0.5;
                    let cy = sr.top + 22.0;
                    let (cr, cg, cb_v) = style.swatch_rgb();
                    if let Ok(sb) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: cr,
                            g: cg,
                            b: cb_v,
                            a: 0.96,
                        },
                        None,
                    ) {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: cx - 19.0,
                                    top: cy - 8.5,
                                    right: cx + 19.0,
                                    bottom: cy + 8.5,
                                },
                                radiusX: 8.5,
                                radiusY: 8.5,
                            },
                            &sb,
                        );
                    }
                    if let Ok(wb) = &white_b {
                        rt.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: cx - 19.0,
                                    top: cy - 8.5,
                                    right: cx + 19.0,
                                    bottom: cy + 8.5,
                                },
                                radiusX: 8.5,
                                radiusY: 8.5,
                            },
                            wb,
                            1.0,
                            None,
                        );
                    }
                    if let Ok(tb) = if selected { &white_b } else { &muted_b } {
                        let lw: Vec<u16> = OsStr::new(style.label()).encode_wide().collect();
                        rt.DrawText(
                            &lw,
                            &self.val_fmt,
                            &D2D_RECT_F {
                                left: sr.left + 2.0,
                                top: sr.bottom - 22.0,
                                right: sr.right - 2.0,
                                bottom: sr.bottom - 3.0,
                            },
                            tb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
            };

            match self.tab {
                SettingsTab::Dock => {
                    // Card 1: Dimensioni
                    draw_card(4.0, 322.0);
                    draw_section("Dimensioni", 12.0);

                    // Card 2: Sfondo (Tinta unita / Sfumato SX -> DX + 2x5 grid)
                    draw_card(334.0, 546.0);
                    draw_section("Sfondo", 342.0);
                    let dock_grad = self.config.appearance.bg_style_end.is_some();
                    draw_seg_row(
                        368.0,
                        &[
                            ("Tinta unita", !dock_grad),
                            ("Sinistra (SX)", dock_grad && !self.dock_bg_edit_right),
                            ("Destra (DX)", dock_grad && self.dock_bg_edit_right),
                        ],
                    );
                    let dock_active_swatch = if dock_grad && self.dock_bg_edit_right {
                        self.config
                            .appearance
                            .bg_style_end
                            .unwrap_or(self.config.appearance.bg_style)
                    } else {
                        self.config.appearance.bg_style
                    };
                    draw_bg_picker(412.0, dock_active_swatch);

                    // Card 3: Indicatore
                    draw_card(558.0, 638.0);
                    draw_section("Indicatore", 565.0);
                    let ind = self.config.appearance.indicator_style;
                    draw_seg_row(
                        588.0,
                        &[
                            ("Puntino", ind == IndicatorStyle::Dot),
                            ("Barretta", ind == IndicatorStyle::Bar),
                            ("Bagliore", ind == IndicatorStyle::Glow),
                        ],
                    );

                    // Card 4: Visibilità e Click
                    draw_card(650.0, 864.0);
                    draw_section("Visibilità", 657.0);
                    let ah = self.config.behavior.auto_hide_mode;
                    draw_seg_row(
                        678.0,
                        &[
                            ("Auto-hide", ah == AutoHideMode::AlwaysHide),
                            ("Smart", ah == AutoHideMode::Smart),
                            ("Fisso", ah == AutoHideMode::AlwaysVisible),
                        ],
                    );
                    draw_section("Click su app aperta", 790.0);
                    let ca = self.config.behavior.click_action;
                    draw_seg_row(
                        814.0,
                        &[
                            ("Minimizza", ca == DockClickAction::Minimize),
                            ("Nuova finestra", ca == DockClickAction::NewWindow),
                        ],
                    );

                    // Card 5: Effetti dock
                    draw_card(876.0, 1036.0);
                    draw_toggle_row(
                        false,
                        886.0,
                        "Rimbalzo apertura",
                        "",
                        self.config.appearance.bounce_enabled,
                    );
                    draw_toggle_row(
                        true,
                        934.0,
                        "Bagliore cursore",
                        "",
                        self.config.appearance.cursor_glow_enabled,
                    );
                    draw_toggle_row(
                        true,
                        982.0,
                        "Anteprima finestre",
                        "",
                        self.config.appearance.hover_preview_enabled,
                    );
                }
                SettingsTab::Pillola => {
                    // Card 1: Generale & Posizione
                    draw_card(4.0, 134.0);
                    draw_toggle_row(
                        false,
                        10.0,
                        "Pillola superiore",
                        "",
                        self.config.top_island.enabled,
                    );
                    draw_section("Posizione", 62.0);
                    let pos = self.config.top_island.position;
                    draw_seg_row(
                        86.0,
                        &[
                            ("Sinistra", pos == TopIslandPosition::Left),
                            ("Centro", pos == TopIslandPosition::Center),
                            ("Destra", pos == TopIslandPosition::Right),
                        ],
                    );

                    // Card 2: Visibilità
                    draw_card(146.0, 224.0);
                    draw_section("Visibilità", 153.0);
                    let tm = self.config.top_island.mode;
                    draw_seg_row(
                        176.0,
                        &[
                            ("Compatta", tm == TopIslandMode::CompactClock),
                            ("Intera", tm == TopIslandMode::AlwaysFull),
                            ("Auto-hide", tm == TopIslandMode::FullAutoHide),
                        ],
                    );

                    // Card 3: Orologio
                    draw_card(236.0, 364.0);
                    draw_section("Orologio", 243.0);
                    let cf = self.config.top_island.clock_format;
                    draw_seg_row(
                        266.0,
                        &[
                            ("24h + Data", cf == ClockFormat::Full24h),
                            ("12h + Data", cf == ClockFormat::Full12h),
                            ("Solo ora", cf == ClockFormat::TimeOnly24h),
                        ],
                    );
                    draw_toggle_row(
                        false,
                        312.0,
                        "Secondi",
                        "",
                        self.config.top_island.show_seconds,
                    );

                    // Card 4: Elementi
                    draw_card(376.0, 888.0);
                    draw_toggle_row(
                        false,
                        384.0,
                        "Batteria",
                        "",
                        self.config.top_island.show_battery,
                    );
                    draw_toggle_row(
                        true,
                        432.0,
                        "Percentuale batteria",
                        "",
                        self.config.top_island.show_battery_pct,
                    );
                    draw_toggle_row(
                        true,
                        480.0,
                        "Volume",
                        "",
                        self.config.top_island.show_volume,
                    );
                    draw_toggle_row(
                        true,
                        528.0,
                        "App in background",
                        "",
                        self.config.top_island.show_tray_btn,
                    );
                    draw_toggle_row(
                        true,
                        576.0,
                        "Monitor risorse",
                        "",
                        self.config.top_island.show_sys_monitor,
                    );
                    draw_toggle_row(
                        true,
                        624.0,
                        "Meteo",
                        "",
                        self.config.top_island.show_weather,
                    );
                    draw_toggle_row(
                        true,
                        672.0,
                        "Freccia riduci (^)",
                        "",
                        self.config.top_island.show_collapse_btn,
                    );
                    draw_toggle_row(
                        true,
                        720.0,
                        "Timer / Pomodoro",
                        "",
                        self.config.top_island.show_timer_btn,
                    );
                    draw_section("App in background", 772.0);
                    let ts = self.config.top_island.tray_expand_style;
                    draw_seg_row(
                        794.0,
                        &[
                            ("Orizzontale", ts == TrayExpandStyle::Horizontal),
                            ("Verticale", ts == TrayExpandStyle::Vertical),
                        ],
                    );
                    let tp = self.config.top_island.tray_position;
                    draw_seg_row(
                        840.0,
                        &[
                            ("Sinistra", tp == TrayPosition::Left),
                            ("Destra", tp == TrayPosition::Right),
                        ],
                    );

                    // Card 5: Aspetto (Tinta unita / Sfumato SX -> DX + 2x5 Sfondo grid)
                    draw_card(900.0, 1230.0);
                    draw_section("Aspetto", 907.0);
                    draw_section("Sfondo", 1026.0);
                    let top_grad = self.config.top_island.bg_style_end.is_some();
                    draw_seg_row(
                        1050.0,
                        &[
                            ("Tinta unita", !top_grad),
                            ("Sinistra (SX)", top_grad && !self.top_bg_edit_right),
                            ("Destra (DX)", top_grad && self.top_bg_edit_right),
                        ],
                    );
                    let top_active_swatch = if top_grad && self.top_bg_edit_right {
                        self.config
                            .top_island
                            .bg_style_end
                            .unwrap_or(self.config.top_island.bg_style)
                    } else {
                        self.config.top_island.bg_style
                    };
                    draw_bg_picker(1094.0, top_active_swatch);

                    // Card 6: Notifiche Windows nella Pillola
                    draw_card(1242.0, 1526.0);
                    draw_section("Notifiche Windows", 1250.0);
                    draw_toggle_row(
                        false,
                        1268.0,
                        "Mostra notifiche nella Pillola",
                        "Intercetta i toast di Windows 11",
                        self.config.top_island.show_win_notifications,
                    );
                    draw_toggle_row(
                        true,
                        1316.0,
                        "Mostra anteprima testo",
                        "",
                        self.config.top_island.notif_show_body,
                    );
                    draw_toggle_row(
                        true,
                        1364.0,
                        "Nascondi toast nativo Windows",
                        "",
                        self.config.top_island.notif_hide_native_toast,
                    );
                    draw_seg_row(1476.0, &[("Invia notifica di test nella Pillola", false)]);
                }
                SettingsTab::Start => {
                    // Card 1: Generale Start
                    draw_card(4.0, 160.0);
                    draw_toggle_row(
                        false,
                        14.0,
                        "Tasto Windows sul Dock",
                        "",
                        self.config.start_menu.show_dock_button,
                    );
                    draw_toggle_row(
                        true,
                        62.0,
                        "Usa PillStart",
                        "",
                        self.config.start_menu.use_custom_start,
                    );
                    draw_toggle_row(
                        true,
                        110.0,
                        "Intercetta tasto Win",
                        "",
                        self.config.start_menu.intercept_win_key,
                    );

                    // Card 2: Dimensioni
                    draw_card(172.0, 346.0);
                    draw_section("Dimensioni", 179.0);

                    // Card 3: Sfondo
                    draw_card(358.0, 570.0);
                    draw_section("Sfondo", 366.0);
                    let sm_grad = self.config.start_menu.bg_style_end.is_some();
                    draw_seg_row(
                        392.0,
                        &[
                            ("Tinta unita", !sm_grad),
                            ("Sinistra (SX)", sm_grad && !self.start_bg_edit_right),
                            ("Destra (DX)", sm_grad && self.start_bg_edit_right),
                        ],
                    );
                    let sm_swatch = if sm_grad && self.start_bg_edit_right {
                        self.config
                            .start_menu
                            .bg_style_end
                            .unwrap_or(self.config.start_menu.bg_style)
                    } else {
                        self.config.start_menu.bg_style
                    };
                    draw_bg_picker(436.0, sm_swatch);

                    // Card 4: Layout
                    draw_card(582.0, 860.0);
                    draw_section("Colonne Preferiti", 590.0);
                    let cols = self.config.start_menu.pinned_cols;
                    draw_seg_row(
                        614.0,
                        &[("4", cols == 4), ("5", cols == 5), ("6", cols == 6)],
                    );
                    draw_toggle_row(
                        false,
                        664.0,
                        "Barra di ricerca",
                        "",
                        self.config.start_menu.show_search,
                    );
                    draw_toggle_row(
                        true,
                        712.0,
                        "Preferiti",
                        "",
                        self.config.start_menu.show_pinned,
                    );
                    draw_toggle_row(
                        true,
                        760.0,
                        "Tutte le app",
                        "",
                        self.config.start_menu.show_all_apps,
                    );
                    draw_toggle_row(
                        true,
                        808.0,
                        "Utente & alimentazione",
                        "",
                        self.config.start_menu.show_footer,
                    );
                }
                SettingsTab::Radiale => {
                    // Card 1: Enable Radial Menu
                    draw_card(4.0, 68.0);
                    draw_toggle_row(
                        false,
                        12.0,
                        "Menu radiale",
                        "Click rotella sul desktop",
                        self.config.radial_menu.enabled,
                    );

                    // Card 2: Customize all 6 slices
                    draw_card(80.0, 440.0);
                    draw_section("Spicchi", 88.0);
                    let pos_labels = [
                        "12h",
                        "2h",
                        "4h",
                        "6h",
                        "8h",
                        "10h",
                    ];
                    for (i, pos_lbl) in pos_labels.iter().enumerate() {
                        let mut pr = Self::radial_prev_rect(i);
                        let mut nr = Self::radial_next_rect(i);
                        let mut br = Self::radial_browse_rect(i);
                        pr.top -= scroll;
                        pr.bottom -= scroll;
                        nr.top -= scroll;
                        nr.bottom -= scroll;
                        br.top -= scroll;
                        br.bottom -= scroll;
                        if i > 0 {
                            if let Ok(bd) = &card_border {
                                rt.DrawLine(
                                    D2D_POINT_2F {
                                        x: ox + 30.0,
                                        y: pr.top - 12.0,
                                    },
                                    D2D_POINT_2F {
                                        x: ox + pw - 34.0,
                                        y: pr.top - 12.0,
                                    },
                                    bd,
                                    1.0,
                                    None,
                                );
                            }
                        }
                        if let Ok(wb) = &white_b {
                            let pl: Vec<u16> = OsStr::new(pos_lbl).encode_wide().collect();
                            rt.DrawText(
                                &pl,
                                &self.label_fmt,
                                &D2D_RECT_F {
                                    left: ox + 32.0,
                                    top: pr.top,
                                    right: pr.left - 8.0,
                                    bottom: pr.bottom,
                                },
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        // Prev `‹` and Next `›` buttons
                        for (r, arrow) in [(pr, "‹"), (nr, "›")] {
                            if let Ok(tb) = &track_b {
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: r,
                                        radiusX: 11.0,
                                        radiusY: 11.0,
                                    },
                                    tb,
                                );
                            }
                            if let Ok(wb) = &white_b {
                                let aw: Vec<u16> = OsStr::new(arrow).encode_wide().collect();
                                rt.DrawText(
                                    &aw,
                                    &self.center_fmt,
                                    &r,
                                    wb,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                        }
                        // Current action / custom app label badge between ‹ and ›
                        let act_r = D2D_RECT_F {
                            left: pr.right + 4.0,
                            top: pr.top,
                            right: nr.left - 4.0,
                            bottom: pr.bottom,
                        };
                        let is_custom = self.config.radial_menu.slices[i].custom_path.is_some();
                        if let Ok(cb) = &card_bg {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: act_r,
                                    radiusX: 11.0,
                                    radiusY: 11.0,
                                },
                                cb,
                            );
                        }
                        if is_custom {
                            if let Ok(ab) = &accent_b {
                                rt.DrawRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: act_r,
                                        radiusX: 11.0,
                                        radiusY: 11.0,
                                    },
                                    ab,
                                    1.2,
                                    None,
                                );
                            }
                        }
                        if let Ok(wb) = &white_b {
                            let disp = self.config.radial_menu.slices[i].display_label();
                            let al: Vec<u16> = OsStr::new(&disp).encode_wide().collect();
                            rt.DrawText(
                                &al,
                                &self.val_fmt,
                                &act_r,
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        // `Sfoglia` button to pick any custom .exe / .lnk / file
                        if let Ok(tb) = &track_b {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: br,
                                    radiusX: 11.0,
                                    radiusY: 11.0,
                                },
                                tb,
                            );
                        }
                        if let Ok(wb) = &white_b {
                            let sw: Vec<u16> = OsStr::new("Sfoglia").encode_wide().collect();
                            rt.DrawText(
                                &sw,
                                &self.val_fmt,
                                &br,
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }

                    // Dedicated Reset Button for Radial Menu
                    let mut rr = Self::radial_reset_rect();
                    rr.top -= scroll;
                    rr.bottom -= scroll;
                    if let Ok(tb) = &track_b {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: rr,
                                radiusX: 16.0,
                                radiusY: 16.0,
                            },
                            tb,
                        );
                    }
                    if let Ok(wb) = &white_b {
                        let rw: Vec<u16> = OsStr::new("Ripristina")
                            .encode_wide()
                            .collect();
                        rt.DrawText(
                            &rw,
                            &self.center_fmt,
                            &rr,
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
                SettingsTab::Effetti => {
                    // Card 1: Temi
                    draw_card(4.0, 88.0);
                    draw_section("Temi rapidi", 12.0);
                    draw_seg_row(
                        40.0,
                        &[
                            (ThemePreset::ObsidianMinimal.label(), false),
                            (ThemePreset::IceNord.label(), false),
                            (ThemePreset::NeonViolet.label(), false),
                            (ThemePreset::LiquidGlass.label(), false),
                        ],
                    );

                    // Card 2: Musica
                    draw_card(100.0, 294.0);
                    draw_section("Musica", 107.0);
                    draw_toggle_row(
                        false,
                        126.0,
                        "Modulo musica",
                        "",
                        self.config.appearance.show_music_pill,
                    );
                    draw_section("Posizione", 174.0);
                    let mp = self.config.music_card.position;
                    draw_seg_row(
                        198.0,
                        &[
                            ("Dock SX", mp == MusicPosition::DockLeft),
                            ("Dock DX", mp == MusicPosition::DockRight),
                            ("Flottante", mp == MusicPosition::Floating),
                        ],
                    );
                    let mc_corner = self.config.music_card.corner;
                    let is_float = mp == MusicPosition::Floating;
                    draw_seg_row(
                        244.0,
                        &[
                            ("Alto SX", is_float && mc_corner == MusicCardCorner::TopLeft),
                            ("Alto DX", is_float && mc_corner == MusicCardCorner::TopRight),
                            (
                                "Basso SX",
                                is_float && mc_corner == MusicCardCorner::BottomLeft,
                            ),
                            (
                                "Basso DX",
                                is_float && mc_corner == MusicCardCorner::BottomRight,
                            ),
                        ],
                    );

                    // Card 3: Effetti & Moduli
                    draw_card(306.0, 684.0);
                    draw_toggle_row(
                        false,
                        316.0,
                        "OSD Volume & Luminosità",
                        "",
                        self.config.appearance.show_osd,
                    );
                    draw_toggle_row(
                        true,
                        364.0,
                        "Magnification",
                        "",
                        self.config.appearance.magnification_enabled,
                    );
                    draw_toggle_row(
                        true,
                        412.0,
                        "Ferrofluid musica",
                        "",
                        self.config.appearance.audio_visualizer_enabled,
                    );
                    draw_toggle_row(
                        true,
                        460.0,
                        "Eventi pillola",
                        "",
                        self.config.appearance.island_events_enabled,
                    );

                    // Card 4: Bordo finestra
                    draw_card(696.0, 936.0);
                    draw_section("Bordo finestra", 703.0);
                    draw_toggle_row(
                        false,
                        716.0,
                        "Bordo attivo",
                        "",
                        self.config.appearance.active_window_border,
                    );
                    draw_toggle_row(
                        true,
                        764.0,
                        "Gradiente Aurora",
                        "",
                        self.config.appearance.border_aurora,
                    );

                    // Card 5: Focus Dimmer
                    draw_card(948.0, 1076.0);
                    draw_section("Focus Dimmer", 955.0);
                    draw_toggle_row(
                        false,
                        968.0,
                        "Oscura sfondo",
                        "",
                        self.config.appearance.focus_dimmer_enabled,
                    );

                    // Card 6: Colore accento
                    draw_card(1088.0, 1234.0);
                    draw_section("Colore accento", 1104.0);
                    let names = ["Ghiaccio", "Blu", "Viola", "Smeraldo", "Ambra", "Rosa"];
                    for (i, &color) in AccentColor::ALL.iter().enumerate() {
                        let mut sr = Self::swatch_rect(i);
                        sr.top -= scroll;
                        sr.bottom -= scroll;
                        let selected = color == self.config.appearance.accent_color;
                        if selected {
                            if let Ok(tb) = &track_b {
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: sr,
                                        radiusX: 12.0,
                                        radiusY: 12.0,
                                    },
                                    tb,
                                );
                            }
                        }
                        let cx = (sr.left + sr.right) * 0.5;
                        let cy = sr.top + 22.0;
                        let (cr, cg, cb_v) = color.rgb();
                        if let Ok(sb) = rt.CreateSolidColorBrush(
                            &D2D1_COLOR_F {
                                r: cr,
                                g: cg,
                                b: cb_v,
                                a: 0.98,
                            },
                            None,
                        ) {
                            rt.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: D2D_POINT_2F { x: cx, y: cy },
                                    radiusX: 11.0,
                                    radiusY: 11.0,
                                },
                                &sb,
                            );
                        }
                        if selected {
                            if let Ok(wb) = &white_b {
                                rt.DrawEllipse(
                                    &D2D1_ELLIPSE {
                                        point: D2D_POINT_2F { x: cx, y: cy },
                                        radiusX: 14.0,
                                        radiusY: 14.0,
                                    },
                                    wb,
                                    1.6,
                                    None,
                                );
                            }
                        }
                        if let Ok(tb) = if selected { &white_b } else { &muted_b } {
                            let nw: Vec<u16> = OsStr::new(names[i]).encode_wide().collect();
                            rt.DrawText(
                                &nw,
                                &self.val_fmt,
                                &D2D_RECT_F {
                                    left: sr.left,
                                    top: sr.bottom - 20.0,
                                    right: sr.right,
                                    bottom: sr.bottom - 2.0,
                                },
                                tb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }

                    // Card 7: Timer
                    draw_card(1246.0, 1406.0);
                    draw_section("Timer", 1254.0);
                    draw_toggle_row(
                        false,
                        1272.0,
                        "Suono fine timer",
                        "",
                        self.config.top_island.timer_sound,
                    );
                    draw_section("Preset rapidi", 1322.0);
                    let tp = self.config.top_island.timer_presets;
                    draw_seg_row(
                        1346.0,
                        &[
                            ("5 / 15 / 25m", tp == [5, 15, 25]),
                            ("10 / 20 / 45m", tp == [10, 20, 45]),
                            ("15 / 30 / 60m", tp == [15, 30, 60]),
                        ],
                    );

                    // Card 8: Note desktop
                    draw_card(1418.0, 1816.0);
                    draw_section("Note desktop", 1426.0);
                    draw_toggle_row(
                        false,
                        1444.0,
                        "Note rapide",
                        "Ctrl + click destro sul desktop",
                        self.config.sticky_note.enabled,
                    );
                    draw_toggle_row(
                        true,
                        1492.0,
                        "Sempre in primo piano",
                        "",
                        self.config.sticky_note.always_on_top,
                    );
                    draw_toggle_row(
                        true,
                        1540.0,
                        "Blocca posizione",
                        "",
                        self.config.sticky_note.locked,
                    );

                    // Card 9: Accento dinamico dal Wallpaper (Material You)
                    draw_card(1828.0, 2062.0);
                    draw_section("Accento dinamico (Wallpaper)", 1836.0);
                    draw_toggle_row(
                        false,
                        1854.0,
                        "Colore accento dallo sfondo",
                        "Estrae il colore dominante stile Material You",
                        self.config.appearance.wallpaper_accent_enabled,
                    );
                    draw_toggle_row(
                        true,
                        1902.0,
                        "Aggiornamento automatico",
                        "",
                        self.config.appearance.wallpaper_accent_auto_refresh,
                    );
                    draw_seg_row(2012.0, &[("Aggiorna colore dallo sfondo ora", false)]);

                    // Card 10: Alt+Tab in Vetro (DWM)
                    draw_card(2074.0, 2680.0);
                    draw_section("Alt+Tab (Switcher finestre)", 2082.0);
                    draw_seg_row(
                        2104.0,
                        &[
                            ("PillDock Glass", self.config.alt_tab.enabled),
                            ("Windows nativo", !self.config.alt_tab.enabled),
                        ],
                    );
                    draw_toggle_row(
                        true,
                        2148.0,
                        "Anteprime live DWM",
                        "",
                        self.config.alt_tab.live_previews,
                    );
                    draw_toggle_row(
                        true,
                        2196.0,
                        "Pulsante chiudi (×) sulle card",
                        "",
                        self.config.alt_tab.show_close_btn,
                    );
                    draw_section("Stile switcher", 2248.0);
                    let ats = self.config.alt_tab.style;
                    draw_seg_row(
                        2272.0,
                        &[
                            ("Griglia", ats == AltTabStyle::Grid),
                            ("Panorama", ats == AltTabStyle::Panorama),
                            ("Helix", ats == AltTabStyle::Helix),
                        ],
                    );
                    draw_section("Colonne griglia", 2314.0);
                    let ac = self.config.alt_tab.max_columns;
                    draw_seg_row(
                        2336.0,
                        &[
                            ("3 colonne", ac == 3),
                            ("4 colonne", ac == 4),
                            ("5 colonne", ac == 5),
                        ],
                    );
                    draw_section("Sfondo Alt+Tab", 2502.0);
                    draw_bg_picker(2526.0, self.config.alt_tab.bg_style);
                }
                SettingsTab::Sistema => {
                    draw_card(4.0, 180.0);
                    draw_toggle_row(
                        false,
                        14.0,
                        "Nascondi taskbar Windows",
                        "Ripristino: Ctrl+Alt+Shift+R",
                        self.config.behavior.hide_native_taskbar,
                    );
                    draw_toggle_row(
                        true,
                        74.0,
                        "Modalità gioco",
                        "",
                        self.config.behavior.hide_on_fullscreen,
                    );
                    draw_toggle_row(
                        true,
                        122.0,
                        "Avvia con Windows",
                        "",
                        self.autostart,
                    );
                }
            }

            // 7. Render all active sliders on the current tab (shifted by -scroll)
            for (id, label, val_str, frac) in &sliders {
                let mut tr = Self::slider_track_rect(*id);
                tr.top -= scroll;
                tr.bottom -= scroll;
                let label_top = tr.top - 29.0;

                if let Ok(wb) = &white_b {
                    let lw: Vec<u16> = OsStr::new(label).encode_wide().collect();
                    rt.DrawText(
                        &lw,
                        &self.label_fmt,
                        &D2D_RECT_F {
                            left: tr.left,
                            top: label_top,
                            right: tr.right - 74.0,
                            bottom: tr.top - 6.0,
                        },
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                let badge_r = D2D_RECT_F {
                    left: tr.right - 64.0,
                    top: label_top,
                    right: tr.right,
                    bottom: tr.top - 6.0,
                };
                if let Ok(tb) = &track_b {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: badge_r,
                            radiusX: 9.0,
                            radiusY: 9.0,
                        },
                        tb,
                    );
                }
                if let Ok(wb) = &white_b {
                    let vw: Vec<u16> = OsStr::new(val_str).encode_wide().collect();
                    rt.DrawText(
                        &vw,
                        &self.val_fmt,
                        &badge_r,
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                if let Ok(tb) = &track_b {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: tr,
                            radiusX: 3.5,
                            radiusY: 3.5,
                        },
                        tb,
                    );
                }
                let knob_x = tr.left + (tr.right - tr.left) * (*frac);
                if let Ok(ab) = &accent_b {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: tr.left,
                                top: tr.top,
                                right: knob_x.max(tr.left + 4.0),
                                bottom: tr.bottom,
                            },
                            radiusX: 3.5,
                            radiusY: 3.5,
                        },
                        ab,
                    );
                }
                if let Ok(wb) = &white_b {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: knob_x,
                                y: (tr.top + tr.bottom) * 0.5,
                            },
                            radiusX: 7.5,
                            radiusY: 7.5,
                        },
                        wb,
                    );
                }
            }

            rt.PopAxisAlignedClip();

            // 8. Sleek thin scrollbar indicator when tab is scrollable
            if max_s > 0.0 {
                let total_h = Self::content_height(self.tab);
                let track_h = VIEWPORT_H - 16.0;
                let thumb_h = (track_h * (VIEWPORT_H / total_h)).clamp(36.0, track_h);
                let thumb_y = vp_top + 8.0 + (track_h - thumb_h) * (scroll / max_s);
                if let Ok(sb) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.24,
                    },
                    None,
                ) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: ox + pw - 11.0,
                                top: thumb_y,
                                right: ox + pw - 7.0,
                                bottom: thumb_y + thumb_h,
                            },
                            radiusX: 2.0,
                            radiusY: 2.0,
                        },
                        &sb,
                    );
                }
            }

            // 9. Fixed footer buttons on Sistema tab
            if self.tab == SettingsTab::Sistema {
                for (r, lbl) in [
                    (Self::reset_btn_rect(), "Ripristina predefiniti"),
                    (Self::json_btn_rect(), "Apri config.json"),
                ] {
                    if let Ok(tb) = &track_b {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: r,
                                radiusX: 16.0,
                                radiusY: 16.0,
                            },
                            tb,
                        );
                    }
                    if let Ok(wb) = &white_b {
                        let lw: Vec<u16> = OsStr::new(lbl).encode_wide().collect();
                        rt.DrawText(
                            &lw,
                            &self.center_fmt,
                            &r,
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
    }
}

fn pick_file_dialog(owner: HWND) -> Option<String> {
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

fn set_autostart_enabled(enable: bool) {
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
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            win.on_mouse_wheel(delta);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
