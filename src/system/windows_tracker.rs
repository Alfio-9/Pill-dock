use crate::core::config::{normalize_path, DockConfig};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWM_CLOAKED_SHELL,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{
    IVirtualDesktopManager, SHQueryUserNotificationState, ShellExecuteW, VirtualDesktopManager,
    QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetForegroundWindow, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, PostMessageW,
    SetForegroundWindow, ShowWindow, GWL_EXSTYLE, GWL_STYLE, GW_OWNER, SC_CLOSE, SW_MINIMIZE,
    SW_RESTORE, SW_SHOWNORMAL, WM_CLOSE, WM_SYSCOMMAND, WS_CAPTION, WS_EX_APPWINDOW,
    WS_EX_TOOLWINDOW, WS_THICKFRAME,
};

#[derive(Debug, Clone)]
pub struct RunningWindow {
    pub hwnd: HWND,
    pub title: String,
    pub exe_path: String,
    pub is_focused: bool,
    pub on_current_desktop: bool,
    pub desktop_id: Option<GUID>,
}

#[derive(Debug, Clone)]
pub struct DockItem {
    pub key: String,
    pub name: String,
    pub exe_path: String,
    pub args: String,
    pub pinned: bool,
    pub hwnds: Vec<HWND>,
    pub is_focused: bool,
}

pub fn build_dock_items(config: &DockConfig, ignore_hwnds: &[HWND]) -> Vec<DockItem> {
    let running = enumerate_running_windows(ignore_hwnds);

    // Group running windows by normalized exe_path
    let mut grouped: HashMap<String, Vec<RunningWindow>> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for win in running {
        let key = normalize_path(&win.exe_path);
        if key.is_empty() {
            continue;
        }
        if !grouped.contains_key(&key) {
            order.push(key.clone());
        }
        grouped.entry(key).or_default().push(win);
    }

    let mut items = Vec::new();

    // 1. Pinned apps first
    for pinned in &config.pinned {
        let key = normalize_path(&pinned.exe_path);
        let wins = grouped.remove(&key).unwrap_or_default();
        let is_focused = wins.iter().any(|w| w.is_focused);
        let hwnds = wins.into_iter().map(|w| w.hwnd).collect();
        items.push(DockItem {
            key,
            name: pinned.name.clone(),
            exe_path: pinned.exe_path.clone(),
            args: pinned.args.clone(),
            pinned: true,
            hwnds,
            is_focused,
        });
    }

    // 2. Running-only (unpinned) apps
    for key in order {
        if let Some(wins) = grouped.remove(&key) {
            let is_focused = wins.iter().any(|w| w.is_focused);
            let exe_path = wins[0].exe_path.clone();
            let name = friendly_app_name(&exe_path, &wins[0].title);
            let hwnds = wins.into_iter().map(|w| w.hwnd).collect();
            items.push(DockItem {
                key,
                name,
                exe_path,
                args: String::new(),
                pinned: false,
                hwnds,
                is_focused,
            });
        }
    }

    items
}

fn friendly_app_name(exe_path: &str, title: &str) -> String {
    if let Some(stem) = Path::new(exe_path).file_stem().and_then(|s| s.to_str()) {
        let lower = stem.to_lowercase();
        let mapped = match lower.as_str() {
            "explorer" => "Esplora file",
            "chrome" => "Google Chrome",
            "msedge" => "Microsoft Edge",
            "firefox" => "Firefox",
            "brave" => "Brave",
            "code" => "VS Code",
            "wt" | "windowsterminal" => "Terminal",
            "spotify" => "Spotify",
            "discord" => "Discord",
            "notepad" => "Blocco note",
            "applicationframehost" => {
                return if !title.is_empty() {
                    title.to_string()
                } else {
                    "App".to_string()
                };
            }
            _ => "",
        };
        if !mapped.is_empty() {
            return mapped.to_string();
        }
        // Capitalize first letter
        let mut chars = stem.chars();
        if let Some(first) = chars.next() {
            return format!("{}{}", first.to_uppercase(), chars.as_str());
        }
    }
    title.to_string()
}

