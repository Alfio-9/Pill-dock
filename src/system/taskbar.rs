use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsWindowVisible, ShowWindow, SW_HIDE, SW_SHOW,
};

/// Hides the native bottom Windows taskbar (`Shell_TrayWnd`).
/// Safe because the user's top Windhawk island (`LocalMacIslandDockIsland`) is a separate window.
pub fn hide_native_taskbar() {
    unsafe {
        if let Ok(hwnd) = FindWindowW(w!("Shell_TrayWnd"), None) {
            if !hwnd.0.is_null() && IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }
}

/// Restores the native Windows taskbar (`Shell_TrayWnd`).
pub fn restore_native_taskbar() {
    unsafe {
        if let Ok(hwnd) = FindWindowW(w!("Shell_TrayWnd"), None) {
            if !hwnd.0.is_null() {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
        }
    }
}

/// Guard that ensures the native taskbar is always restored when dropped.
pub struct TaskbarGuard {
    pub active: bool,
}

impl TaskbarGuard {
    pub fn new(hide: bool) -> Self {
        if hide {
            hide_native_taskbar();
        }
        Self { active: hide }
    }

    pub fn enforce(&self) {
        if self.active {
            hide_native_taskbar();
        }
    }

    pub fn set_hidden(&mut self, hide: bool) {
        self.active = hide;
        if hide {
            hide_native_taskbar();
        } else {
            restore_native_taskbar();
        }
    }
}

impl Drop for TaskbarGuard {
    fn drop(&mut self) {
        if self.active {
            restore_native_taskbar();
        }
    }
}

#[allow(dead_code)]
pub fn is_native_taskbar(hwnd: HWND) -> bool {
    unsafe {
        FindWindowW(w!("Shell_TrayWnd"), None)
            .map(|h| h == hwnd)
            .unwrap_or(false)
    }
}
