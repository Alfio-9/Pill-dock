#![windows_subsystem = "windows"]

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
mod tray;
mod tray_apps;
mod weather_popup;
mod window_border;
mod windows_tracker;

use dock_window::DockApp;
use windows::core::w;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HINSTANCE};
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
        let _mutex = CreateMutexW(None, true, w!("Global\\PillDockSingleInstanceMutex"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }

        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let _app = match DockApp::create(hinstance) {
            Ok(app) => app,
            Err(_) => {
                CoUninitialize();
                return;
            }
        };

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        CoUninitialize();
    }
}
