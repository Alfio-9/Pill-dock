#![windows_subsystem = "windows"]

mod alt_tab;
mod audio_mixer;
mod audio_viz;
mod calendar;
mod config;
mod control_center;
mod dock_window;
mod focus_dimmer;
mod icons;
mod launcher;
mod layered;
mod media;
mod music_card;
mod net_bt;
mod osd;
mod preview;
mod radial_menu;
mod settings;
mod start_menu;
mod sticky_note;
mod sys_monitor;
mod taskbar;
mod timer_popup;
mod tooltip;
mod top_island;
mod touchpad;
mod tray;
mod tray_apps;
mod wallpaper_accent;
mod weather_popup;
mod win_notifications;
mod window_border;
mod windows_tracker;

use dock_window::DockApp;
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HINSTANCE};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, TranslateMessage, MSG,
};

fn main() {
    unsafe {
        // Single-instance guard
        let mutex = CreateMutexW(None, true, w!("Global\\PillDockSingleInstanceMutex"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = mutex {
                let _ = CloseHandle(h);
            }
            return;
        }

        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();

        {
            let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            if let Ok(_app) = DockApp::create(hinstance) {
                let mut msg = MSG::default();
                // GetMessageW returns > 0 for messages, 0 for WM_QUIT, and -1 on error.
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            // `_app` (including all COM/Direct2D/DirectWrite resources and hooks) drops here,
            // strictly BEFORE `CoUninitialize()`.
        }

        if com_ok {
            CoUninitialize();
        }
        if let Ok(h) = mutex {
            let _ = CloseHandle(h);
        }
    }
}
