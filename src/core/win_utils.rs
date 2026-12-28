use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_LWIN, VK_MENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, FindWindowW, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, LoadCursorW, SetCursor, SetForegroundWindow, SetWindowPos, ShowWindow,
    SwitchToThisWindow, HWND_TOP, IDC_ARROW, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_RESTORE,
};

pub const RESIZE_LEFT: u8 = 1;
pub const RESIZE_RIGHT: u8 = 2;
pub const RESIZE_TOP: u8 = 4;
pub const RESIZE_BOTTOM: u8 = 8;

/// Returns `true` while the Alt key (`VK_MENU`) is physically held (e.g. AutoHotkey Alt+Drag/Resize).
#[inline]
pub fn is_alt_pressed() -> bool {
    unsafe { (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 }
}

/// Pure edge/corner hit-test for borderless layered panels.
/// Returns a bitmask of `RESIZE_LEFT | RESIZE_RIGHT | RESIZE_TOP | RESIZE_BOTTOM`.
pub fn hit_test_resize_edges(
    fx: f32,
    fy: f32,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    grab_px: f32,
    corner_grip_px: f32,
) -> u8 {
    if fx < left - grab_px || fx > right + grab_px || fy < top - grab_px || fy > bottom + grab_px {
        return 0;
    }
    if corner_grip_px > 0.0 && fx >= right - corner_grip_px && fy >= bottom - corner_grip_px {
        return RESIZE_RIGHT | RESIZE_BOTTOM;
    }
    let mut edges = 0u8;
    if fx <= left + grab_px {
        edges |= RESIZE_LEFT;
    } else if fx >= right - grab_px {
        edges |= RESIZE_RIGHT;
    }
    if fy <= top + grab_px {
        edges |= RESIZE_TOP;
    } else if fy >= bottom - grab_px {
        edges |= RESIZE_BOTTOM;
    }
    edges
}

/// Pure drag-delta solver for edge/corner resizing with exact min/max bounds clamping.
/// Returns `(new_x, new_y, new_w, new_h)`.
#[allow(clippy::too_many_arguments)]
pub fn apply_resize_drag(
    edges: u8,
    start_x: i32,
    start_y: i32,
    start_w: i32,
    start_h: i32,
    dx: i32,
    dy: i32,
    min_w: i32,
    max_w: i32,
    min_h: i32,
    max_h: i32,
) -> (i32, i32, i32, i32) {
    let mut nx = start_x;
    let mut ny = start_y;
    let mut nw = start_w;
    let mut nh = start_h;

    if (edges & RESIZE_RIGHT) != 0 {
        nw = (start_w + dx).clamp(min_w, max_w);
    } else if (edges & RESIZE_LEFT) != 0 {
        nw = (start_w - dx).clamp(min_w, max_w);
        nx = start_x + (start_w - nw);
    }

    if (edges & RESIZE_BOTTOM) != 0 {
        nh = (start_h + dy).clamp(min_h, max_h);
    } else if (edges & RESIZE_TOP) != 0 {
        nh = (start_h - dy).clamp(min_h, max_h);
        ny = start_y + (start_h - nh);
    }

    (nx, ny, nw, nh)
}

/// Applies the appropriate directional Win32 resize cursor for `edges` (or `IDC_ARROW` if `0`).
pub fn apply_resize_cursor(edges: u8) -> bool {
    let cursor_id = match edges {
        e if e == (RESIZE_LEFT | RESIZE_TOP) || e == (RESIZE_RIGHT | RESIZE_BOTTOM) => IDC_SIZENWSE,
        e if e == (RESIZE_RIGHT | RESIZE_TOP) || e == (RESIZE_LEFT | RESIZE_BOTTOM) => IDC_SIZENESW,
        e if (e & (RESIZE_LEFT | RESIZE_RIGHT)) != 0 => IDC_SIZEWE,
        e if (e & (RESIZE_TOP | RESIZE_BOTTOM)) != 0 => IDC_SIZENS,
        _ => IDC_ARROW,
    };
    unsafe {
        if let Ok(cur) = LoadCursorW(None, cursor_id) {
            SetCursor(cur);
            return true;
        }
    }
    false
}

/// Returns the monitor rect containing `(x, y)` (falls back to primary monitor).
pub fn monitor_rect_for_point(x: i32, y: i32) -> RECT {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            info.rcMonitor
        } else {
            primary_monitor_rect()
        }
    }
}

/// RAII re-entrancy guard preventing overlapping `&mut` borrows across
/// Win32 modal loops (`TrackPopupMenu`), synchronous messages, and `WinEventHook` callbacks.
pub struct BusyGuard(&'static AtomicBool);

impl BusyGuard {
    #[inline]
    pub fn try_enter(flag: &'static AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| Self(flag))
    }
}

impl Drop for BusyGuard {
    #[inline]
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Returns the bounding rectangle of the primary monitor (falls back to 1920x1080).
pub fn primary_monitor_rect() -> RECT {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            info.rcMonitor
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            }
        }
    }
}

