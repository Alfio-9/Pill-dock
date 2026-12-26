use crate::core::config::AutoHideMode;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, POINT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, LoadIconW, SetForegroundWindow,
    TrackPopupMenu, IDI_APPLICATION, MF_CHECKED, MF_SEPARATOR, MF_STRING, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TPM_RETURNCMD, WM_APP,
};

pub const WM_TRAYICON: u32 = WM_APP + 1;

pub const CMD_TRAY_SMART: usize = 1001;
pub const CMD_TRAY_ALWAYS_VISIBLE: usize = 1002;
pub const CMD_TRAY_ALWAYS_HIDE: usize = 1003;
pub const CMD_TRAY_TOGGLE_NATIVE_TASKBAR: usize = 1007;
pub const CMD_TRAY_TOGGLE_MAGNIFICATION: usize = 1008;
pub const CMD_TRAY_TOGGLE_MUSIC: usize = 1009;
pub const CMD_TRAY_SETTINGS: usize = 1010;
pub const CMD_TRAY_OPEN_CONFIG: usize = 1004;
pub const CMD_TRAY_RELOAD: usize = 1005;
pub const CMD_TRAY_EXIT: usize = 1006;

pub struct TrayIcon {
    hwnd: HWND,
    id: u32,
}

impl TrayIcon {
    pub fn add(hwnd: HWND) -> Self {
        let id = 1;
        unsafe {
            let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            let custom_icon = LoadIconW(hinst, PCWSTR(1 as *const u16))
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))
                .unwrap_or_default();
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: id,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: WM_TRAYICON,
                hIcon: custom_icon,
                ..Default::default()
            };
            let tip: Vec<u16> = "PillDock — Dock nativa Rust".encode_utf16().collect();
            let len = tip.len().min(nid.szTip.len() - 1);
            nid.szTip[..len].copy_from_slice(&tip[..len]);

            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        }
        Self { hwnd, id }
    }

    pub fn show_menu(
        &self,
        current_mode: AutoHideMode,
        hide_native_taskbar: bool,
        mag_enabled: bool,
        music_enabled: bool,
    ) -> usize {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return 0;
            };

            let smart_flags = if current_mode == AutoHideMode::Smart {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            let vis_flags = if current_mode == AutoHideMode::AlwaysVisible {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            let hide_flags = if current_mode == AutoHideMode::AlwaysHide {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };

            let _ = AppendMenuW(
                menu,
                smart_flags,
                CMD_TRAY_SMART,
                w!("Auto-hide intelligente"),
            );
            let _ = AppendMenuW(
                menu,
                vis_flags,
                CMD_TRAY_ALWAYS_VISIBLE,
                w!("Sempre visibile"),
            );
            let _ = AppendMenuW(
                menu,
                hide_flags,
                CMD_TRAY_ALWAYS_HIDE,
                w!("Auto-hide totale"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let tb_flags = if hide_native_taskbar {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            let _ = AppendMenuW(
                menu,
                tb_flags,
                CMD_TRAY_TOGGLE_NATIVE_TASKBAR,
                w!("Nascondi taskbar di Windows"),
            );
            let mag_flags = if mag_enabled {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            let _ = AppendMenuW(
                menu,
                mag_flags,
                CMD_TRAY_TOGGLE_MAGNIFICATION,
                w!("Effetto Magnification"),
            );
            let music_flags = if music_enabled {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            let _ = AppendMenuW(
                menu,
                music_flags,
                CMD_TRAY_TOGGLE_MUSIC,
                w!("Pillola Musica"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_TRAY_SETTINGS,
                w!("Impostazioni..."),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_TRAY_OPEN_CONFIG,
                w!("Apri config.json"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_TRAY_RELOAD,
                w!("Ricarica configurazione"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, CMD_TRAY_EXIT, w!("Esci da PillDock"));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);

            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
            cmd.0 as usize
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: self.id,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }
}
