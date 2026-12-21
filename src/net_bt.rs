use std::collections::HashSet;
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Win32::Devices::Bluetooth::{
    BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindNextDevice,
    BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug)]
pub struct WifiNetwork {
    pub ssid: String,
    pub connected: bool,
}

#[derive(Clone, Debug)]
pub struct BtDevice {
    pub name: String,
    pub connected: bool,
}

/// Returns `(wifi_on, bluetooth_on)` using WinRT `Windows.Devices.Radios.Radio`.
pub fn query_radio_states() -> (bool, bool) {
    let mut wifi_on = true;
    let mut bt_on = false;
    if let Ok(op) = Radio::GetRadiosAsync() {
        if let Ok(radios) = op.get() {
            if let Ok(count) = radios.Size() {
                for i in 0..count {
                    if let Ok(radio) = radios.GetAt(i) {
                        if let (Ok(kind), Ok(state)) = (radio.Kind(), radio.State()) {
                            let is_on = state == RadioState::On;
                            if kind == RadioKind::WiFi {
                                wifi_on = is_on;
                            } else if kind == RadioKind::Bluetooth {
                                bt_on = is_on;
                            }
                        }
                    }
                }
            }
        }
    }
    (wifi_on, bt_on)
}

/// Turns Wi-Fi or Bluetooth radio ON/OFF natively via WinRT `Radio::SetStateAsync`.
pub fn set_radio_enabled(kind: RadioKind, enable: bool) {
    let target = if enable {
        RadioState::On
    } else {
        RadioState::Off
    };
    if let Ok(op) = Radio::GetRadiosAsync() {
        if let Ok(radios) = op.get() {
            if let Ok(count) = radios.Size() {
                for i in 0..count {
                    if let Ok(radio) = radios.GetAt(i) {
                        if radio.Kind().ok() == Some(kind) {
                            if let Ok(set_op) = radio.SetStateAsync(target) {
                                let _ = set_op.get();
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Lists the currently connected Wi-Fi SSID (first) followed by nearby & saved Wi-Fi networks.
pub fn list_wifi_networks() -> (Option<String>, Vec<WifiNetwork>) {
    let connected_ssid = query_connected_ssid();
    let mut seen = HashSet::new();
    let mut list = Vec::new();

    if let Some(ref ssid) = connected_ssid {
        seen.insert(ssid.to_lowercase());
        list.push(WifiNetwork {
            ssid: ssid.clone(),
            connected: true,
        });
    }

    // 1. Visible nearby networks (if Location access allows)
    if let Ok(out) = Command::new("netsh")
        .args(["wlan", "show", "networks"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("SSID ") {
                if let Some((_, val)) = trimmed.split_once(':') {
                    let ssid = val.trim();
                    if !ssid.is_empty() && seen.insert(ssid.to_lowercase()) {
                        list.push(WifiNetwork {
                            ssid: ssid.to_string(),
                            connected: false,
                        });
                    }
                }
            }
        }
    }

    // 2. Saved Windows Wi-Fi profiles (always available even without Location access!)
    if let Ok(out) = Command::new("netsh")
        .args(["wlan", "show", "profiles"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            if let Some((_, val)) = line.split_once(':') {
                let left = line.split(':').next().unwrap_or("").to_lowercase();
                if left.contains("profil") || left.contains("user") || left.contains("tutti") {
                    let ssid = val.trim();
                    if !ssid.is_empty() && seen.insert(ssid.to_lowercase()) {
                        list.push(WifiNetwork {
                            ssid: ssid.to_string(),
                            connected: false,
                        });
                    }
                }
            }
        }
    }

    list.truncate(7);
    (connected_ssid, list)
}

pub fn query_connected_ssid() -> Option<String> {
    let out = Command::new("netsh")
        .args(["wlan", "show", "interfaces"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let trimmed = line.trim();
        // Match exact "SSID : Name" (not "BSSID")
        if trimmed.starts_with("SSID") && !trimmed.starts_with("BSSID") {
            if let Some((_, val)) = trimmed.split_once(':') {
                let ssid = val.trim();
                if !ssid.is_empty() {
                    return Some(ssid.to_string());
                }
            }
        }
    }
    None
}

pub fn wifi_connect(ssid: &str) {
    let arg = format!("name={}", ssid);
    let _ = Command::new("netsh")
        .args(["wlan", "connect", &arg])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

pub fn wifi_disconnect() {
    let _ = Command::new("netsh")
        .args(["wlan", "disconnect"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

/// Lists paired / remembered / connected Bluetooth devices natively via Win32 Bluetooth APIs.
pub fn list_bluetooth_devices() -> Vec<BtDevice> {
    let mut devices = Vec::new();
    unsafe {
        let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
            dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
            fReturnAuthenticated: true.into(),
            fReturnRemembered: true.into(),
            fReturnUnknown: false.into(),
            fReturnConnected: true.into(),
            fIssueInquiry: false.into(), // instant, zero blocking!
            cTimeoutMultiplier: 1,
            hRadio: Default::default(),
        };
        let mut info = BLUETOOTH_DEVICE_INFO {
            dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
            ..Default::default()
        };

        if let Ok(find) = BluetoothFindFirstDevice(&params, &mut info) {
            loop {
                let end = info
                    .szName
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(info.szName.len());
                let name = String::from_utf16_lossy(&info.szName[..end])
                    .trim()
                    .to_string();
                if !name.is_empty() {
                    devices.push(BtDevice {
                        name,
                        connected: info.fConnected.as_bool(),
                    });
                }
                if BluetoothFindNextDevice(find, &mut info).is_err() {
                    break;
                }
            }
            let _ = BluetoothFindDeviceClose(find);
        }
    }

    // Connected devices first
    devices.sort_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.cmp(&b.name)));
    devices.truncate(8);
    devices
}
