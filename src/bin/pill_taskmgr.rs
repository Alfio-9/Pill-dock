#![windows_subsystem = "windows"]

//! Standalone ultra-lightweight native Task Manager for PillDock (`pill-taskmgr.exe`).
//! - 0 MB RAM / 0% CPU when closed.
//! - Single-instance: second launch focuses and restores the existing window.
//! - Zero Registry modifications, zero system file changes, zero default UAC elevation.

use pill_dock_core::ui::taskmgr::{TaskMgrWindow, TASKMGR_CLASS_NAME};
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, FindWindowW, GetMessageW, IsIconic, SetForegroundWindow, ShowWindow,
    TranslateMessage, MSG, SW_RESTORE, SW_SHOW,
};

fn main() {
    let elevated_restart = std::env::args().any(|a| a == "--elevated");

    unsafe {
        // Single-instance guard (skip briefly only during an explicit admin relaunch handoff)
        let mutex = CreateMutexW(None, true, w!("Global\\PillDockTaskMgrSingleInstanceMutex"));
        if GetLastError() == ERROR_ALREADY_EXISTS && !elevated_restart {
            if let Ok(existing) = FindWindowW(TASKMGR_CLASS_NAME, None) {
                if !existing.0.is_null() {
                    if IsIconic(existing).as_bool() {
                        let _ = ShowWindow(existing, SW_RESTORE);
                    } else {
                        let _ = ShowWindow(existing, SW_SHOW);
                    }
                    let _ = SetForegroundWindow(existing);
                }
            }
            if let Ok(h) = mutex {
                let _ = CloseHandle(h);
            }
            return;
        }

        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();

        {
            let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            if let Ok(_win) = TaskMgrWindow::create(hinstance) {
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }

        if com_ok {
            CoUninitialize();
        }
        if let Ok(h) = mutex {
            let _ = CloseHandle(h);
        }
    }
}
