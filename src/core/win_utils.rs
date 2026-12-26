use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_LWIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, FindWindowW, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, SetForegroundWindow, SetWindowPos, ShowWindow, SwitchToThisWindow, HWND_TOP,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_RESTORE,
};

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
}
