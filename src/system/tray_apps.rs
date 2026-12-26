use std::collections::{HashMap, HashSet};
use std::path::Path;
use windows::core::{w, PWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_NAME_FORMAT,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};

#[derive(Clone, Debug)]
pub struct BgTrayApp {
    pub pid: u32,
    pub name: String,
    pub exe_name: String,
    pub exe_path: String,
    pub is_self: bool,
}

/// Discovers real currently-running System Tray background apps by intersecting
/// `HKCU\Control Panel\NotifyIconSettings` with active OS processes — zero DLL injection!
pub fn list_running_tray_apps() -> Vec<BgTrayApp> {
    let running = enumerate_running_processes();
    let mut apps = Vec::new();
    let mut seen_exes = HashSet::new();
    let self_pid = std::process::id();

    unsafe {
        let mut root_key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Control Panel\NotifyIconSettings"),
            0,
            KEY_READ,
            &mut root_key,
        )
        .is_err()
        {
            return apps;
        }

        let mut idx = 0u32;
        loop {
            let mut sub_name = [0u16; 256];
            let mut sub_len = sub_name.len() as u32;
            let err = RegEnumKeyExW(
                root_key,
                idx,
                PWSTR(sub_name.as_mut_ptr()),
                &mut sub_len,
                None,
                PWSTR::null(),
                None,
                None,
            );
            idx += 1;
            if err == ERROR_NO_MORE_ITEMS {
                break;
            }
            if err != ERROR_SUCCESS {
                continue;
            }

            let mut sub_key = HKEY::default();
            if RegOpenKeyExW(
                root_key,
                windows::core::PCWSTR(sub_name.as_ptr()),
                0,
                KEY_READ,
                &mut sub_key,
            )
            .is_err()
            {
                continue;
            }

            let reg_exe = read_reg_string(sub_key, w!("ExecutablePath"));
            let tooltip = read_reg_string(sub_key, w!("InitialTooltip"));
            let _ = RegCloseKey(sub_key);

            let Some(reg_exe) = reg_exe else {
                continue;
            };
            let Some(fname) = Path::new(&reg_exe)
                .file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.to_lowercase())
            else {
                continue;
            };

            // Skip explorer.exe shell duplicates
            if fname == "explorer.exe" || seen_exes.contains(&fname) {
                continue;
            }

            if let Some((pid, full_path)) = running.get(&fname) {
                seen_exes.insert(fname.clone());
                let is_self = *pid == self_pid || fname == "pill-dock.exe";
                let name = if let Some(t) = tooltip.filter(|s| !s.trim().is_empty()) {
                    t.lines().next().unwrap_or(&t).trim().to_string()
                } else {
                    friendly_tray_name(&fname)
                };

                apps.push(BgTrayApp {
                    pid: *pid,
                    name,
                    exe_name: fname,
                    exe_path: full_path.clone(),
                    is_self,
                });
            }
        }

        let _ = RegCloseKey(root_key);
    }

    // Put PillDock first, then sort alphabetically by name, cap at 10 icons so pill stays sleek
    apps.sort_by(|a, b| {
        b.is_self
            .cmp(&a.is_self)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    apps.truncate(10);
    apps
}

pub fn terminate_process_by_pid(pid: u32) {
    if pid == 0 || pid == std::process::id() {
        return;
    }
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(h, 0);
            let _ = CloseHandle(h);
        }
    }
}

fn enumerate_running_processes() -> HashMap<String, (u32, String)> {
    let mut map = HashMap::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return map;
        };
        let mut pe = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                let end = pe
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(pe.szExeFile.len());
                let exe_name = String::from_utf16_lossy(&pe.szExeFile[..end]).to_lowercase();
                if !exe_name.is_empty() && !map.contains_key(&exe_name) {
                    if let Some(full) = query_pid_path(pe.th32ProcessID) {
                        map.insert(exe_name, (pe.th32ProcessID, full));
                    }
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    map
}

unsafe fn query_pid_path(pid: u32) -> Option<String> {
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = [0u16; 1024];
    let mut size = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(
        handle,
        PROCESS_NAME_FORMAT(0),
        PWSTR(buf.as_mut_ptr()),
        &mut size,
    );
    let _ = CloseHandle(handle);
    if ok.is_ok() && size > 0 {
        Some(String::from_utf16_lossy(&buf[..size as usize]))
    } else {
        None
    }
}

unsafe fn read_reg_string(hkey: HKEY, value_name: windows::core::PCWSTR) -> Option<String> {
    let mut size = 0u32;
    if RegQueryValueExW(hkey, value_name, None, None, None, Some(&mut size)) != ERROR_SUCCESS
        || size < 2
    {
        return None;
    }
    let mut buf = vec![0u16; (size as usize + 1) / 2];
    if RegQueryValueExW(
        hkey,
        value_name,
        None,
        None,
        Some(buf.as_mut_ptr() as *mut u8),
        Some(&mut size),
    ) != ERROR_SUCCESS
    {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

fn friendly_tray_name(exe_lower: &str) -> String {
    match exe_lower {
        "wallpaper64.exe" | "wallpaper32.exe" => "Wallpaper Engine".to_string(),
        "autohotkey64.exe" | "autohotkey.exe" | "autohotkeyu64.exe" => "AutoHotkey".to_string(),
        "securityhealthsystray.exe" => "Sicurezza di Windows".to_string(),
        "discord.exe" => "Discord".to_string(),
        "spotify.exe" => "Spotify".to_string(),
        "whatsapp.root.exe" => "WhatsApp".to_string(),
        "nvcontainer.exe" => "NVIDIA".to_string(),
        "phoneexperiencehost.exe" => "Collegamento al telefono".to_string(),
        "pill-dock.exe" => "PillDock".to_string(),
        _ => Path::new(exe_lower)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| {
                let mut ch = s.chars();
                match ch.next() {
                    Some(first) => format!("{}{}", first.to_uppercase(), ch.as_str()),
                    None => s.to_string(),
                }
            })
            .unwrap_or_else(|| exe_lower.to_string()),
    }
}
