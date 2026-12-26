use crate::system::windows_tracker::{is_fullscreen_active, is_taskbar_window};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW,
    IsIconic, IsZoomed, RegisterClassW, SetLayeredWindowAttributes, SetWindowPos, ShowWindow,
    GWL_EXSTYLE, GWL_STYLE, LWA_ALPHA, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    WS_THICKFRAME,
};

/// Hardware-composited (LWA_ALPHA) focus dimmer placed immediately behind the active window.
/// Uses zero DIB bitmap memory and 0% CPU when idle.
pub struct FocusDimmer {
    pub hwnd: HWND,
    visible: bool,
    last_target: HWND,
    last_alpha: u8,
    last_rect: RECT,
}

impl FocusDimmer {
    pub fn new(hinstance: HINSTANCE) -> windows::core::Result<Self> {
        unsafe {
            let class_name = w!("PillDockFocusDimmerClass");
            let black_brush = HBRUSH(GetStockObject(BLACK_BRUSH).0);
            let wc = WNDCLASSW {
                lpfnWndProc: Some(dimmer_wnd_proc),
                hInstance: hinstance,
                hbrBackground: black_brush,
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class_name,
                w!(""),
                WS_POPUP,
                0,
                0,
                100,
                100,
                None,
                None,
                hinstance,
                None,
            )?;

            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 56, LWA_ALPHA);

            Ok(Self {
                hwnd,
                visible: false,
                last_target: HWND(std::ptr::null_mut()),
                last_alpha: 56,
                last_rect: RECT::default(),
            })
        }
    }

    pub fn update(
        &mut self,
        enabled: bool,
        opacity: f32,
        ignore_hwnds: &[HWND],
        monitor_rect: RECT,
    ) {
        if !enabled {
            self.hide();
            return;
        }

        if is_fullscreen_active(ignore_hwnds, monitor_rect) {
            self.hide();
            return;
        }

        let fg = unsafe { GetForegroundWindow() };
        if fg.0.is_null()
            || fg == self.hwnd
            || ignore_hwnds.contains(&fg)
            || unsafe {
                !is_taskbar_window(fg) || IsIconic(fg).as_bool() || IsZoomed(fg).as_bool()
            }
        {
            self.hide();
            return;
        }

        unsafe {
            let ex_style = GetWindowLongPtrW(fg, GWL_EXSTYLE) as u32;
            let style = GetWindowLongPtrW(fg, GWL_STYLE) as u32;
            if (ex_style & WS_EX_TOPMOST.0) != 0 && (style & WS_THICKFRAME.0) == 0 {
                self.hide();
                return;
            }
        }

        let cls = get_class_name(fg);
        let cls_lower = cls.to_lowercase();
        if cls_lower.contains("popup")
            || cls_lower.contains("controlcenter")
            || matches!(
                cls.as_str(),
                "Progman"
                    | "WorkerW"
                    | "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "Windows.UI.Core.CoreWindow"
                    | "NotifyIconOverflowWindow"
                    | "TopLevelWindowForOverflowXamlIsland"
            )
        {
            self.hide();
            return;
        }

        let alpha = (opacity.clamp(0.05, 0.55) * 255.0).round() as u8;
        let mon_changed = monitor_rect != self.last_rect;
        let target_changed = fg != self.last_target;

        unsafe {
            if alpha != self.last_alpha {
                let _ = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha, LWA_ALPHA);
                self.last_alpha = alpha;
            }

            if !self.visible || target_changed || mon_changed {
                let w = monitor_rect.right - monitor_rect.left;
                let h = monitor_rect.bottom - monitor_rect.top;
                if !self.visible {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    self.visible = true;
                }
                // Place dimmer immediately BELOW `fg` in Z-order!
                let _ = SetWindowPos(
                    self.hwnd,
                    fg,
                    monitor_rect.left,
                    monitor_rect.top,
                    w,
                    h,
                    SWP_NOACTIVATE,
                );
                self.last_target = fg;
                self.last_rect = monitor_rect;
            }
        }
    }

    pub fn hide(&mut self) {
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.last_target = HWND(std::ptr::null_mut());
        }
    }
}

fn get_class_name(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 128];
        let len = GetClassNameW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

unsafe extern "system" fn dimmer_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