struct EnumContext {
    ignore: Vec<HWND>,
    foreground: HWND,
    include_other_desktops: bool,
    vdm: Option<IVirtualDesktopManager>,
    windows: Vec<RunningWindow>,
}

pub fn enumerate_running_windows(ignore_hwnds: &[HWND]) -> Vec<RunningWindow> {
    enumerate_running_windows_ex(ignore_hwnds, false)
}

/// Enumerates top-level taskbar windows. When `include_other_desktops` is `true`,
/// uses the official `IVirtualDesktopManager` COM interface (instantiated once per scan)
/// to also include valid windows on other Windows Virtual Desktops while still rejecting
/// suspended UWP (`DWM_CLOAKED_APP`) and hidden shell windows.
pub fn enumerate_running_windows_ex(
    ignore_hwnds: &[HWND],
    include_other_desktops: bool,
) -> Vec<RunningWindow> {
    let fg = unsafe { GetForegroundWindow() };
    let vdm = if include_other_desktops {
        unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL).ok() }
    } else {
        None
    };
    let mut ctx = EnumContext {
        ignore: ignore_hwnds.to_vec(),
        foreground: fg,
        include_other_desktops,
        vdm,
        windows: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_windows_proc), LPARAM(&mut ctx as *mut _ as isize));
    }
    ctx.windows
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut EnumContext);
    if ctx.ignore.contains(&hwnd) {
        return BOOL(1);
    }

    let Some((on_current_desktop, desktop_id)) =
        classify_taskbar_window(hwnd, ctx.include_other_desktops, ctx.vdm.as_ref())
    else {
        return BOOL(1);
    };

    let title = get_window_title(hwnd);
    if title.is_empty() {
        return BOOL(1);
    }

    let exe_path = get_window_exe_path(hwnd);
    if exe_path.is_empty() {
        return BOOL(1);
    }

    ctx.windows.push(RunningWindow {
        hwnd,
        title,
        exe_path,
        is_focused: hwnd == ctx.foreground,
        on_current_desktop,
        desktop_id,
    });

    BOOL(1)
}

pub unsafe fn is_taskbar_window(hwnd: HWND) -> bool {
    classify_taskbar_window(hwnd, false, None).is_some()
}

unsafe fn classify_taskbar_window(
    hwnd: HWND,
    include_other_desktops: bool,
    vdm: Option<&IVirtualDesktopManager>,
) -> Option<(bool, Option<GUID>)> {
    if !IsWindowVisible(hwnd).as_bool() {
        return None;
    }

    // Check DWM cloaking:
    // - cloaked == 0 -> visible on current desktop
    // - cloaked == DWM_CLOAKED_SHELL (only) -> candidate window on another Virtual Desktop
    // - DWM_CLOAKED_APP / DWM_CLOAKED_INHERITED -> suspended UWP / hidden shell ghost -> reject
    let mut cloaked: u32 = 0;
    let hr = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut _ as *mut std::ffi::c_void,
        std::mem::size_of::<u32>() as u32,
    );

    let (on_current_desktop, desktop_id) = if hr.is_ok() && cloaked != 0 {
        if !include_other_desktops || cloaked != DWM_CLOAKED_SHELL {
            return None;
        }
        let vdm = vdm?;
        // Must NOT be on the current virtual desktop (a shell-cloaked window on the current
        // desktop is a hidden OS shell host like Start/Search, not a user window).
        let on_curr = vdm.IsWindowOnCurrentVirtualDesktop(hwnd).ok()?.as_bool();
        if on_curr {
            return None;
        }
        let guid = vdm.GetWindowDesktopId(hwnd).ok()?;
        if guid == GUID::zeroed() {
            return None;
        }
        (false, Some(guid))
    } else {
        (true, None)
    };

    let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    let is_app_window = (ex_style & WS_EX_APPWINDOW.0) != 0;
    let is_tool_window = (ex_style & WS_EX_TOOLWINDOW.0) != 0;

    if is_tool_window && !is_app_window {
        return None;
    }

    let owner = GetWindow(hwnd, GW_OWNER).unwrap_or(HWND(std::ptr::null_mut()));
    if !owner.0.is_null() && !is_app_window {
        return None;
    }

    // Filter shell/desktop classes
    let class_name = get_class_name(hwnd);
    if matches!(
        class_name.as_str(),
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Progman"
            | "WorkerW"
            | "Windows.UI.Core.CoreWindow"
            | "DummyDWMListenerWindow"
            | "EdgeUiInputTopWndClass"
            | "MultitaskingViewFrame"
            | "LocalMacIslandDockIsland"
            | "WindhawkMacIslandDockGlass"
    ) {
        return None;
    }

    if GetWindowTextLengthW(hwnd) == 0 {
        return None;
    }

    Some((on_current_desktop, desktop_id))
}

