use crate::system::explorer_selection::is_explorer_file_list_focused;
use crate::ui::popups::alt_tab::{
    ALT_TAB_OPEN, WM_ALT_TAB_CANCEL, WM_ALT_TAB_COMMIT, WM_ALT_TAB_DIR, WM_ALT_TAB_STEP,
};
use crate::ui::popups::quicklook::{
    QUICKLOOK_OPEN, WM_QUICKLOOK_CLOSE, WM_QUICKLOOK_OPEN_DEFAULT, WM_QUICKLOOK_REFRESH,
    WM_QUICKLOOK_TOGGLE,
};
use crate::ui::popups::radial_menu::WM_OPEN_RADIAL;
use crate::ui::popups::start_menu::WM_TOGGLE_START;
use crate::ui::popups::sticky_note::WM_TOGGLE_NOTE;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_CONTROL, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_LMENU, VK_LWIN,
    VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RWIN, VK_SHIFT, VK_SPACE,
    VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetClassNameW, PostMessageW, WindowFromPoint, KBDLLHOOKSTRUCT, MSLLHOOKSTRUCT,
    WM_APP, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP,
};

pub const WM_OPEN_TASKMGR: u32 = WM_APP + 80;

static HOOK_DOCK_HWND: AtomicIsize = AtomicIsize::new(0);
static HOOK_RADIAL_ENABLED: AtomicBool = AtomicBool::new(false);
static HOOK_INTERCEPT_WIN: AtomicBool = AtomicBool::new(false);
static HOOK_ALT_TAB_ENABLED: AtomicBool = AtomicBool::new(false);
static HOOK_QUICKLOOK_ENABLED: AtomicBool = AtomicBool::new(false);
static HOOK_TASKMGR_ENABLED: AtomicBool = AtomicBool::new(false);
static HOOK_GAME_ACTIVE: AtomicBool = AtomicBool::new(false);
static SUPPRESS_NEXT_RBUTTONUP: AtomicBool = AtomicBool::new(false);
static WIN_KEY_DOWN: AtomicBool = AtomicBool::new(false);
static WIN_COMBO_USED: AtomicBool = AtomicBool::new(false);
static LAST_TYPEAHEAD_TICK: AtomicU64 = AtomicU64::new(0);

pub fn set_dock_hwnd(hwnd: HWND) {
    HOOK_DOCK_HWND.store(hwnd.0 as isize, Ordering::Release);
}

pub fn clear_dock_hwnd() {
    HOOK_DOCK_HWND.store(0, Ordering::Release);
}

pub fn sync_flags(
    radial_enabled: bool,
    intercept_win: bool,
    alt_tab_enabled: bool,
    quicklook_enabled: bool,
    taskmgr_enabled: bool,
) {
    HOOK_RADIAL_ENABLED.store(radial_enabled, Ordering::Relaxed);
    HOOK_INTERCEPT_WIN.store(intercept_win, Ordering::Relaxed);
    HOOK_ALT_TAB_ENABLED.store(alt_tab_enabled, Ordering::Relaxed);
    HOOK_QUICKLOOK_ENABLED.store(quicklook_enabled, Ordering::Relaxed);
    HOOK_TASKMGR_ENABLED.store(taskmgr_enabled, Ordering::Relaxed);
    if !intercept_win {
        WIN_KEY_DOWN.store(false, Ordering::Relaxed);
        WIN_COMBO_USED.store(false, Ordering::Relaxed);
    }
    if !alt_tab_enabled {
        ALT_TAB_OPEN.store(false, Ordering::Release);
    }
    if !quicklook_enabled {
        QUICKLOOK_OPEN.store(false, Ordering::Release);
    }
}

pub fn set_game_active(active: bool) {
    HOOK_GAME_ACTIVE.store(active, Ordering::Relaxed);
}

pub fn is_game_active() -> bool {
    HOOK_GAME_ACTIVE.load(Ordering::Relaxed)
}

