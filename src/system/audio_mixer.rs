use std::collections::HashMap;
use std::path::Path;
use windows::core::{Interface, PWSTR};
use windows::Win32::Foundation::{CloseHandle, S_OK};
use windows::Win32::Media::Audio::{
    eConsole, eRender, AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2,
    IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};

#[derive(Clone, Debug)]
pub struct AppAudioSession {
    pub pid: u32,
    pub name: String,
    pub volume: f32, // 0.0..=1.0
    pub muted: bool,
}

/// Lists active per-app WASAPI audio sessions on the default output device.
pub fn list_audio_sessions() -> Vec<AppAudioSession> {
    let mut by_pid: HashMap<u32, AppAudioSession> = HashMap::new();

    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return Vec::new();
        };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return Vec::new();
        };
        let Ok(mgr): windows::core::Result<IAudioSessionManager2> =
            device.Activate(CLSCTX_ALL, None)
        else {
            return Vec::new();
        };
        let Ok(sessions) = mgr.GetSessionEnumerator() else {
            return Vec::new();
        };
        let count = sessions.GetCount().unwrap_or(0);

        for i in 0..count {
            let Ok(ctrl) = sessions.GetSession(i) else {
                continue;
            };
            if let Ok(state) = ctrl.GetState() {
                if state == AudioSessionStateExpired {
                    continue;
                }
            }
            let Ok(ctrl2): windows::core::Result<IAudioSessionControl2> = ctrl.cast() else {
                continue;
            };
            if ctrl2.IsSystemSoundsSession() == S_OK {
                continue;
            }
            let pid = ctrl2.GetProcessId().unwrap_or(0);
            if pid == 0 {
                continue;
            }
            let Ok(vol_if): windows::core::Result<ISimpleAudioVolume> = ctrl.cast() else {
                continue;
            };
            let volume = vol_if.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0);
            let muted = vol_if.GetMute().map(|b| b.as_bool()).unwrap_or(false);

            let name = process_friendly_name(pid);
            if name.is_empty() {
                continue;
            }

            by_pid.entry(pid).or_insert(AppAudioSession {
                pid,
                name,
                volume,
                muted,
            });
        }
    }

    let mut list: Vec<AppAudioSession> = by_pid.into_values().collect();
    list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    list
}

/// Sets the master volume (0.0..=1.0) for all WASAPI audio sessions belonging to `target_pid`.
pub fn set_app_volume(target_pid: u32, volume: f32) {
    let v = volume.clamp(0.0, 1.0);
    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return;
        };
        let Ok(mgr): windows::core::Result<IAudioSessionManager2> =
            device.Activate(CLSCTX_ALL, None)
        else {
            return;
        };
        let Ok(sessions) = mgr.GetSessionEnumerator() else {
            return;
        };
        let count = sessions.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(ctrl) = sessions.GetSession(i) else {
                continue;
            };
            let Ok(ctrl2): windows::core::Result<IAudioSessionControl2> = ctrl.cast() else {
                continue;
            };
            if ctrl2.GetProcessId().unwrap_or(0) == target_pid {
                if let Ok(vol_if) = ctrl.cast::<ISimpleAudioVolume>() {
                    let _ = vol_if.SetMasterVolume(v, std::ptr::null());
                    if v > 0.01 {
                        let _ = vol_if.SetMute(false, std::ptr::null());
                    }
                }
            }
        }
    }
}

/// Toggles mute state for all WASAPI audio sessions belonging to `target_pid`.
pub fn toggle_app_mute(target_pid: u32, new_muted: bool) {
    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return;
        };
        let Ok(mgr): windows::core::Result<IAudioSessionManager2> =
            device.Activate(CLSCTX_ALL, None)
        else {
            return;
        };
        let Ok(sessions) = mgr.GetSessionEnumerator() else {
            return;
        };
        let count = sessions.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(ctrl) = sessions.GetSession(i) else {
                continue;
            };
            let Ok(ctrl2): windows::core::Result<IAudioSessionControl2> = ctrl.cast() else {
                continue;
            };
            if ctrl2.GetProcessId().unwrap_or(0) == target_pid {
                if let Ok(vol_if) = ctrl.cast::<ISimpleAudioVolume>() {
                    let _ = vol_if.SetMute(new_muted, std::ptr::null());
                }
            }
        }
    }
}

fn process_friendly_name(pid: u32) -> String {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 512];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(handle);
        if ok.is_err() || size == 0 {
            return String::new();
        }
        let path_str = String::from_utf16_lossy(&buf[..size as usize]);
        let stem = Path::new(&path_str)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        match stem.to_lowercase().as_str() {
            "msedge" => "Microsoft Edge".to_string(),
            "chrome" => "Google Chrome".to_string(),
            "firefox" => "Firefox".to_string(),
            "brave" => "Brave".to_string(),
            "spotify" => "Spotify".to_string(),
            "discord" => "Discord".to_string(),
            "vlc" => "VLC".to_string(),
            "code" => "VS Code".to_string(),
            _ => {
                let mut chars = stem.chars();
                match chars.next() {
                    Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            }
        }
    }
}
