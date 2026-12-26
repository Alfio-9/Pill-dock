//! Safe, tab-aware File Explorer & Desktop selection query via Windows Shell COM.
//!
//! - `is_explorer_file_list_focused()` runs in O(1) with zero COM and zero heap
//!   allocations so it is safe to call inside `WH_KEYBOARD_LL`.
//! - `query_selected_file()` runs on the STA UI thread and resolves the active
//!   Windows 11 Explorer tab (`ShellTabWindowClass`) or Desktop (`SWC_DESKTOP`)
//!   selection to a concrete filesystem `PathBuf`.

use std::path::PathBuf;
use windows::core::{w, Interface, VARIANT};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IServiceProvider, CLSCTX_ALL,
};
use windows::Win32::UI::Shell::{
    IFolderView2, IShellBrowser, IShellItem, IShellItemArray, IShellView, IShellWindows,
    IWebBrowserApp, SID_STopLevelBrowser, ShellWindows, SIGDN_FILESYSPATH, SWC_DESKTOP,
    SWFO_NEEDDISPATCH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetParent,
    GetWindowThreadProcessId, GUITHREADINFO, GUI_CARETBLINKING,
};

/// Reads a window class name into a stack buffer and returns the UTF-16 slice length.
#[inline]
unsafe fn read_class_name(hwnd: HWND, buf: &mut [u16; 64]) -> usize {
    if hwnd.0.is_null() {
        return 0;
    }
    GetClassNameW(hwnd, buf).max(0) as usize
}