fn get_class_name(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 128];
        let len = GetClassNameW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

pub fn get_window_title(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

fn get_window_exe_path(hwnd: HWND) -> String {
    unsafe {
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return String::new();
        }

        let mut path = get_pid_exe_path(pid);

        // Unwrap UWP ApplicationFrameHost.exe to find actual child app process
        if path.to_lowercase().ends_with("applicationframehost.exe") {
            struct ChildCtx {
                parent_pid: u32,
                found_pid: u32,
            }
            unsafe extern "system" fn enum_child(child: HWND, lp: LPARAM) -> BOOL {
                let c = &mut *(lp.0 as *mut ChildCtx);
                let mut cpid: u32 = 0;
                GetWindowThreadProcessId(child, Some(&mut cpid));
                if cpid != 0 && cpid != c.parent_pid {
                    c.found_pid = cpid;
                    return BOOL(0);
                }
                BOOL(1)
            }
            let mut cctx = ChildCtx {
                parent_pid: pid,
                found_pid: 0,
            };
            let _ = EnumChildWindows(hwnd, Some(enum_child), LPARAM(&mut cctx as *mut _ as isize));
            if cctx.found_pid != 0 {
                let real_path = get_pid_exe_path(cctx.found_pid);
                if !real_path.is_empty() {
                    path = real_path;
                }
            }
        }

        path
    }
}

unsafe fn get_pid_exe_path(pid: u32) -> String {
    let handle = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
        Ok(h) => h,
        Err(_) => return String::new(),
    };
    let mut buf = [0u16; 1024];
    let mut size = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(
        handle,
        PROCESS_NAME_FORMAT(0),
        PWSTR(buf.as_mut_ptr()),
        &mut size,
    );
    let _ = CloseHandle(handle);
    if ok.is_ok() {
        String::from_utf16_lossy(&buf[..size as usize])
    } else {
        String::new()
    }
}

/// Detects if an exclusive or borderless fullscreen app/game is currently active on `monitor_rect`.
/// Ignores normal maximized desktop windows (`IsZoomed` with titlebar/frame).
pub fn is_fullscreen_active(ignore_hwnds: &[HWND], monitor_rect: RECT) -> bool {
    unsafe {
        if let Ok(state) = SHQueryUserNotificationState() {
            if state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE {
                return true;
            }
        }

        let fg = GetForegroundWindow();
        if fg.0.is_null() || ignore_hwnds.contains(&fg) || IsIconic(fg).as_bool() {
            return false;
        }

        let class_name = get_class_name(fg);
        if matches!(
            class_name.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return false;
        }

        // Normal maximized windows (Chrome, VS Code, Antigravity, Explorer, etc.) are NOT fullscreen!
        let style = GetWindowLongPtrW(fg, GWL_STYLE) as u32;
        if IsZoomed(fg).as_bool() && (style & (WS_CAPTION.0 | WS_THICKFRAME.0)) != 0 {
            return false;
        }

        let mut rc = RECT::default();
        if GetWindowRect(fg, &mut rc).is_ok() {
            return rc.left <= monitor_rect.left
                && rc.top <= monitor_rect.top
                && rc.right >= monitor_rect.right
                && rc.bottom >= monitor_rect.bottom;
        }
    }
    false
}

