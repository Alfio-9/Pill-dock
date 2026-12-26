mod input;
mod layout;
mod render;

use crate::core::config::{
    AccentColor, AltTabStyle, AppearanceConfig, AutoHideMode, BackgroundStyle, BehaviorConfig,
    ClockFormat, DockClickAction, DockConfig, IndicatorStyle, MusicCardCorner, MusicPosition,
    NotchStyle, PerchHeaderLayout, RadialMenuConfig, ThemePreset, TopIslandConfig, TopIslandMode,
    TopIslandPosition,
    TrayExpandStyle, TrayPosition,
};
use crate::core::layered::{trim_working_set, LayeredSurface};
use crate::system::windows_tracker::launch_app;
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
    PerchScale,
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