/// Extracts signed `(x, y)` coordinates from a Win32 mouse `LPARAM`.
#[inline]
pub fn get_xy_lparam(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

/// Activates `hwnd`, automatically switching Windows Virtual Desktops when
/// `on_current_desktop` is `false` (handles Win32, minimized, and UWP windows).
pub fn activate_window_cross_desktop(hwnd: HWND, on_current_desktop: bool) {
    if on_current_desktop {
        activate_window(hwnd);
        return;
    }
    unsafe {
        // Trigger native Windows Virtual Desktop switch first so explorer transitions cleanly
        SwitchToThisWindow(hwnd, true);
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        activate_window(hwnd);
    }
}

/// Reliably restores, raises in Z-order, and activates `hwnd`, even when called
/// from a background/overlay process or targeting a maximized/fullscreen window.
pub fn activate_window(hwnd: HWND) {
    unsafe {
        let fg = GetForegroundWindow();
        let our_tid = GetCurrentThreadId();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let target_tid = GetWindowThreadProcessId(hwnd, None);

        let attached_fg = fg_tid != 0
            && fg_tid != our_tid
            && AttachThreadInput(our_tid, fg_tid, true).as_bool();
        let attached_target = target_tid != 0
            && target_tid != our_tid
            && target_tid != fg_tid
            && AttachThreadInput(our_tid, target_tid, true).as_bool();

        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = BringWindowToTop(hwnd);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        let _ = SetForegroundWindow(hwnd);
        // Official Windows Alt+Tab API: reliably raises fullscreen/maximized targets above normal windows
        SwitchToThisWindow(hwnd, true);

        if attached_target {
            let _ = AttachThreadInput(our_tid, target_tid, false);
        }
        if attached_fg {
            let _ = AttachThreadInput(our_tid, fg_tid, false);
        }
    }
}

/// Sends a `Win + <vk>` shortcut (used for 3-finger swipe up = Task View, down = Show Desktop).
pub fn send_win_combo(vk: u16) {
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
                    wVk: VIRTUAL_KEY(vk),
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    dwFlags: KEYEVENTF_KEYUP,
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

/// Dismisses the native Windows 11 Alt+Tab XAML overlay if the Precision Touchpad driver
/// opened it simultaneously while PillDock Glass is taking over.
pub fn dismiss_native_alt_tab() {
    unsafe {
        let targets = [
            (w!("XamlExplorerHostIslandWindow"), w!("Cambio attività")),
            (w!("XamlExplorerHostIslandWindow"), w!("Task Switching")),
            (w!("MultitaskingViewFrame"), w!("Cambio attività")),
            (w!("MultitaskingViewFrame"), w!("Task Switching")),
        ];
        for (cls, title) in targets {
            if let Ok(h) = FindWindowW(cls, title) {
                if !h.0.is_null() && IsWindowVisible(h).as_bool() {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
        }
    }
}

/// Reads plain Unicode text (`CF_UNICODETEXT`) from the Windows clipboard without extra crate features.
pub fn read_clipboard_text() -> Option<String> {
    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(hwnd: *mut std::ffi::c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn GetClipboardData(format: u32) -> *mut std::ffi::c_void;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalLock(hmem: *mut std::ffi::c_void) -> *const u16;
        fn GlobalUnlock(hmem: *mut std::ffi::c_void) -> i32;
    }
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let mut out = None;
        let handle = GetClipboardData(CF_UNICODETEXT);
        if !handle.is_null() {
            let ptr = GlobalLock(handle);
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 4096 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                out = Some(String::from_utf16_lossy(slice));
                GlobalUnlock(handle);
            }
        }
        CloseClipboard();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_guard_blocks_reentrancy_and_releases_on_drop() {
        static FLAG: AtomicBool = AtomicBool::new(false);
        {
            let first = BusyGuard::try_enter(&FLAG);
            assert!(first.is_some());
            assert!(BusyGuard::try_enter(&FLAG).is_none());
        }
        assert!(!FLAG.load(Ordering::Acquire));
        assert!(BusyGuard::try_enter(&FLAG).is_some());
    }

    #[test]
    fn resize_edge_hit_test_and_drag_clamping_handle_all_corners_and_limits() {
        let l = 16.0;
        let t = 16.0;
        let r = 236.0;
        let b = 316.0;
        assert_eq!(
            hit_test_resize_edges(18.0, 18.0, l, t, r, b, 8.0, 14.0),
            RESIZE_LEFT | RESIZE_TOP
        );
        assert_eq!(
            hit_test_resize_edges(230.0, 310.0, l, t, r, b, 8.0, 14.0),
            RESIZE_RIGHT | RESIZE_BOTTOM
        );
        assert_eq!(hit_test_resize_edges(120.0, 150.0, l, t, r, b, 8.0, 14.0), 0);
        assert_eq!(hit_test_resize_edges(2.0, 150.0, l, t, r, b, 8.0, 14.0), 0);

        // Dragging left edge rightwards past min_w clamps width and shifts x accurately
        let (nx, ny, nw, nh) = apply_resize_drag(
            RESIZE_LEFT | RESIZE_TOP,
            100,
            100,
            220,
            300,
            120,
            -50,
            170,
            420,
            230,
            560,
        );
        assert_eq!((nx, ny, nw, nh), (150, 50, 170, 350));
    }
}