/// Detects if a fullscreen game (exclusive D3D/Vulkan OR borderless fullscreen game) is active.
/// Used to completely lock both Dock and Top Island from popping up even when the mouse hits edges.
pub fn is_game_active(ignore_hwnds: &[HWND], monitor_rect: RECT) -> bool {
    unsafe {
        if let Ok(state) = SHQueryUserNotificationState() {
            if state == QUNS_RUNNING_D3D_FULL_SCREEN {
                return true;
            }
        }

        if !is_fullscreen_active(ignore_hwnds, monitor_rect) {
            return false;
        }

        let fg = GetForegroundWindow();
        if fg.0.is_null() || ignore_hwnds.contains(&fg) {
            return false;
        }

        let exe_lower = get_window_exe_path(fg).to_lowercase();
        if exe_lower.is_empty() {
            return false;
        }

        // Known game launchers/libraries -> definitely a game
        if exe_lower.contains("\\steamapps\\")
            || exe_lower.contains("\\epic games\\")
            || exe_lower.contains("\\riot games\\")
            || exe_lower.contains("\\xboxgames\\")
            || exe_lower.contains("\\ubisoft\\")
            || exe_lower.contains("\\ea games\\")
            || exe_lower.contains("\\gog galaxy\\")
            || exe_lower.contains("\\games\\")
            || exe_lower.contains("minecraft")
            || exe_lower.contains("roblox")
            || exe_lower.contains("valorant")
            || exe_lower.contains("fortnite")
        {
            return true;
        }

        // If it's a fullscreen non-browser / non-media / non-editor app, treat it as a game
        let fname = Path::new(&exe_lower)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let is_regular_app = matches!(
            fname,
            "chrome.exe"
                | "msedge.exe"
                | "firefox.exe"
                | "brave.exe"
                | "opera.exe"
                | "vivaldi.exe"
                | "vlc.exe"
                | "mpv.exe"
                | "wmplayer.exe"
                | "microsoft.media.player.exe"
                | "explorer.exe"
                | "code.exe"
                | "antigravity.exe"
                | "windowsterminal.exe"
                | "wt.exe"
                | "discord.exe"
                | "spotify.exe"
        );
        !is_regular_app
    }
}

