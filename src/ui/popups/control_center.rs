use crate::system::audio_mixer::{
    list_audio_sessions, set_app_volume, toggle_app_mute, AppAudioSession,
};
use crate::core::config::{AccentColor, BackgroundStyle};
use crate::core::layered::{build_fluid_pill_geometry, trim_working_set, LayeredSurface};
use crate::system::net_bt::{
    list_bluetooth_devices, list_wifi_networks, query_airplane_mode, query_connected_ssid,
    query_ethernet_status, query_radio_states, set_radio_enabled, wifi_connect, wifi_disconnect,
    BtDevice, WifiNetwork,
};
use crate::system::windows_tracker::launch_app;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows::core::w;
use windows::Devices::Radios::RadioKind;
use windows::Win32::Foundation::{CloseHandle, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DCRenderTarget, ID2D1Factory, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, KillTimer, LoadCursorW, PostMessageW,
    RegisterClassW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CREATESTRUCTW, GWLP_USERDATA, HWND_TOPMOST, IDC_HAND, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOW,
    WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE,
    WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

pub const WM_TOP_ISLAND_CMD: u32 = WM_APP + 30;
pub const TOP_CMD_TOGGLE_CC: usize = 1;
pub const TOP_CMD_OPEN_SETTINGS: usize = 2;
pub const TOP_CMD_OPEN_LAUNCHER: usize = 3;
pub const TOP_CMD_VOL_UP: usize = 4;
pub const TOP_CMD_VOL_DOWN: usize = 5;
pub const TOP_CMD_TOGGLE_MUTE: usize = 6;
pub const TOP_CMD_TOGGLE_CALENDAR: usize = 7;
pub const TOP_CMD_TOGGLE_WEATHER: usize = 8;
pub const TOP_CMD_REFRESH_WEATHER: usize = 9;
pub const TOP_CMD_TOGGLE_TIMER: usize = 10;
pub const TOP_CMD_MEDIA_PREV: usize = 11;
pub const TOP_CMD_MEDIA_PLAY_PAUSE: usize = 12;
pub const TOP_CMD_MEDIA_NEXT: usize = 13;
pub const TOP_CMD_TOGGLE_NOTE: usize = 14;
pub const TOP_CMD_SET_WEATHER_CITY: usize = 15;
pub const TOP_CMD_GCAL_LINK: usize = 16;
pub const TOP_CMD_GCAL_REFRESH: usize = 17;
pub const TOP_CMD_GCAL_MUTATE: usize = 18;
pub const TOP_CMD_GCAL_OAUTH_LOGIN: usize = 19;

const TIMER_CC_FLUID: usize = 1;
const IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS: u32 = 0x0023_0498;
const IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS: u32 = 0x0023_049C;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const PANEL_W: i32 = 416;
const PANEL_H: i32 = 564;
const SHADOW_PAD: i32 = 20;

#[repr(C)]
struct DisplayBrightness {
    display_policy: u8,
    ac_brightness: u8,
    dc_brightness: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActiveSlider {
    Brightness,
    Volume,
    Mixer(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PowerMode {
    Efficiency,
    Balanced,
    Performance,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ControlPage {
    Main,
    Wifi,
    Bluetooth,
    Mixer,
}

pub struct ControlCenterWindow {
    pub hwnd: HWND,
    owner_hwnd: HWND,
    d2d_factory: ID2D1Factory,
    rt: ID2D1DCRenderTarget,
    title_fmt: IDWriteTextFormat,
    sub_fmt: IDWriteTextFormat,
    val_fmt: IDWriteTextFormat,
    center_fmt: IDWriteTextFormat,
    surface: Option<LayeredSurface>,

    accent: AccentColor,
    bg_style: BackgroundStyle,
    bg_style_end: Option<BackgroundStyle>,
    bg_opacity: f32,
    page: ControlPage,
    visible: bool,
    pos_x: i32,
    pos_y: i32,

    wifi_on: bool,
    bt_on: bool,
    ethernet_speed: Option<String>,
    airplane_on: bool,
    connected_ssid: Option<String>,
    wifi_networks: Vec<WifiNetwork>,
    bt_devices: Vec<BtDevice>,
    audio_sessions: Vec<AppAudioSession>,

    brightness: i32,
    volume: i32,
    muted: bool,
    battery_pct: i32,
    charging: bool,
    power_mode: PowerMode,

    active_slider: Option<ActiveSlider>,
    fluid_energy: f32,
    pop_scale: f32,
    pop_vel: f32,
    phase: f32,
    anim_running: bool,
}

impl ControlCenterWindow {
    pub fn new(
        hinstance: HINSTANCE,
        owner_hwnd: HWND,
        d2d_factory: ID2D1Factory,
        rt: ID2D1DCRenderTarget,
        dwrite: &IDWriteFactory,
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

        let title_fmt = make_fmt(14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let sub_fmt = make_fmt(12.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let val_fmt = make_fmt(13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_TRAILING)?;
        let center_fmt = make_fmt(12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;

        let mut cc = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            owner_hwnd,
            d2d_factory,
            rt,
            title_fmt,
            sub_fmt,
            val_fmt,
            center_fmt,
            surface: None,
            accent: AccentColor::Blue,
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            bg_opacity: 0.90,
            page: ControlPage::Main,
            visible: false,
            pos_x: 200,
            pos_y: 52,
            wifi_on: true,
            bt_on: false,
            ethernet_speed: None,
            airplane_on: false,
            connected_ssid: None,
            wifi_networks: Vec::new(),
            bt_devices: Vec::new(),
            audio_sessions: Vec::new(),
            brightness: 50,
            volume: 50,
            muted: false,
            battery_pct: 100,
            charging: false,
            power_mode: PowerMode::Balanced,
            active_slider: None,
            fluid_energy: 0.0,
            pop_scale: 1.0,
            pop_vel: 0.0,
            phase: 0.0,
            anim_running: false,
        });

        unsafe {
            let class_name = w!("PillDockControlCenterClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(cc_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *cc as *mut ControlCenterWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class_name,
                w!("Control Center"),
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
            cc.hwnd = hwnd;
        }

        Ok(cc)
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn toggle(
        &mut self,
        accent: AccentColor,
        bg_style: BackgroundStyle,
        bg_style_end: Option<BackgroundStyle>,
        bg_opacity: f32,
        anchor_x: i32,
        top_y: i32,
        monitor_rect: RECT,
    ) {
        if self.visible {
            self.hide();
        } else {
            self.open(
                accent,
                bg_style,
                bg_style_end,
                bg_opacity,
                anchor_x,
                top_y,
                monitor_rect,
            );
        }
    }

    pub fn open(
        &mut self,
        accent: AccentColor,
        bg_style: BackgroundStyle,
        bg_style_end: Option<BackgroundStyle>,
        bg_opacity: f32,
        anchor_x: i32,
        top_y: i32,
        monitor_rect: RECT,
    ) {
        self.accent = accent;
        self.bg_style = bg_style;
        self.bg_style_end = bg_style_end;
        self.bg_opacity = bg_opacity;
        self.page = ControlPage::Main;
        self.refresh_system_state();

        let win_w = PANEL_W + SHADOW_PAD * 2;
        self.pos_x = (anchor_x - win_w / 2).clamp(monitor_rect.left, monitor_rect.right - win_w);
        self.pos_y = top_y - SHADOW_PAD + 8;

        // Smooth Ferrofluid pop-in
        self.fluid_energy = 0.85;
        self.pop_scale = 0.86;
        self.pop_vel = 0.09;
        self.phase = 0.0;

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
            if !self.anim_running {
                self.anim_running = true;
                SetTimer(self.hwnd, TIMER_CC_FLUID, 16, None);
            }
        }
        self.visible = true;
    }

    pub fn hide(&mut self) {
        if self.anim_running {
            self.anim_running = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_CC_FLUID);
            }
        }
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.page = ControlPage::Main;
            self.active_slider = None;
            self.wifi_networks.clear();
            self.bt_devices.clear();
            self.audio_sessions.clear();
            self.surface = None;
            trim_working_set();
        }
    }

    fn refresh_system_state(&mut self) {
        let (w_on, b_on) = query_radio_states();
        self.wifi_on = w_on;
        self.bt_on = b_on;
        self.connected_ssid = if w_on { query_connected_ssid() } else { None };
        if let Some(b) = read_lcd_brightness() {
            self.brightness = b;
        }
        if let Some((v, m)) = read_master_volume() {
            self.volume = v;
            self.muted = m;
        }
        let (pct, chg) = read_battery_status();
        self.battery_pct = pct;
        self.charging = chg;
    }

    fn open_wifi_page(&mut self) {
        self.page = ControlPage::Wifi;
        let (w_on, _) = query_radio_states();
        self.wifi_on = w_on;
        self.ethernet_speed = query_ethernet_status();
        self.airplane_on = query_airplane_mode();
        if w_on {
            let (ssid, list) = list_wifi_networks();
            self.connected_ssid = ssid;
            self.wifi_networks = list;
        } else {
            self.connected_ssid = None;
            self.wifi_networks.clear();
        }
        self.render();
    }

    fn open_bt_page(&mut self) {
        self.page = ControlPage::Bluetooth;
        let (_, b_on) = query_radio_states();
        self.bt_on = b_on;
        if b_on {
            self.bt_devices = list_bluetooth_devices();
        } else {
            self.bt_devices.clear();
        }
        self.render();
    }

    fn open_mixer_page(&mut self) {
        self.page = ControlPage::Mixer;
        self.audio_sessions = list_audio_sessions();
        self.render();
    }

    fn tick_fluid(&mut self) {
        self.phase += 0.25;
        self.fluid_energy *= 0.86;
        let force = (1.0 - self.pop_scale) * 0.30;
        self.pop_vel = (self.pop_vel + force) * 0.66;
        self.pop_scale += self.pop_vel;

        if self.fluid_energy < 0.012
            && (self.pop_scale - 1.0).abs() < 0.004
            && self.pop_vel.abs() < 0.004
        {
            self.fluid_energy = 0.0;
            self.pop_scale = 1.0;
            self.pop_vel = 0.0;
            self.anim_running = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_CC_FLUID);
            }
        }
        self.render();
    }

    // Geometry helpers
    fn tile_rect(row: usize, col: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32 + 16.0;
        let oy = SHADOW_PAD as f32 + 16.0;
        let w = (PANEL_W as f32 - 32.0 - 10.0) * 0.5;
        let h = 58.0;
        let x = ox + (col as f32) * (w + 10.0);
        let y = oy + (row as f32) * (h + 10.0);
        D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }

    fn mini_tile_rect(col: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32 + 16.0;
        let oy = SHADOW_PAD as f32 + 152.0;
        let w = (PANEL_W as f32 - 32.0 - 30.0) * 0.25;
        let h = 52.0;
        let x = ox + (col as f32) * (w + 10.0);
        D2D_RECT_F {
            left: x,
            top: oy,
            right: x + w,
            bottom: oy + h,
        }
    }

    fn display_slider_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32 + 28.0;
        let oy = SHADOW_PAD as f32 + 248.0;
        D2D_RECT_F {
            left: ox,
            top: oy,
            right: SHADOW_PAD as f32 + PANEL_W as f32 - 28.0,
            bottom: oy + 26.0,
        }
    }

    fn sound_slider_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32 + 28.0;
        let oy = SHADOW_PAD as f32 + 332.0;
        D2D_RECT_F {
            left: ox,
            top: oy,
            right: SHADOW_PAD as f32 + PANEL_W as f32 - 28.0,
            bottom: oy + 26.0,
        }
    }

    fn mixer_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + PANEL_W as f32 - 102.0,
            top: oy + 365.0,
            right: ox + PANEL_W as f32 - 26.0,
            bottom: oy + 389.0,
        }
    }

    fn power_pill_rect(idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32 + 26.0;
        let oy = SHADOW_PAD as f32 + 478.0;
        let total = PANEL_W as f32 - 52.0;
        let w = (total - 16.0) / 3.0;
        let x = ox + (idx as f32) * (w + 8.0);
        D2D_RECT_F {
            left: x,
            top: oy,
            right: x + w,
            bottom: oy + 30.0,
        }
    }

    fn footer_win_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + 18.0,
            top: oy + 522.0,
            right: ox + 220.0,
            bottom: oy + 550.0,
        }
    }

    fn footer_gear_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + PANEL_W as f32 - 122.0,
            top: oy + 522.0,
            right: ox + PANEL_W as f32 - 16.0,
            bottom: oy + 550.0,
        }
    }

    fn in_rect(r: D2D_RECT_F, fx: f32, fy: f32) -> bool {
        fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom
    }

    fn mixer_card_rect(idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let y = oy + 66.0 + (idx as f32) * 72.0;
        D2D_RECT_F {
            left: ox + 16.0,
            top: y,
            right: ox + PANEL_W as f32 - 16.0,
            bottom: y + 64.0,
        }
    }

    fn mixer_slider_rect(idx: usize) -> D2D_RECT_F {
        let c = Self::mixer_card_rect(idx);
        D2D_RECT_F {
            left: c.left + 14.0,
            top: c.top + 36.0,
            right: c.right - 14.0,
            bottom: c.top + 54.0,
        }
    }

    fn mixer_mute_rect(idx: usize) -> D2D_RECT_F {
        let c = Self::mixer_card_rect(idx);
        D2D_RECT_F {
            left: c.right - 64.0,
            top: c.top + 7.0,
            right: c.right - 12.0,
            bottom: c.top + 29.0,
        }
    }

    fn apply_slider(&mut self, which: ActiveSlider, fx: f32) {
        let r = match which {
            ActiveSlider::Brightness => Self::display_slider_rect(),
            ActiveSlider::Volume => Self::sound_slider_rect(),
            ActiveSlider::Mixer(idx) => Self::mixer_slider_rect(idx),
        };
        let frac = ((fx - r.left) / (r.right - r.left)).clamp(0.0, 1.0);
        let pct = (frac * 100.0).round() as i32;
        match which {
            ActiveSlider::Brightness => {
                self.brightness = pct;
                set_lcd_brightness(pct as u8);
            }
            ActiveSlider::Volume => {
                self.volume = pct;
                self.muted = pct == 0;
                set_master_volume(frac, self.muted);
            }
            ActiveSlider::Mixer(idx) => {
                if let Some(sess) = self.audio_sessions.get_mut(idx) {
                    sess.volume = frac;
                    if frac > 0.01 {
                        sess.muted = false;
                    }
                    let pid = sess.pid;
                    set_app_volume(pid, frac);
                }
            }
        }
        self.render();
    }

    fn sub_back_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + 14.0,
            top: oy + 14.0,
            right: ox + 48.0,
            bottom: oy + 48.0,
        }
    }

    fn sub_toggle_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + PANEL_W as f32 - 64.0,
            top: oy + 19.0,
            right: ox + PANEL_W as f32 - 18.0,
            bottom: oy + 43.0,
        }
    }

    fn wifi_row_rect(&self, idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let has_conn = self.wifi_networks.first().map(|n| n.connected).unwrap_or(false);
        let (top, h) = if idx == 0 && has_conn {
            (oy + 114.0, 50.0)
        } else {
            let base = if has_conn { oy + 174.0 } else { oy + 116.0 };
            let rel = if has_conn { idx.saturating_sub(1) } else { idx };
            (base + (rel as f32) * 40.0, 36.0)
        };
        D2D_RECT_F {
            left: ox + 16.0,
            top,
            right: ox + PANEL_W as f32 - 16.0,
            bottom: top + h,
        }
    }

    fn wifi_hotspot_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + 16.0,
            top: oy + 394.0,
            right: ox + PANEL_W as f32 - 16.0,
            bottom: oy + 436.0,
        }
    }

    fn wifi_airplane_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + 16.0,
            top: oy + 440.0,
            right: ox + PANEL_W as f32 - 16.0,
            bottom: oy + 482.0,
        }
    }

    fn sub_row_rect(idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let y = oy + 68.0 + (idx as f32) * 58.0;
        D2D_RECT_F {
            left: ox + 16.0,
            top: y,
            right: ox + PANEL_W as f32 - 16.0,
            bottom: y + 50.0,
        }
    }

    #[allow(dead_code)]
    fn sub_row_btn_rect(idx: usize) -> D2D_RECT_F {
        let r = Self::sub_row_rect(idx);
        D2D_RECT_F {
            left: r.right - 104.0,
            top: r.top + 10.0,
            right: r.right - 10.0,
            bottom: r.bottom - 10.0,
        }
    }

    fn on_left_down(&mut self, x: i32, y: i32) {
        let fx = x as f32;
        let fy = y as f32;

        // Handle Wi-Fi / Bluetooth sub-page clicks first
        if self.page != ControlPage::Main {
            if Self::in_rect(Self::sub_back_rect(), fx, fy) {
                self.page = ControlPage::Main;
                self.render();
                return;
            }
            if Self::in_rect(Self::sub_toggle_rect(), fx, fy) {
                match self.page {
                    ControlPage::Wifi => {
                        let new_on = !self.wifi_on;
                        set_radio_enabled(RadioKind::WiFi, new_on);
                        self.open_wifi_page();
                    }
                    ControlPage::Bluetooth => {
                        let new_on = !self.bt_on;
                        set_radio_enabled(RadioKind::Bluetooth, new_on);
                        self.open_bt_page();
                    }
                    ControlPage::Mixer => {
                        self.open_mixer_page();
                    }
                    ControlPage::Main => {}
                }
                return;
            }
            if self.page == ControlPage::Mixer {
                for i in 0..self.audio_sessions.len().min(6) {
                    if Self::in_rect(Self::mixer_mute_rect(i), fx, fy) {
                        let new_m = !self.audio_sessions[i].muted;
                        self.audio_sessions[i].muted = new_m;
                        let pid = self.audio_sessions[i].pid;
                        toggle_app_mute(pid, new_m);
                        self.render();
                        return;
                    }
                    let sr = Self::mixer_slider_rect(i);
                    if fx >= sr.left - 6.0
                        && fx <= sr.right + 6.0
                        && fy >= sr.top - 6.0
                        && fy <= sr.bottom + 6.0
                    {
                        self.active_slider = Some(ActiveSlider::Mixer(i));
                        self.apply_slider(ActiveSlider::Mixer(i), fx);
                        unsafe {
                            SetCapture(self.hwnd);
                        }
                        return;
                    }
                }
            }
            if self.page == ControlPage::Wifi {
                if Self::in_rect(Self::wifi_hotspot_rect(), fx, fy) {
                    self.hide();
                    launch_app("ms-settings:network-mobilehotspot", "");
                    return;
                }
                if Self::in_rect(Self::wifi_airplane_rect(), fx, fy) {
                    self.hide();
                    launch_app("ms-settings:network-airplanemode", "");
                    return;
                }
                if self.wifi_on {
                    for i in 0..self.wifi_networks.len().min(6) {
                        if Self::in_rect(self.wifi_row_rect(i), fx, fy) {
                            let net = self.wifi_networks[i].clone();
                            if net.connected {
                                wifi_disconnect();
                                self.connected_ssid = None;
                                self.wifi_networks[i].connected = false;
                            } else {
                                wifi_connect(&net.ssid);
                                for n in &mut self.wifi_networks {
                                    n.connected = n.ssid == net.ssid;
                                }
                                self.connected_ssid = Some(net.ssid);
                            }
                            self.render();
                            return;
                        }
                    }
                }
            }
            // Footer link on sub-page
            if Self::in_rect(Self::footer_win_rect(), fx, fy) {
                let uri = match self.page {
                    ControlPage::Wifi => "ms-settings:network-wifi",
                    ControlPage::Bluetooth => "ms-settings:bluetooth",
                    ControlPage::Mixer => "ms-settings:apps-volume",
                    ControlPage::Main => "ms-settings:",
                };
                self.hide();
                launch_app(uri, "");
            }
            return;
        }

        // Sliders
        if Self::in_rect(Self::display_slider_rect(), fx, fy) {
            self.active_slider = Some(ActiveSlider::Brightness);
            self.apply_slider(ActiveSlider::Brightness, fx);
            unsafe {
                SetCapture(self.hwnd);
            }
            return;
        }
        if Self::in_rect(Self::sound_slider_rect(), fx, fy) {
            self.active_slider = Some(ActiveSlider::Volume);
            self.apply_slider(ActiveSlider::Volume, fx);
            unsafe {
                SetCapture(self.hwnd);
            }
            return;
        }

        // Wi-Fi & Bluetooth tiles -> open IN-PLACE sub-page (no Settings app!)
        if Self::in_rect(Self::tile_rect(0, 0), fx, fy) {
            self.open_wifi_page();
            return;
        }
        if Self::in_rect(Self::tile_rect(0, 1), fx, fy) {
            self.open_bt_page();
            return;
        }

        // Non disturbare & Luce notturna tiles
        for (r, c, uri) in [
            (1, 0, "ms-settings:notifications"),
            (1, 1, "ms-settings:nightlight"),
        ] {
            if Self::in_rect(Self::tile_rect(r, c), fx, fy) {
                self.hide();
                launch_app(uri, "");
                return;
            }
        }

        // 4 compact quick tiles
        let mini_actions = [
            (0, "DisplaySwitch.exe", ""),
            (1, "ms-settings:connecteddevices", ""),
            (2, "ms-settings:display", ""),
            (3, "ms-settings:easeofaccess", ""),
        ];
        for (c, exe, args) in mini_actions {
            if Self::in_rect(Self::mini_tile_rect(c), fx, fy) {
                self.hide();
                launch_app(exe, args);
                return;
            }
        }

        // Mixer button -> open IN-PLACE per-app Mixer page!
        if Self::in_rect(Self::mixer_btn_rect(), fx, fy) {
            self.open_mixer_page();
            return;
        }

        // Power plan buttons
        let modes = [
            (0, PowerMode::Efficiency, "a1841308-3541-4fab-bc81-f71556f20b4a"),
            (1, PowerMode::Balanced, "381b4222-f694-41f0-9685-ff5bb260df2e"),
            (2, PowerMode::Performance, "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"),
        ];
        for (idx, mode, guid) in modes {
            if Self::in_rect(Self::power_pill_rect(idx), fx, fy) {
                self.power_mode = mode;
                let _ = Command::new("powercfg")
                    .args(["/setactive", guid])
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn();
                self.render();
                return;
            }
        }

        // Footer buttons
        if Self::in_rect(Self::footer_win_rect(), fx, fy) {
            self.hide();
            launch_app("ms-settings:", "");
            return;
        }
        if Self::in_rect(Self::footer_gear_rect(), fx, fy) {
            self.hide();
            unsafe {
                let _ = PostMessageW(
                    self.owner_hwnd,
                    WM_TOP_ISLAND_CMD,
                    WPARAM(TOP_CMD_OPEN_SETTINGS),
                    LPARAM(0),
                );
            }
        }
    }

    fn on_mouse_move(&mut self, x: i32) {
        if let Some(s) = self.active_slider {
            self.apply_slider(s, x as f32);
        }
    }

    fn on_left_up(&mut self) {
        if self.active_slider.is_some() {
            self.active_slider = None;
            unsafe {
                let _ = ReleaseCapture();
            }
        }
    }

    fn render(&mut self) {
        let win_w = PANEL_W + SHADOW_PAD * 2;
        let win_h = PANEL_H + SHADOW_PAD * 2;
        if self.surface.is_none() {
            self.surface = LayeredSurface::new(win_w, win_h).ok();
        }
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = PANEL_W as f32;
        let ph = PANEL_H as f32;
        let radius = 22.0;

        let is_fluid = self.fluid_energy > 0.02 || (self.pop_scale - 1.0).abs() > 0.005;
        let fluid_geo = if is_fluid {
            unsafe {
                build_fluid_pill_geometry(
                    &self.d2d_factory,
                    ox,
                    oy,
                    pw,
                    ph,
                    radius,
                    self.pop_scale,
                    self.fluid_energy,
                    self.phase,
                )
            }
        } else {
            None
        };

        let Some(surf) = self.surface.as_mut() else {
            return;
        };
        surf.clear_transparent();
        if surf.bind(&self.rt).is_err() {
            return;
        }

        let (ar, ag, ab) = self.accent.rgb();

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
            for (spread, y_off, alpha) in [(8.0, 6.0, 0.14), (4.0, 3.5, 0.24), (1.5, 1.5, 0.30)] {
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

            // 2. Background gradient matching Top Island theme
            let (c_top, c_mid, c_bot, b_top, b_bot, liquid_sheen, is_horiz) = self
                .bg_style
                .resolved_gradient(self.bg_style_end, self.bg_opacity.max(0.84));
            let alpha_boost = if matches!(
                self.bg_style,
                BackgroundStyle::LiquidDark | BackgroundStyle::LiquidLight | BackgroundStyle::LiquidGlass
            ) {
                0.0
            } else {
                0.06
            };
            let bg_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: c_top[0],
                        g: c_top[1],
                        b: c_top[2],
                        a: (c_top[3] + alpha_boost).min(0.97),
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: D2D1_COLOR_F {
                        r: c_mid[0],
                        g: c_mid[1],
                        b: c_mid[2],
                        a: (c_mid[3] + alpha_boost).min(0.97),
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: c_bot[0],
                        g: c_bot[1],
                        b: c_bot[2],
                        a: (c_bot[3] + alpha_boost).min(0.98),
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
                    if let Some(fg) = &fluid_geo {
                        rt.FillGeometry(fg, &bg, None);
                    } else {
                        rt.FillRoundedRectangle(&panel_rr, &bg);
                    }
                }
            }

            // 2b. Luminous top-edge liquid glass reflection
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
                        position: 0.35,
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
                            y: oy + ph * 0.38,
                        },
                    };
                    if let Ok(sb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                        rt.FillRoundedRectangle(&panel_rr, &sb);
                    }
                }
            }

            // 3. Top-lit specular border matching Top Island theme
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
                    if let Some(fg) = &fluid_geo {
                        rt.DrawGeometry(fg, &bb, 1.25, None);
                    } else {
                        rt.DrawRoundedRectangle(&panel_rr, &bb, 1.1, None);
                    }
                }
            }

            let tile_bg = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.07,
                },
                None,
            );
            let tile_border = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.08,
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
            let circle_off = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.14,
                },
                None,
            );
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
                    r: 0.68,
                    g: 0.72,
                    b: 0.78,
                    a: 0.92,
                },
                None,
            );
            let dark_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.08,
                    g: 0.09,
                    b: 0.11,
                    a: 0.95,
                },
                None,
            );

            // Sub-page rendering (Wi-Fi or Bluetooth in-place pill view!)
            if self.page != ControlPage::Main {
                // Header: `←` back arrow + title + ON/OFF toggle switch
                let br = Self::sub_back_rect();
                let bcx = (br.left + br.right) * 0.5;
                let bcy = (br.top + br.bottom) * 0.5;
                if let Ok(wb) = &white_b {
                    rt.DrawLine(
                        D2D_POINT_2F { x: bcx - 7.0, y: bcy },
                        D2D_POINT_2F { x: bcx + 7.0, y: bcy },
                        wb,
                        1.8,
                        None,
                    );
                    rt.DrawLine(
                        D2D_POINT_2F { x: bcx - 7.0, y: bcy },
                        D2D_POINT_2F { x: bcx - 1.5, y: bcy - 5.5 },
                        wb,
                        1.8,
                        None,
                    );
                    rt.DrawLine(
                        D2D_POINT_2F { x: bcx - 7.0, y: bcy },
                        D2D_POINT_2F { x: bcx - 1.5, y: bcy + 5.5 },
                        wb,
                        1.8,
                        None,
                    );

                    let hdr = match self.page {
                        ControlPage::Wifi => "Wi-Fi",
                        ControlPage::Bluetooth => "Bluetooth",
                        ControlPage::Mixer => "Mixer Audio",
                        ControlPage::Main => "",
                    };
                    let hw: Vec<u16> = OsStr::new(hdr).encode_wide().collect();
                    rt.DrawText(
                        &hw,
                        &self.title_fmt,
                        &D2D_RECT_F {
                            left: ox + 54.0,
                            top: oy + 14.0,
                            right: ox + pw - 74.0,
                            bottom: oy + 48.0,
                        },
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                // Master ON/OFF pill switch (Wi-Fi / BT) OR Refresh button (Mixer)
                let tr = Self::sub_toggle_rect();
                if self.page == ControlPage::Mixer {
                    if let Ok(cb) = &circle_off {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: tr,
                                radiusX: 12.0,
                                radiusY: 12.0,
                            },
                            cb,
                        );
                    }
                    if let Ok(wb) = &white_b {
                        let rw: Vec<u16> = OsStr::new("↻").encode_wide().collect();
                        rt.DrawText(
                            &rw,
                            &self.center_fmt,
                            &tr,
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                } else {
                    let is_on = if self.page == ControlPage::Wifi {
                        self.wifi_on
                    } else {
                        self.bt_on
                    };
                    let th = tr.bottom - tr.top;
                    let trr = D2D1_ROUNDED_RECT {
                        rect: tr,
                        radiusX: th * 0.5,
                        radiusY: th * 0.5,
                    };
                    if is_on {
                        if let Ok(ab) = &accent_b {
                            rt.FillRoundedRectangle(&trr, ab);
                        }
                    } else if let Ok(cb) = &circle_off {
                        rt.FillRoundedRectangle(&trr, cb);
                    }
                    let kx = if is_on {
                        tr.right - th * 0.5
                    } else {
                        tr.left + th * 0.5
                    };
                    if let Ok(kb) = if is_on { &dark_b } else { &white_b } {
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F {
                                    x: kx,
                                    y: (tr.top + tr.bottom) * 0.5,
                                },
                                radiusX: th * 0.37,
                                radiusY: th * 0.37,
                            },
                            kb,
                        );
                    }
                }

                // Header hairline divider
                if let Ok(bd) = &tile_border {
                    rt.DrawLine(
                        D2D_POINT_2F { x: ox + 16.0, y: oy + 56.0 },
                        D2D_POINT_2F { x: ox + pw - 16.0, y: oy + 56.0 },
                        bd,
                        1.0,
                        None,
                    );
                }

                if self.page == ControlPage::Wifi {
                    // 1. Ethernet / Network cable row (matching reference photos 2 & 3)
                    let eth_r = D2D_RECT_F {
                        left: ox + 16.0,
                        top: oy + 64.0,
                        right: ox + pw - 16.0,
                        bottom: oy + 104.0,
                    };
                    let eth_conn = self.ethernet_speed.is_some();
                    if eth_conn {
                        if let Ok(tb) = &tile_bg {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: eth_r,
                                    radiusX: 12.0,
                                    radiusY: 12.0,
                                },
                                tb,
                            );
                        }
                    }
                    // Crisp vector monitor+cable icon
                    let ex = eth_r.left + 16.0;
                    let ey = (eth_r.top + eth_r.bottom) * 0.5;
                    if let Ok(eb) = if eth_conn { &accent_b } else { &muted_b } {
                        rt.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: ex - 7.0,
                                    top: ey - 6.0,
                                    right: ex + 5.0,
                                    bottom: ey + 3.0,
                                },
                                radiusX: 1.5,
                                radiusY: 1.5,
                            },
                            eb,
                            1.4,
                            None,
                        );
                        rt.DrawLine(
                            D2D_POINT_2F { x: ex - 1.0, y: ey + 3.0 },
                            D2D_POINT_2F { x: ex - 1.0, y: ey + 6.5 },
                            eb,
                            1.4,
                            None,
                        );
                        rt.DrawLine(
                            D2D_POINT_2F { x: ex - 4.5, y: ey + 6.5 },
                            D2D_POINT_2F { x: ex + 2.5, y: ey + 6.5 },
                            eb,
                            1.4,
                            None,
                        );
                        rt.DrawLine(
                            D2D_POINT_2F { x: ex + 8.0, y: ey - 5.0 },
                            D2D_POINT_2F { x: ex + 8.0, y: ey + 5.0 },
                            eb,
                            1.4,
                            None,
                        );
                    }
                    let eth_lbl = if let Some(spd) = &self.ethernet_speed {
                        format!("Cavo di rete · Connesso · {}", spd)
                    } else {
                        "Cavo di rete · Non connesso".to_string()
                    };
                    if let Ok(tb) = if eth_conn { &white_b } else { &muted_b } {
                        let ew: Vec<u16> = OsStr::new(&eth_lbl).encode_wide().collect();
                        rt.DrawText(
                            &ew,
                            &self.sub_fmt,
                            &D2D_RECT_F {
                                left: eth_r.left + 38.0,
                                top: eth_r.top,
                                right: eth_r.right - 12.0,
                                bottom: eth_r.bottom,
                            },
                            tb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    // 2. Connected Wi-Fi pill card + clean flat nearby networks list
                    if !self.wifi_on {
                        if let Ok(mb) = &muted_b {
                            let msg: Vec<u16> =
                                OsStr::new("Wi-Fi disattivato").encode_wide().collect();
                            rt.DrawText(
                                &msg,
                                &self.center_fmt,
                                &D2D_RECT_F {
                                    left: ox + 20.0,
                                    top: oy + 200.0,
                                    right: ox + pw - 20.0,
                                    bottom: oy + 240.0,
                                },
                                mb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    } else if self.wifi_networks.is_empty() {
                        if let Ok(mb) = &muted_b {
                            let msg: Vec<u16> =
                                OsStr::new("Nessuna rete trovata").encode_wide().collect();
                            rt.DrawText(
                                &msg,
                                &self.center_fmt,
                                &D2D_RECT_F {
                                    left: ox + 20.0,
                                    top: oy + 200.0,
                                    right: ox + pw - 20.0,
                                    bottom: oy + 240.0,
                                },
                                mb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    } else {
                        let has_conn = self
                            .wifi_networks
                            .first()
                            .map(|n| n.connected)
                            .unwrap_or(false);
                        for (i, net) in self.wifi_networks.iter().take(6).enumerate() {
                            let rr_rect = {
                                let (top, h) = if i == 0 && has_conn {
                                    (oy + 114.0, 50.0)
                                } else {
                                    let base = if has_conn { oy + 174.0 } else { oy + 116.0 };
                                    let rel = if has_conn { i.saturating_sub(1) } else { i };
                                    (base + (rel as f32) * 40.0, 36.0)
                                };
                                D2D_RECT_F {
                                    left: ox + 16.0,
                                    top,
                                    right: ox + pw - 16.0,
                                    bottom: top + h,
                                }
                            };

                            if net.connected {
                                let rr = D2D1_ROUNDED_RECT {
                                    rect: rr_rect,
                                    radiusX: 16.0,
                                    radiusY: 16.0,
                                };
                                if let Ok(tb) = &tile_bg {
                                    rt.FillRoundedRectangle(&rr, tb);
                                }
                                if let Ok(bd) = &tile_border {
                                    rt.DrawRoundedRectangle(&rr, bd, 1.1, None);
                                }
                            }

                            // Wi-Fi arcs icon
                            let ix = rr_rect.left + 16.0;
                            let iy = (rr_rect.top + rr_rect.bottom) * 0.5;
                            if let Ok(ib) = if net.connected { &accent_b } else { &white_b } {
                                rt.FillEllipse(
                                    &D2D1_ELLIPSE {
                                        point: D2D_POINT_2F { x: ix, y: iy + 4.5 },
                                        radiusX: 1.7,
                                        radiusY: 1.7,
                                    },
                                    ib,
                                );
                                for (dx, dy) in [(3.8, 1.0), (6.6, -2.5)] {
                                    rt.DrawLine(
                                        D2D_POINT_2F { x: ix - dx, y: iy + dy },
                                        D2D_POINT_2F { x: ix, y: iy + dy - 2.2 },
                                        ib,
                                        1.5,
                                        None,
                                    );
                                    rt.DrawLine(
                                        D2D_POINT_2F { x: ix, y: iy + dy - 2.2 },
                                        D2D_POINT_2F { x: ix + dx, y: iy + dy },
                                        ib,
                                        1.5,
                                        None,
                                    );
                                }
                            }

                            // SSID name
                            let text_r = if net.connected {
                                rr_rect.right - 114.0
                            } else {
                                rr_rect.right - 16.0
                            };
                            if let Ok(wb) = &white_b {
                                let sw: Vec<u16> = OsStr::new(&net.ssid).encode_wide().collect();
                                rt.DrawText(
                                    &sw,
                                    if net.connected {
                                        &self.title_fmt
                                    } else {
                                        &self.sub_fmt
                                    },
                                    &D2D_RECT_F {
                                        left: rr_rect.left + 38.0,
                                        top: rr_rect.top,
                                        right: text_r,
                                        bottom: rr_rect.bottom,
                                    },
                                    wb,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }

                            // Only the connected network gets the sleek `Disconnetti` pill button!
                            if net.connected {
                                let btn_r = D2D_RECT_F {
                                    left: rr_rect.right - 104.0,
                                    top: rr_rect.top + 9.0,
                                    right: rr_rect.right - 10.0,
                                    bottom: rr_rect.bottom - 9.0,
                                };
                                if let Ok(cb) = &circle_off {
                                    rt.FillRoundedRectangle(
                                        &D2D1_ROUNDED_RECT {
                                            rect: btn_r,
                                            radiusX: 16.0,
                                            radiusY: 16.0,
                                        },
                                        cb,
                                    );
                                }
                                if let Ok(wb) = &white_b {
                                    let lw: Vec<u16> =
                                        OsStr::new("Disconnetti").encode_wide().collect();
                                    rt.DrawText(
                                        &lw,
                                        &self.center_fmt,
                                        &btn_r,
                                        wb,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                }
                            }
                        }
                    }

                    // 3. Bottom quick toggles: Hotspot mobile + Modalità aereo
                    if let Ok(bd) = &tile_border {
                        rt.DrawLine(
                            D2D_POINT_2F { x: ox + 16.0, y: oy + 386.0 },
                            D2D_POINT_2F { x: ox + pw - 16.0, y: oy + 386.0 },
                            bd,
                            1.0,
                            None,
                        );
                    }
                    let draw_mini_switch = |r: D2D_RECT_F, on: bool| {
                        let sw_r = D2D_RECT_F {
                            left: r.right - 44.0,
                            top: (r.top + r.bottom) * 0.5 - 11.0,
                            right: r.right - 4.0,
                            bottom: (r.top + r.bottom) * 0.5 + 11.0,
                        };
                        let sh = sw_r.bottom - sw_r.top;
                        let srr = D2D1_ROUNDED_RECT {
                            rect: sw_r,
                            radiusX: sh * 0.5,
                            radiusY: sh * 0.5,
                        };
                        if on {
                            if let Ok(ab) = &accent_b {
                                rt.FillRoundedRectangle(&srr, ab);
                            }
                        } else if let Ok(cb) = &circle_off {
                            rt.FillRoundedRectangle(&srr, cb);
                        }
                        let kx = if on {
                            sw_r.right - sh * 0.5
                        } else {
                            sw_r.left + sh * 0.5
                        };
                        if let Ok(kb) = if on { &dark_b } else { &white_b } {
                            rt.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: D2D_POINT_2F {
                                        x: kx,
                                        y: (sw_r.top + sw_r.bottom) * 0.5,
                                    },
                                    radiusX: sh * 0.36,
                                    radiusY: sh * 0.36,
                                },
                                kb,
                            );
                        }
                    };

                    // Hotspot mobile row
                    let hs_r = Self::wifi_hotspot_rect();
                    if let Ok(wb) = &white_b {
                        let hx = hs_r.left + 16.0;
                        let hy = (hs_r.top + hs_r.bottom) * 0.5;
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F { x: hx, y: hy - 1.0 },
                                radiusX: 1.8,
                                radiusY: 1.8,
                            },
                            wb,
                        );
                        rt.DrawLine(
                            D2D_POINT_2F { x: hx, y: hy + 1.0 },
                            D2D_POINT_2F { x: hx, y: hy + 7.0 },
                            wb,
                            1.5,
                            None,
                        );
                        for dx in [-4.5_f32, 4.5] {
                            rt.DrawLine(
                                D2D_POINT_2F { x: hx + dx, y: hy - 5.0 },
                                D2D_POINT_2F { x: hx + dx, y: hy + 2.0 },
                                wb,
                                1.4,
                                None,
                            );
                        }
                        let lw: Vec<u16> = OsStr::new("Hotspot mobile").encode_wide().collect();
                        rt.DrawText(
                            &lw,
                            &self.sub_fmt,
                            &D2D_RECT_F {
                                left: hs_r.left + 38.0,
                                top: hs_r.top,
                                right: hs_r.right - 54.0,
                                bottom: hs_r.bottom,
                            },
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    draw_mini_switch(hs_r, false);

                    // Modalità aereo row
                    let ap_r = Self::wifi_airplane_rect();
                    if let Ok(wb) = &white_b {
                        let ax = ap_r.left + 16.0;
                        let ay = (ap_r.top + ap_r.bottom) * 0.5;
                        rt.DrawLine(
                            D2D_POINT_2F { x: ax - 6.5, y: ay },
                            D2D_POINT_2F { x: ax + 6.5, y: ay },
                            wb,
                            1.7,
                            None,
                        );
                        rt.DrawLine(
                            D2D_POINT_2F { x: ax - 1.0, y: ay - 6.5 },
                            D2D_POINT_2F { x: ax + 2.0, y: ay },
                            wb,
                            1.6,
                            None,
                        );
                        rt.DrawLine(
                            D2D_POINT_2F { x: ax - 1.0, y: ay + 6.5 },
                            D2D_POINT_2F { x: ax + 2.0, y: ay },
                            wb,
                            1.6,
                            None,
                        );
                        rt.DrawLine(
                            D2D_POINT_2F { x: ax - 6.0, y: ay - 3.0 },
                            D2D_POINT_2F { x: ax - 4.0, y: ay },
                            wb,
                            1.4,
                            None,
                        );
                        rt.DrawLine(
                            D2D_POINT_2F { x: ax - 6.0, y: ay + 3.0 },
                            D2D_POINT_2F { x: ax - 4.0, y: ay },
                            wb,
                            1.4,
                            None,
                        );
                        let lw: Vec<u16> = OsStr::new("Modalità aereo").encode_wide().collect();
                        rt.DrawText(
                            &lw,
                            &self.sub_fmt,
                            &D2D_RECT_F {
                                left: ap_r.left + 38.0,
                                top: ap_r.top,
                                right: ap_r.right - 54.0,
                                bottom: ap_r.bottom,
                            },
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    draw_mini_switch(ap_r, self.airplane_on);
                } else if self.page == ControlPage::Bluetooth {
                    // Bluetooth sub-page
                    if !self.bt_on {
                        if let Ok(mb) = &muted_b {
                            let msg: Vec<u16> =
                                OsStr::new("Bluetooth disattivato").encode_wide().collect();
                            rt.DrawText(
                                &msg,
                                &self.center_fmt,
                                &D2D_RECT_F {
                                    left: ox + 20.0,
                                    top: oy + 140.0,
                                    right: ox + pw - 20.0,
                                    bottom: oy + 180.0,
                                },
                                mb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    } else if self.bt_devices.is_empty() {
                        if let Ok(mb) = &muted_b {
                            let msg: Vec<u16> =
                                OsStr::new("Nessun dispositivo abbinato").encode_wide().collect();
                            rt.DrawText(
                                &msg,
                                &self.center_fmt,
                                &D2D_RECT_F {
                                    left: ox + 20.0,
                                    top: oy + 140.0,
                                    right: ox + pw - 20.0,
                                    bottom: oy + 180.0,
                                },
                                mb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    } else {
                        for (i, dev) in self.bt_devices.iter().enumerate() {
                            let rr_rect = Self::sub_row_rect(i);
                            let rr = D2D1_ROUNDED_RECT {
                                rect: rr_rect,
                                radiusX: 14.0,
                                radiusY: 14.0,
                            };
                            if let Ok(tb) = &tile_bg {
                                rt.FillRoundedRectangle(&rr, tb);
                            }
                            if dev.connected {
                                if let Ok(ab) = &accent_b {
                                    rt.DrawRoundedRectangle(&rr, ab, 1.1, None);
                                }
                            } else if let Ok(bd) = &tile_border {
                                rt.DrawRoundedRectangle(&rr, bd, 1.0, None);
                            }

                            if let Ok(wb) = &white_b {
                                let dw: Vec<u16> = OsStr::new(&dev.name).encode_wide().collect();
                                rt.DrawText(
                                    &dw,
                                    &self.title_fmt,
                                    &D2D_RECT_F {
                                        left: rr_rect.left + 16.0,
                                        top: rr_rect.top,
                                        right: rr_rect.right - 104.0,
                                        bottom: rr_rect.bottom,
                                    },
                                    wb,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                            let st_lbl = if dev.connected { "Connesso" } else { "Abbinato" };
                            if let Ok(sb) = if dev.connected { &accent_b } else { &muted_b } {
                                let sw: Vec<u16> = OsStr::new(st_lbl).encode_wide().collect();
                                rt.DrawText(
                                    &sw,
                                    &self.val_fmt,
                                    &D2D_RECT_F {
                                        left: rr_rect.right - 104.0,
                                        top: rr_rect.top,
                                        right: rr_rect.right - 14.0,
                                        bottom: rr_rect.bottom,
                                    },
                                    sb,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                        }
                    }
                } else if self.page == ControlPage::Mixer {
                    if self.audio_sessions.is_empty() {
                        if let Ok(mb) = &muted_b {
                            let msg: Vec<u16> = OsStr::new("Nessuna app sta riproducendo audio")
                                .encode_wide()
                                .collect();
                            rt.DrawText(
                                &msg,
                                &self.center_fmt,
                                &D2D_RECT_F {
                                    left: ox + 20.0,
                                    top: oy + 180.0,
                                    right: ox + pw - 20.0,
                                    bottom: oy + 220.0,
                                },
                                mb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    } else {
                        for (i, sess) in self.audio_sessions.iter().take(6).enumerate() {
                            let cr = Self::mixer_card_rect(i);
                            let crr = D2D1_ROUNDED_RECT {
                                rect: cr,
                                radiusX: 14.0,
                                radiusY: 14.0,
                            };
                            if let Ok(tb) = &tile_bg {
                                rt.FillRoundedRectangle(&crr, tb);
                            }
                            if let Ok(bd) = &tile_border {
                                rt.DrawRoundedRectangle(&crr, bd, 1.0, None);
                            }
                            if let Ok(wb) = &white_b {
                                let nw: Vec<u16> = OsStr::new(&sess.name).encode_wide().collect();
                                rt.DrawText(
                                    &nw,
                                    &self.title_fmt,
                                    &D2D_RECT_F {
                                        left: cr.left + 14.0,
                                        top: cr.top + 6.0,
                                        right: cr.right - 114.0,
                                        bottom: cr.top + 30.0,
                                    },
                                    wb,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                            let pct_str = if sess.muted {
                                "0%".to_string()
                            } else {
                                format!("{}%", (sess.volume * 100.0).round() as i32)
                            };
                            if let Ok(mb) = &muted_b {
                                let pw_vec: Vec<u16> = OsStr::new(&pct_str).encode_wide().collect();
                                rt.DrawText(
                                    &pw_vec,
                                    &self.val_fmt,
                                    &D2D_RECT_F {
                                        left: cr.right - 112.0,
                                        top: cr.top + 6.0,
                                        right: cr.right - 68.0,
                                        bottom: cr.top + 30.0,
                                    },
                                    mb,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                            // Mute button
                            let mr = Self::mixer_mute_rect(i);
                            let mrr = D2D1_ROUNDED_RECT {
                                rect: mr,
                                radiusX: 10.0,
                                radiusY: 10.0,
                            };
                            if sess.muted {
                                if let Ok(ab) = &accent_b {
                                    rt.FillRoundedRectangle(&mrr, ab);
                                }
                            } else if let Ok(cb) = &circle_off {
                                rt.FillRoundedRectangle(&mrr, cb);
                            }
                            if let Ok(tb) = if sess.muted { &dark_b } else { &white_b } {
                                let ml: Vec<u16> =
                                    OsStr::new(if sess.muted { "Muto" } else { "Mute" })
                                        .encode_wide()
                                        .collect();
                                rt.DrawText(
                                    &ml,
                                    &self.center_fmt,
                                    &mr,
                                    tb,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                            // Per-app volume slider
                            let sr = Self::mixer_slider_rect(i);
                            let sh = sr.bottom - sr.top;
                            if let Ok(cb) = &circle_off {
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: sr,
                                        radiusX: sh * 0.5,
                                        radiusY: sh * 0.5,
                                    },
                                    cb,
                                );
                            }
                            let eff_v = if sess.muted { 0.0 } else { sess.volume };
                            let fw = ((sr.right - sr.left) * eff_v).max(sh);
                            if eff_v > 0.01 {
                                if let Ok(fb) = &white_b {
                                    rt.FillRoundedRectangle(
                                        &D2D1_ROUNDED_RECT {
                                            rect: D2D_RECT_F {
                                                left: sr.left,
                                                top: sr.top,
                                                right: (sr.left + fw).min(sr.right),
                                                bottom: sr.bottom,
                                            },
                                            radiusX: sh * 0.5,
                                            radiusY: sh * 0.5,
                                        },
                                        fb,
                                    );
                                }
                            }
                        }
                    }
                }

                // Sub-page footer link
                if let Ok(mb) = &muted_b {
                    let flbl = match self.page {
                        ControlPage::Wifi => "Altre impostazioni Wi-Fi",
                        ControlPage::Bluetooth => "Aggiungi dispositivo Bluetooth",
                        ControlPage::Mixer => "Mixer avanzato di Windows",
                        ControlPage::Main => "",
                    };
                    let fw: Vec<u16> = OsStr::new(flbl).encode_wide().collect();
                    rt.DrawText(
                        &fw,
                        &self.sub_fmt,
                        &Self::footer_win_rect(),
                        mb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                let _ = rt.EndDraw(None, None);
                surf.present(self.hwnd, self.pos_x, self.pos_y);
                return;
            }

            // 4. Top 4 tiles (Wi-Fi with real SSID, Bluetooth with real On/Off, Non disturbare, Luce notturna)
            let wifi_title = self
                .connected_ssid
                .as_deref()
                .unwrap_or("Wi-Fi");
            let wifi_sub = if !self.wifi_on {
                "Disattivo"
            } else if self.connected_ssid.is_some() {
                "Connesso"
            } else {
                "Attivo"
            };
            let bt_sub = if self.bt_on { "Attivo" } else { "Disattivo" };
            let tiles = [
                (0, 0, wifi_title, wifi_sub, self.wifi_on),
                (0, 1, "Bluetooth", bt_sub, self.bt_on),
                (1, 0, "Non disturbare", "Impostazioni", false),
                (1, 1, "Luce notturna", "Configura", false),
            ];
            for (r, c, title, sub, active) in tiles {
                let rect = Self::tile_rect(r, c);
                let rr = D2D1_ROUNDED_RECT {
                    rect,
                    radiusX: 14.0,
                    radiusY: 14.0,
                };
                if let Ok(tb) = &tile_bg {
                    rt.FillRoundedRectangle(&rr, tb);
                }
                if let Ok(bd) = &tile_border {
                    rt.DrawRoundedRectangle(&rr, bd, 1.0, None);
                }

                // Circle icon badge
                let cx = rect.left + 29.0;
                let cy = (rect.top + rect.bottom) * 0.5;
                let c_brush = if active {
                    accent_b.as_ref().ok()
                } else {
                    circle_off.as_ref().ok()
                };
                if let Some(cb) = c_brush {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: cx, y: cy },
                            radiusX: 17.0,
                            radiusY: 17.0,
                        },
                        cb,
                    );
                }
                // Crisp custom Direct2D vector icon inside circle
                if let Ok(gb) = if active { &dark_b } else { &white_b } {
                    match (r, c) {
                        (0, 0) => {
                            // Wi-Fi dot + 2 signal chevrons
                            rt.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: D2D_POINT_2F { x: cx, y: cy + 5.5 },
                                    radiusX: 2.0,
                                    radiusY: 2.0,
                                },
                                gb,
                            );
                            for (dx, dy) in [(4.2, 1.5), (7.5, -2.5)] {
                                rt.DrawLine(
                                    D2D_POINT_2F { x: cx - dx, y: cy + dy },
                                    D2D_POINT_2F { x: cx, y: cy + dy - 2.6 },
                                    gb,
                                    1.7,
                                    None,
                                );
                                rt.DrawLine(
                                    D2D_POINT_2F { x: cx, y: cy + dy - 2.6 },
                                    D2D_POINT_2F { x: cx + dx, y: cy + dy },
                                    gb,
                                    1.7,
                                    None,
                                );
                            }
                        }
                        (0, 1) => {
                            // Bluetooth rune
                            rt.DrawLine(
                                D2D_POINT_2F { x: cx, y: cy - 7.0 },
                                D2D_POINT_2F { x: cx, y: cy + 7.0 },
                                gb,
                                1.6,
                                None,
                            );
                            rt.DrawLine(
                                D2D_POINT_2F { x: cx, y: cy - 7.0 },
                                D2D_POINT_2F { x: cx + 4.8, y: cy - 3.2 },
                                gb,
                                1.6,
                                None,
                            );
                            rt.DrawLine(
                                D2D_POINT_2F { x: cx + 4.8, y: cy - 3.2 },
                                D2D_POINT_2F { x: cx - 4.2, y: cy + 3.2 },
                                gb,
                                1.6,
                                None,
                            );
                            rt.DrawLine(
                                D2D_POINT_2F { x: cx - 4.2, y: cy - 3.2 },
                                D2D_POINT_2F { x: cx + 4.8, y: cy + 3.2 },
                                gb,
                                1.6,
                                None,
                            );
                            rt.DrawLine(
                                D2D_POINT_2F { x: cx + 4.8, y: cy + 3.2 },
                                D2D_POINT_2F { x: cx, y: cy + 7.0 },
                                gb,
                                1.6,
                                None,
                            );
                        }
                        (1, 0) => {
                            // Crescent moon
                            let sw: Vec<u16> = OsStr::new("☾").encode_wide().collect();
                            rt.DrawText(
                                &sw,
                                &self.center_fmt,
                                &D2D_RECT_F {
                                    left: cx - 14.0,
                                    top: cy - 14.0,
                                    right: cx + 14.0,
                                    bottom: cy + 14.0,
                                },
                                gb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        _ => {
                            // Sun icon for Night Light
                            rt.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: D2D_POINT_2F { x: cx, y: cy },
                                    radiusX: 3.4,
                                    radiusY: 3.4,
                                },
                                gb,
                            );
                            for k in 0..8 {
                                let ang = (k as f32) * std::f32::consts::FRAC_PI_4;
                                let (cs, sn) = (ang.cos(), ang.sin());
                                rt.DrawLine(
                                    D2D_POINT_2F {
                                        x: cx + cs * 5.2,
                                        y: cy + sn * 5.2,
                                    },
                                    D2D_POINT_2F {
                                        x: cx + cs * 7.6,
                                        y: cy + sn * 7.6,
                                    },
                                    gb,
                                    1.4,
                                    None,
                                );
                            }
                        }
                    }
                }

                if let Ok(wb) = &white_b {
                    let tw: Vec<u16> = OsStr::new(title).encode_wide().collect();
                    rt.DrawText(
                        &tw,
                        &self.title_fmt,
                        &D2D_RECT_F {
                            left: rect.left + 54.0,
                            top: rect.top + 10.0,
                            right: rect.right - 10.0,
                            bottom: rect.top + 30.0,
                        },
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                if let Ok(mb) = &muted_b {
                    let sw: Vec<u16> = OsStr::new(sub).encode_wide().collect();
                    rt.DrawText(
                        &sw,
                        &self.sub_fmt,
                        &D2D_RECT_F {
                            left: rect.left + 54.0,
                            top: rect.top + 30.0,
                            right: rect.right - 10.0,
                            bottom: rect.bottom - 8.0,
                        },
                        mb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            // 5. Row of 4 compact quick tiles
            for (c, label) in [(0, "Proietta"), (1, "Trasmetti"), (2, "Schermo"), (3, "Access.")] {
                let rect = Self::mini_tile_rect(c);
                let rr = D2D1_ROUNDED_RECT {
                    rect,
                    radiusX: 12.0,
                    radiusY: 12.0,
                };
                if let Ok(tb) = &tile_bg {
                    rt.FillRoundedRectangle(&rr, tb);
                }
                if let Ok(bd) = &tile_border {
                    rt.DrawRoundedRectangle(&rr, bd, 1.0, None);
                }
                if let Ok(wb) = &white_b {
                    let lw: Vec<u16> = OsStr::new(label).encode_wide().collect();
                    rt.DrawText(
                        &lw,
                        &self.center_fmt,
                        &rect,
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            // 6. Display (Brightness) Card
            let disp_card = D2D_RECT_F {
                left: ox + 16.0,
                top: oy + 214.0,
                right: ox + pw - 16.0,
                bottom: oy + 286.0,
            };
            if let Ok(tb) = &tile_bg {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: disp_card,
                        radiusX: 16.0,
                        radiusY: 16.0,
                    },
                    tb,
                );
            }
            if let Ok(wb) = &white_b {
                let dw: Vec<u16> = OsStr::new("Display").encode_wide().collect();
                rt.DrawText(
                    &dw,
                    &self.title_fmt,
                    &D2D_RECT_F {
                        left: disp_card.left + 14.0,
                        top: disp_card.top + 8.0,
                        right: disp_card.right - 70.0,
                        bottom: disp_card.top + 28.0,
                    },
                    wb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            if let Ok(mb) = &muted_b {
                let pv: Vec<u16> = OsStr::new(&format!("{}%", self.brightness))
                    .encode_wide()
                    .collect();
                rt.DrawText(
                    &pv,
                    &self.val_fmt,
                    &D2D_RECT_F {
                        left: disp_card.right - 74.0,
                        top: disp_card.top + 8.0,
                        right: disp_card.right - 14.0,
                        bottom: disp_card.top + 28.0,
                    },
                    mb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            draw_mac_slider(
                rt,
                Self::display_slider_rect(),
                self.brightness as f32 / 100.0,
                &circle_off,
                &white_b,
            );

            // 7. Sound (Volume) Card + Mixer pill
            let snd_card = D2D_RECT_F {
                left: ox + 16.0,
                top: oy + 296.0,
                right: ox + pw - 16.0,
                bottom: oy + 398.0,
            };
            if let Ok(tb) = &tile_bg {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: snd_card,
                        radiusX: 16.0,
                        radiusY: 16.0,
                    },
                    tb,
                );
            }
            if let Ok(wb) = &white_b {
                let sw: Vec<u16> = OsStr::new("Sound").encode_wide().collect();
                rt.DrawText(
                    &sw,
                    &self.title_fmt,
                    &D2D_RECT_F {
                        left: snd_card.left + 14.0,
                        top: snd_card.top + 8.0,
                        right: snd_card.right - 70.0,
                        bottom: snd_card.top + 28.0,
                    },
                    wb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            if let Ok(mb) = &muted_b {
                let label = if self.muted {
                    "Muto".to_string()
                } else {
                    format!("{}%", self.volume)
                };
                let pv: Vec<u16> = OsStr::new(&label).encode_wide().collect();
                rt.DrawText(
                    &pv,
                    &self.val_fmt,
                    &D2D_RECT_F {
                        left: snd_card.right - 74.0,
                        top: snd_card.top + 8.0,
                        right: snd_card.right - 14.0,
                        bottom: snd_card.top + 28.0,
                    },
                    mb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                let out_lbl: Vec<u16> = OsStr::new("Audio di sistema").encode_wide().collect();
                rt.DrawText(
                    &out_lbl,
                    &self.sub_fmt,
                    &D2D_RECT_F {
                        left: snd_card.left + 14.0,
                        top: oy + 365.0,
                        right: ox + pw - 110.0,
                        bottom: oy + 389.0,
                    },
                    mb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            draw_mac_slider(
                rt,
                Self::sound_slider_rect(),
                if self.muted {
                    0.0
                } else {
                    self.volume as f32 / 100.0
                },
                &circle_off,
                &white_b,
            );
            let mix_r = Self::mixer_btn_rect();
            if let Ok(cb) = &circle_off {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: mix_r,
                        radiusX: 12.0,
                        radiusY: 12.0,
                    },
                    cb,
                );
            }
            if let Ok(wb) = &white_b {
                let mw: Vec<u16> = OsStr::new("Mixer").encode_wide().collect();
                rt.DrawText(
                    &mw,
                    &self.center_fmt,
                    &mix_r,
                    wb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            // 8. Battery & Power Card
            let bat_card = D2D_RECT_F {
                left: ox + 16.0,
                top: oy + 408.0,
                right: ox + pw - 16.0,
                bottom: oy + 516.0,
            };
            if let Ok(tb) = &tile_bg {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: bat_card,
                        radiusX: 16.0,
                        radiusY: 16.0,
                    },
                    tb,
                );
            }
            // Battery status top row + vector battery icon inside circle
            let bcx = bat_card.left + 29.0;
            let bcy = bat_card.top + 32.0;
            if let Ok(ab) = &accent_b {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: bcx, y: bcy },
                        radiusX: 16.0,
                        radiusY: 16.0,
                    },
                    ab,
                );
            }
            if let Ok(db) = &dark_b {
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: bcx - 7.5,
                            top: bcy - 4.5,
                            right: bcx + 6.5,
                            bottom: bcy + 4.5,
                        },
                        radiusX: 2.0,
                        radiusY: 2.0,
                    },
                    db,
                    1.5,
                    None,
                );
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: bcx + 7.2,
                        top: bcy - 2.0,
                        right: bcx + 9.0,
                        bottom: bcy + 2.0,
                    },
                    db,
                );
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: bcx - 5.5,
                            top: bcy - 2.5,
                            right: bcx - 5.5 + (10.0 * self.battery_pct as f32 / 100.0).max(2.0),
                            bottom: bcy + 2.5,
                        },
                        radiusX: 1.0,
                        radiusY: 1.0,
                    },
                    db,
                );
            }
            if let Ok(wb) = &white_b {
                let bw: Vec<u16> = OsStr::new(&format!("{}%", self.battery_pct))
                    .encode_wide()
                    .collect();
                rt.DrawText(
                    &bw,
                    &self.title_fmt,
                    &D2D_RECT_F {
                        left: bat_card.left + 54.0,
                        top: bat_card.top + 12.0,
                        right: bat_card.right - 14.0,
                        bottom: bat_card.top + 32.0,
                    },
                    wb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            if let Ok(mb) = &muted_b {
                let st = if self.charging {
                    "In carica"
                } else {
                    "A batteria"
                };
                let sw: Vec<u16> = OsStr::new(st).encode_wide().collect();
                rt.DrawText(
                    &sw,
                    &self.sub_fmt,
                    &D2D_RECT_F {
                        left: bat_card.left + 54.0,
                        top: bat_card.top + 32.0,
                        right: bat_card.right - 14.0,
                        bottom: bat_card.top + 50.0,
                    },
                    mb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            // Power Plan 3 pills
            for (idx, mode, label) in [
                (0, PowerMode::Efficiency, "Efficiency"),
                (1, PowerMode::Balanced, "Balanced"),
                (2, PowerMode::Performance, "Performance"),
            ] {
                let pr = Self::power_pill_rect(idx);
                let rr = D2D1_ROUNDED_RECT {
                    rect: pr,
                    radiusX: 15.0,
                    radiusY: 15.0,
                };
                let active = self.power_mode == mode;
                if active {
                    if let Ok(ab) = &accent_b {
                        rt.FillRoundedRectangle(&rr, ab);
                    }
                } else if let Ok(cb) = &circle_off {
                    rt.FillRoundedRectangle(&rr, cb);
                }
                if let Ok(tb) = if active { &dark_b } else { &white_b } {
                    let lw: Vec<u16> = OsStr::new(label).encode_wide().collect();
                    rt.DrawText(
                        &lw,
                        &self.center_fmt,
                        &pr,
                        tb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            // 9. Footer
            if let Ok(mb) = &muted_b {
                let fw: Vec<u16> = OsStr::new("Impostazioni Windows").encode_wide().collect();
                rt.DrawText(
                    &fw,
                    &self.sub_fmt,
                    &Self::footer_win_rect(),
                    mb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            let gr = Self::footer_gear_rect();
            if let Ok(cb) = &circle_off {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: gr,
                        radiusX: 12.0,
                        radiusY: 12.0,
                    },
                    cb,
                );
            }
            if let Ok(wb) = &white_b {
                let gw: Vec<u16> = OsStr::new("PillDock").encode_wide().collect();
                rt.DrawText(
                    &gw,
                    &self.center_fmt,
                    &gr,
                    wb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            let _ = rt.EndDraw(None, None);
        }

        surf.present(self.hwnd, self.pos_x, self.pos_y);
    }
}

unsafe fn draw_mac_slider(
    rt: &ID2D1DCRenderTarget,
    r: D2D_RECT_F,
    frac: f32,
    track_b: &windows::core::Result<windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush>,
    fill_b: &windows::core::Result<windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush>,
) {
    let h = r.bottom - r.top;
    let rad = h * 0.5;
    if let Ok(tb) = track_b {
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: rad,
                radiusY: rad,
            },
            tb,
        );
    }
    let fill_w = ((r.right - r.left) * frac.clamp(0.0, 1.0)).max(h);
    if let Ok(fb) = fill_b {
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: r.left,
                    top: r.top,
                    right: (r.left + fill_w).min(r.right),
                    bottom: r.bottom,
                },
                radiusX: rad,
                radiusY: rad,
            },
            fb,
        );
    }
}

pub fn read_battery_status() -> (i32, bool) {
    unsafe {
        let mut sps = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut sps).is_ok() {
            let pct = if sps.BatteryLifePercent <= 100 {
                sps.BatteryLifePercent as i32
            } else {
                100
            };
            let charging = sps.ACLineStatus == 1 || (sps.BatteryFlag & 8) != 0;
            (pct, charging)
        } else {
            (100, true)
        }
    }
}

fn read_master_volume() -> Option<(i32, bool)> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let ep: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
        let lvl = ep.GetMasterVolumeLevelScalar().ok()?;
        let mute = ep.GetMute().ok()?.as_bool();
        Some(((lvl * 100.0).round().clamp(0.0, 100.0) as i32, mute))
    }
}

fn set_master_volume(frac: f32, mute: bool) {
    unsafe {
        let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return;
        };
        let Ok(ep) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return;
        };
        let _ = ep.SetMasterVolumeLevelScalar(frac.clamp(0.0, 1.0), std::ptr::null());
        let _ = ep.SetMute(mute, std::ptr::null());
    }
}

fn read_lcd_brightness() -> Option<i32> {
    unsafe {
        let handle = CreateFileW(
            w!(r"\\.\LCD"),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
        .ok()?;
        let mut db = DisplayBrightness {
            display_policy: 0,
            ac_brightness: 0,
            dc_brightness: 0,
        };
        let mut returned: u32 = 0;
        let ok = DeviceIoControl(
            handle,
            IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS,
            None,
            0,
            Some(&mut db as *mut _ as *mut std::ffi::c_void),
            std::mem::size_of::<DisplayBrightness>() as u32,
            Some(&mut returned),
            None,
        );
        let _ = CloseHandle(handle);
        if ok.is_ok() && returned >= 3 {
            let val = if db.display_policy == 2 {
                db.dc_brightness
            } else {
                db.ac_brightness
            };
            Some(val.min(100) as i32)
        } else {
            None
        }
    }
}

fn set_lcd_brightness(pct: u8) {
    unsafe {
        let Ok(handle) = CreateFileW(
            w!(r"\\.\LCD"),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        ) else {
            return;
        };
        let val = pct.min(100);
        let mut db = DisplayBrightness {
            display_policy: 3, // apply to both AC and DC
            ac_brightness: val,
            dc_brightness: val,
        };
        let mut returned: u32 = 0;
        let _ = DeviceIoControl(
            handle,
            IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS,
            Some(&mut db as *mut _ as *const std::ffi::c_void),
            std::mem::size_of::<DisplayBrightness>() as u32,
            None,
            0,
            Some(&mut returned),
            None,
        );
        let _ = CloseHandle(handle);
    }
}

unsafe extern "system" fn cc_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ControlCenterWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cc = &mut *ptr;

    match msg {
        WM_TIMER => {
            if wparam.0 == TIMER_CC_FLUID {
                cc.tick_fluid();
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            cc.on_left_down(x, y);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            cc.on_mouse_move(x);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            cc.on_left_up();
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                cc.hide();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