pub unsafe extern "system" fn desktop_mouse_hook(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let dock_hwnd_raw = HOOK_DOCK_HWND.load(Ordering::Acquire);
    if code >= 0 && dock_hwnd_raw != 0 {
        let msg = wparam.0 as u32;
        if msg == WM_LBUTTONUP && QUICKLOOK_OPEN.load(Ordering::Acquire) {
            let dock_hwnd = HWND(dock_hwnd_raw as *mut std::ffi::c_void);
            let _ = PostMessageW(dock_hwnd, WM_QUICKLOOK_REFRESH, WPARAM(0), LPARAM(0));
        }
        if msg == WM_RBUTTONUP && SUPPRESS_NEXT_RBUTTONUP.swap(false, Ordering::Relaxed) {
            return LRESULT(1);
        }
        let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
        let is_note_trigger = (msg == WM_RBUTTONDOWN || msg == WM_MBUTTONDOWN) && ctrl_down;
        let is_radial_trigger = msg == WM_MBUTTONDOWN && !ctrl_down;

        if is_note_trigger || is_radial_trigger {
            let dock_hwnd = HWND(dock_hwnd_raw as *mut std::ffi::c_void);
            let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
            let pt = info.pt;
            let hit_hwnd = WindowFromPoint(pt);
            if !hit_hwnd.0.is_null() {
                let mut buf = [0u16; 64];
                let len = GetClassNameW(hit_hwnd, &mut buf);
                let cls = String::from_utf16_lossy(&buf[..len as usize]);
                let on_desktop = matches!(
                    cls.as_str(),
                    "SysListView32" | "SHELLDLL_DefView" | "Progman" | "WorkerW"
                );
                if on_desktop {
                    if is_note_trigger {
                        if msg == WM_RBUTTONDOWN {
                            SUPPRESS_NEXT_RBUTTONUP.store(true, Ordering::Relaxed);
                        }
                        let _ = PostMessageW(
                            dock_hwnd,
                            WM_TOGGLE_NOTE,
                            WPARAM(pt.x as usize),
                            LPARAM(pt.y as isize),
                        );
                        return LRESULT(1);
                    } else if is_radial_trigger && HOOK_RADIAL_ENABLED.load(Ordering::Relaxed) {
                        let _ = PostMessageW(
                            dock_hwnd,
                            WM_OPEN_RADIAL,
                            WPARAM(pt.x as usize),
                            LPARAM(pt.y as isize),
                        );
                        return LRESULT(1);
                    }
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

pub unsafe extern "system" fn win_key_hook(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let dock_hwnd_raw = HOOK_DOCK_HWND.load(Ordering::Acquire);
    if code >= 0 && dock_hwnd_raw != 0 {
        let dock_hwnd = HWND(dock_hwnd_raw as *mut std::ffi::c_void);
        let kbd = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let injected = (kbd.flags.0 & 0x10) != 0;
        let msg = wparam.0 as u32;
        let vk = kbd.vkCode as u16;

        // 0. In-memory Ctrl+Shift+Esc interception for standalone Pill Task Manager
        //    (Zero Registry/IFEO: stopping pill-dock immediately restores native Task Manager)
        if !injected
            && HOOK_TASKMGR_ENABLED.load(Ordering::Relaxed)
            && !HOOK_GAME_ACTIVE.load(Ordering::Relaxed)
            && (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN)
            && vk == VK_ESCAPE.0
        {
            let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
            let alt = (kbd.flags.0 & 0x20) != 0
                || (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
            let win = (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0;
            if ctrl && shift && !alt && !win {
                let _ = PostMessageW(dock_hwnd, WM_OPEN_TASKMGR, WPARAM(0), LPARAM(0));
                return LRESULT(1);
            }
        }

        // 1. Alt+Tab Glass Switcher interception (also captures injected Alt+Tab from
        //    Windows 11 Precision Touchpad 3-finger horizontal swipes; skipped in games)
        if HOOK_ALT_TAB_ENABLED.load(Ordering::Relaxed)
            && !HOOK_GAME_ACTIVE.load(Ordering::Relaxed)
        {
            let alt_down = (kbd.flags.0 & 0x20) != 0
                || (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
            let is_open = ALT_TAB_OPEN.load(Ordering::Acquire);

            if (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN) && vk == VK_TAB.0 && alt_down {
                let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                let win = (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0;
                if !ctrl && !win {
                    let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                    ALT_TAB_OPEN.store(true, Ordering::Release);
                    let _ = PostMessageW(
                        dock_hwnd,
                        WM_ALT_TAB_STEP,
                        WPARAM(if shift { 1 } else { 0 }),
                        LPARAM(0),
                    );
                    return LRESULT(1);
                }
            }

            if is_open {
                if (msg == WM_KEYUP || msg == WM_SYSKEYUP) && vk == VK_TAB.0 {
                    // Swallow orphan Tab release while switcher is open
                    return LRESULT(1);
                } else if (msg == WM_KEYUP || msg == WM_SYSKEYUP)
                    && (vk == VK_LMENU.0 || vk == VK_RMENU.0 || vk == VK_MENU.0)
                {
                    ALT_TAB_OPEN.store(false, Ordering::Release);
                    let _ = PostMessageW(dock_hwnd, WM_ALT_TAB_COMMIT, WPARAM(0), LPARAM(0));
                } else if (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN) && vk == VK_ESCAPE.0 {
                    ALT_TAB_OPEN.store(false, Ordering::Release);
                    let _ = PostMessageW(dock_hwnd, WM_ALT_TAB_CANCEL, WPARAM(0), LPARAM(0));
                    return LRESULT(1);
                } else if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                    let dir = if vk == VK_LEFT.0 {
                        Some(1usize)
                    } else if vk == VK_RIGHT.0 {
                        Some(2usize)
                    } else if vk == VK_UP.0 {
                        Some(3usize)
                    } else if vk == VK_DOWN.0 {
                        Some(4usize)
                    } else {
                        None
                    };
                    if let Some(d) = dir {
                        let _ = PostMessageW(dock_hwnd, WM_ALT_TAB_DIR, WPARAM(d), LPARAM(0));
                        return LRESULT(1);
                    }
                }
            }
        }

        // 2. Windows key interception for PillStart (physical key presses only)
        if !injected && HOOK_INTERCEPT_WIN.load(Ordering::Relaxed) {
            let is_win = vk == VK_LWIN.0 || vk == VK_RWIN.0;
            if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                if is_win {
                    if !WIN_KEY_DOWN.load(Ordering::Relaxed) {
                        WIN_KEY_DOWN.store(true, Ordering::Relaxed);
                        WIN_COMBO_USED.store(false, Ordering::Relaxed);
                    }
                } else if WIN_KEY_DOWN.load(Ordering::Relaxed) {
                    WIN_COMBO_USED.store(true, Ordering::Relaxed);
                }
            } else if (msg == WM_KEYUP || msg == WM_SYSKEYUP) && is_win {
                let trigger = WIN_KEY_DOWN.swap(false, Ordering::Relaxed)
                    && !WIN_COMBO_USED.swap(false, Ordering::Relaxed);
                if trigger {
                    // Cancel native Windows Start activation cleanly via dummy unassigned VK
                    let dummy = [
                        INPUT {
                            r#type: INPUT_KEYBOARD,
                            Anonymous: INPUT_0 {
                                ki: KEYBDINPUT {
                                    wVk: VIRTUAL_KEY(0xFF),
                                    ..Default::default()
                                },
                            },
                        },
                        INPUT {
                            r#type: INPUT_KEYBOARD,
                            Anonymous: INPUT_0 {
                                ki: KEYBDINPUT {
                                    wVk: VIRTUAL_KEY(0xFF),
                                    dwFlags: KEYEVENTF_KEYUP,
                                    ..Default::default()
                                },
                            },
                        },
                    ];
                    let _ = SendInput(&dummy, std::mem::size_of::<INPUT>() as i32);
                    let _ = PostMessageW(dock_hwnd, WM_TOGGLE_START, WPARAM(0), LPARAM(0));
                }
            }
        }
        // 3. QuickLook (Spacebar preview in File Explorer & Desktop; physical keys only)
        if !injected
            && HOOK_QUICKLOOK_ENABLED.load(Ordering::Relaxed)
            && !HOOK_GAME_ACTIVE.load(Ordering::Relaxed)
            && !ALT_TAB_OPEN.load(Ordering::Acquire)
        {
            let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            let alt = (kbd.flags.0 & 0x20) != 0
                || (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
            let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
            let win = (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0;
            let no_mods = !ctrl && !alt && !shift && !win;

            if QUICKLOOK_OPEN.load(Ordering::Acquire) {
                if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                    if no_mods && (vk == VK_SPACE.0 || vk == VK_ESCAPE.0) {
                        let _ = PostMessageW(dock_hwnd, WM_QUICKLOOK_CLOSE, WPARAM(0), LPARAM(0));
                        return LRESULT(1);
                    }
                    if no_mods && vk == VK_RETURN.0 {
                        let _ = PostMessageW(
                            dock_hwnd,
                            WM_QUICKLOOK_OPEN_DEFAULT,
                            WPARAM(0),
                            LPARAM(0),
                        );
                        return LRESULT(1);
                    }
                    if matches!(
                        vk,
                        x if x == VK_UP.0
                            || x == VK_DOWN.0
                            || x == VK_LEFT.0
                            || x == VK_RIGHT.0
                            || x == VK_HOME.0
                            || x == VK_END.0
                            || x == VK_PRIOR.0
                            || x == VK_NEXT.0
                    ) {
                        // Let Explorer/Desktop advance selection natively, then refresh preview.
                        let _ = PostMessageW(dock_hwnd, WM_QUICKLOOK_REFRESH, WPARAM(0), LPARAM(0));
                    }
                } else if (msg == WM_KEYUP || msg == WM_SYSKEYUP) && vk == VK_SPACE.0 && no_mods {
                    return LRESULT(1);
                }
            } else if msg == WM_KEYDOWN {
                let is_alnum = (0x30..=0x5A).contains(&vk) || (0x60..=0x69).contains(&vk);
                if is_alnum && !ctrl && !alt && !win {
                    LAST_TYPEAHEAD_TICK.store(GetTickCount64(), Ordering::Relaxed);
                } else if vk == VK_SPACE.0 && no_mods {
                    let elapsed =
                        GetTickCount64().saturating_sub(LAST_TYPEAHEAD_TICK.load(Ordering::Relaxed));
                    if elapsed >= 650 && is_explorer_file_list_focused() {
                        let _ = PostMessageW(dock_hwnd, WM_QUICKLOOK_TOGGLE, WPARAM(0), LPARAM(0));
                        return LRESULT(1);
                    }
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}