/// Checks if any visible, non-minimized window overlaps the dock's resting bounding box.
pub fn is_any_window_overlapping(ignore_hwnds: &[HWND], dock_rect: RECT) -> bool {
    struct OverlapCtx {
        ignore: Vec<HWND>,
        dock_rect: RECT,
        overlaps: bool,
    }

    unsafe extern "system" fn check_overlap(hwnd: HWND, lp: LPARAM) -> BOOL {
        let ctx = &mut *(lp.0 as *mut OverlapCtx);
        if ctx.ignore.contains(&hwnd) {
            return BOOL(1);
        }
        // EnumWindows walks top-to-bottom in Z-order. If we reach the Desktop
        // (e.g. raised via Win+D / Show Desktop), windows behind it are hidden!
        let cls = get_class_name(hwnd);
        if cls == "Progman" || cls == "WorkerW" {
            let fg = GetForegroundWindow();
            if hwnd == fg || get_class_name(fg) == "WorkerW" || get_class_name(fg) == "Progman" {
                return BOOL(0);
            }
            return BOOL(1);
        }
        if IsIconic(hwnd).as_bool() || !is_taskbar_window(hwnd) {
            return BOOL(1);
        }

        let mut rc = RECT::default();
        let hr = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rc as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<RECT>() as u32,
        );
        if hr.is_err() && GetWindowRect(hwnd, &mut rc).is_err() {
            return BOOL(1);
        }

        let intersects = rc.left < ctx.dock_rect.right
            && rc.right > ctx.dock_rect.left
            && rc.top < ctx.dock_rect.bottom
            && rc.bottom > ctx.dock_rect.top;

        if intersects {
            ctx.overlaps = true;
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut ctx = OverlapCtx {
        ignore: ignore_hwnds.to_vec(),
        dock_rect,
        overlaps: false,
    };

    unsafe {
        let _ = EnumWindows(Some(check_overlap), LPARAM(&mut ctx as *mut _ as isize));
    }

    ctx.overlaps
}

pub fn activate_or_toggle_item(item: &DockItem) {
    if item.hwnds.is_empty() {
        launch_app(&item.exe_path, &item.args);
        return;
    }

    unsafe {
        let fg = GetForegroundWindow();
        if let Some(pos) = item.hwnds.iter().position(|&h| h == fg) {
            if item.hwnds.len() > 1 {
                // Cycle to the next window of the same app
                let next = item.hwnds[(pos + 1) % item.hwnds.len()];
                if IsIconic(next).as_bool() {
                    let _ = ShowWindow(next, SW_RESTORE);
                }
                let _ = SetForegroundWindow(next);
            } else {
                // Minimize currently focused single window
                let _ = ShowWindow(fg, SW_MINIMIZE);
            }
        } else {
            let target = item.hwnds[0];
            if IsIconic(target).as_bool() {
                let _ = ShowWindow(target, SW_RESTORE);
            }
            let _ = SetForegroundWindow(target);
        }
    }
}

pub fn launch_app(exe_path: &str, args: &str) {
    let trimmed = exe_path.trim();
    if trimmed.is_empty() {
        return;
    }
    let verb = to_wide("open");
    if trimmed.len() >= 17 && trimmed[..17].eq_ignore_ascii_case("shell:AppsFolder\\") {
        let explorer = to_wide("explorer.exe");
        let target = to_wide(trimmed);
        unsafe {
            ShellExecuteW(
                None,
                PCWSTR(verb.as_ptr()),
                PCWSTR(explorer.as_ptr()),
                PCWSTR(target.as_ptr()),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
        return;
    }
    let file = to_wide(trimmed);
    let params = to_wide(args);
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            if args.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(params.as_ptr())
            },
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Sends the exact close sequence used by the native Windows taskbar (`WM_SYSCOMMAND` `SC_CLOSE`
/// + `WM_CLOSE` fallback), so Win32, Chromium/Electron, UWP/Store, and minimized windows all close cleanly.
pub fn close_window_gracefully(hwnd: HWND) {
    unsafe {
        let _ = PostMessageW(
            hwnd,
            WM_SYSCOMMAND,
            windows::Win32::Foundation::WPARAM(SC_CLOSE as usize),
            LPARAM(0),
        );
        let cls = get_class_name(hwnd);
        if cls != "ApplicationFrameWindow" {
            let _ = PostMessageW(
                hwnd,
                WM_CLOSE,
                windows::Win32::Foundation::WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

pub fn close_item_windows(item: &DockItem) {
    for &hwnd in &item.hwnds {
        close_window_gracefully(hwnd);
    }
}

pub fn cycle_item_window(item: &DockItem, forward: bool) {
    if item.hwnds.is_empty() {
        return;
    }
    unsafe {
        let fg = GetForegroundWindow();
        let target = if let Some(pos) = item.hwnds.iter().position(|&h| h == fg) {
            let len = item.hwnds.len();
            let next_pos = if forward {
                (pos + 1) % len
            } else {
                (pos + len - 1) % len
            };
            item.hwnds[next_pos]
        } else {
            item.hwnds[0]
        };
        if IsIconic(target).as_bool() {
            let _ = ShowWindow(target, SW_RESTORE);
        }
        let _ = SetForegroundWindow(target);
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