#[inline]
fn utf16_eq_ascii(slice: &[u16], ascii: &str) -> bool {
    if slice.len() != ascii.len() {
        return false;
    }
    slice
        .iter()
        .zip(ascii.bytes())
        .all(|(&u, b)| u == b as u16)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ForegroundKind {
    Explorer,
    Desktop,
    Other,
}

unsafe fn classify_foreground(hwnd: HWND) -> ForegroundKind {
    let mut buf = [0u16; 64];
    let n = read_class_name(hwnd, &mut buf);
    let cls = &buf[..n];
    if utf16_eq_ascii(cls, "CabinetWClass") || utf16_eq_ascii(cls, "ExploreWClass") {
        ForegroundKind::Explorer
    } else if utf16_eq_ascii(cls, "Progman") || utf16_eq_ascii(cls, "WorkerW") {
        ForegroundKind::Desktop
    } else {
        ForegroundKind::Other
    }
}

/// Returns `true` if `hwnd` belongs to File Explorer or the Windows Desktop shell.
pub unsafe fn is_explorer_or_desktop_hwnd(hwnd: HWND) -> bool {
    !hwnd.0.is_null() && classify_foreground(hwnd) != ForegroundKind::Other
}

/// Fast, allocation-free O(1) guard safe for `WH_KEYBOARD_LL`.
/// Returns `true` ONLY when File Explorer or Desktop owns foreground focus inside
/// the actual file list view (and NOT while renaming, searching, or typing in the address bar).
pub unsafe fn is_explorer_file_list_focused() -> bool {
    let fg = GetForegroundWindow();
    if fg.0.is_null() {
        return false;
    }
    let kind = classify_foreground(fg);
    if kind == ForegroundKind::Other {
        return false;
    }

    let tid = GetWindowThreadProcessId(fg, None);
    if tid == 0 {
        return false;
    }
    let mut gti = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    if GetGUIThreadInfo(tid, &mut gti).is_err() {
        return false;
    }

    // Active caret means an inline rename, address bar, or search edit box has input focus.
    if !gti.hwndCaret.0.is_null() || (gti.flags.0 & GUI_CARETBLINKING.0) != 0 {
        return false;
    }

    let focus = gti.hwndFocus;
    let mut fbuf = [0u16; 64];
    let fn_len = read_class_name(focus, &mut fbuf);
    let fcls = &fbuf[..fn_len];

    match kind {
        ForegroundKind::Desktop => {
            // Desktop icons live inside SysListView32 (or briefly Progman/WorkerW/SHELLDLL_DefView).
            // Renaming on desktop moves focus to a child "Edit" control -> rejected.
            focus.0.is_null()
                || utf16_eq_ascii(fcls, "SysListView32")
                || utf16_eq_ascii(fcls, "SHELLDLL_DefView")
                || utf16_eq_ascii(fcls, "Progman")
                || utf16_eq_ascii(fcls, "WorkerW")
        }
        ForegroundKind::Explorer => {
            if utf16_eq_ascii(fcls, "SysListView32") {
                return true;
            }
            if !utf16_eq_ascii(fcls, "DirectUIHWND") {
                return false;
            }
            // Explorer uses DirectUIHWND for several chrome panes; only the file list has
            // SHELLDLL_DefView as its immediate parent.
            let parent = GetParent(focus).unwrap_or_default();
            let mut pbuf = [0u16; 64];
            let pn_len = read_class_name(parent, &mut pbuf);
            utf16_eq_ascii(&pbuf[..pn_len], "SHELLDLL_DefView")
        }
        ForegroundKind::Other => false,
    }
}

/// Returns the active `ShellTabWindowClass` HWND inside a Windows 11 tabbed Explorer window.
unsafe fn find_active_explorer_tab(fg: HWND) -> Option<HWND> {
    let tid = GetWindowThreadProcessId(fg, None);
    if tid != 0 {
        let mut gti = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if GetGUIThreadInfo(tid, &mut gti).is_ok() && !gti.hwndFocus.0.is_null() {
            let mut cur = gti.hwndFocus;
            let mut buf = [0u16; 64];
            for _ in 0..10 {
                let n = read_class_name(cur, &mut buf);
                if utf16_eq_ascii(&buf[..n], "ShellTabWindowClass") {
                    return Some(cur);
                }
                match GetParent(cur) {
                    Ok(p) if !p.0.is_null() && p != fg => cur = p,
                    _ => break,
                }
            }
        }
    }

    FindWindowExW(fg, None, w!("ShellTabWindowClass"), None)
        .ok()
        .filter(|h| !h.0.is_null())
}

/// Queries the currently selected filesystem item in the foreground Explorer tab or Desktop.
/// Must be called on an STA thread (such as PillDock's main UI thread).
pub fn query_selected_file() -> Option<PathBuf> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return None;
        }
        let kind = classify_foreground(fg);
        if kind == ForegroundKind::Other {
            return None;
        }

        let shell_windows: IShellWindows =
            CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;

        match kind {
            ForegroundKind::Desktop => {
                let empty = VARIANT::default();
                let mut hwnd_out: i32 = 0;
                let disp = shell_windows
                    .FindWindowSW(&empty, &empty, SWC_DESKTOP, &mut hwnd_out, SWFO_NEEDDISPATCH)
                    .ok()?;
                let sp: IServiceProvider = disp.cast().ok()?;
                let browser: IShellBrowser = sp.QueryService(&SID_STopLevelBrowser).ok()?;
                selected_path_from_browser(&browser)
            }
            ForegroundKind::Explorer => {
                let active_tab = find_active_explorer_tab(fg);
                let count = shell_windows.Count().ok()?;
                let mut fallback_browser: Option<IShellBrowser> = None;

                for i in 0..count {
                    let idx = VARIANT::from(i);
                    let Ok(disp) = shell_windows.Item(&idx) else {
                        continue;
                    };
                    let Ok(wb) = disp.cast::<IWebBrowserApp>() else {
                        continue;
                    };
                    let Ok(wb_hwnd) = wb.HWND() else {
                        continue;
                    };
                    if wb_hwnd.0 != fg.0 as isize {
                        continue;
                    }
                    let Ok(sp) = disp.cast::<IServiceProvider>() else {
                        continue;
                    };
                    let Ok(browser) = sp.QueryService::<IShellBrowser>(&SID_STopLevelBrowser) else {
                        continue;
                    };
                    if let Some(tab) = active_tab {
                        if browser.GetWindow().ok() == Some(tab) {
                            return selected_path_from_browser(&browser);
                        }
                        if fallback_browser.is_none() {
                            fallback_browser = Some(browser);
                        }
                    } else {
                        return selected_path_from_browser(&browser);
                    }
                }

                fallback_browser
                    .as_ref()
                    .and_then(|b| selected_path_from_browser(b))
            }
            ForegroundKind::Other => None,
        }
    }
}

unsafe fn selected_path_from_browser(browser: &IShellBrowser) -> Option<PathBuf> {
    let view: IShellView = browser.QueryActiveShellView().ok()?;
    let fv2: IFolderView2 = view.cast().ok()?;
    let items: IShellItemArray = fv2.GetSelection(false).ok()?;
    let count = items.GetCount().ok()?;
    if count == 0 {
        return None;
    }
    let item: IShellItem = items.GetItemAt(0).ok()?;
    let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let path_str = pwstr.to_string().ok();
    CoTaskMemFree(Some(pwstr.0 as *const std::ffi::c_void));
    path_str.filter(|s| !s.is_empty()).map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_ascii_matcher_handles_exact_and_mismatch() {
        let wide: Vec<u16> = "CabinetWClass".encode_utf16().collect();
        assert!(utf16_eq_ascii(&wide, "CabinetWClass"));
        assert!(!utf16_eq_ascii(&wide, "CabinetWClas"));
        assert!(!utf16_eq_ascii(&wide, "Progman"));
    }
}
