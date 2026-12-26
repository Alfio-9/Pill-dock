use std::collections::HashSet;
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Win32::Devices::Bluetooth::{
    BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindNextDevice,
    BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS,
};
use windows::Win32::NetworkManagement::IpHelper::{GetIfTable, MIB_IFROW, MIB_IFTABLE};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
};
use windows::core::w;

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

/// Returns `Some("1 Gbps")` / `Some("100 Mbps")` if an Ethernet cable is connected, else `None`.
pub fn query_ethernet_status() -> Option<String> {
    unsafe {
        let mut size: u32 = 0;
        let _ = GetIfTable(None, &mut size, false);
        if size == 0 || size > 512 * 1024 {
            return None;
        }
        // Allocate u32-backed buffer to satisfy MIB_IFTABLE 4-byte alignment
        let word_len = (size as usize).div_ceil(std::mem::size_of::<u32>());
        let mut buf = vec![0u32; word_len];
        let mut buf_bytes = (buf.len() * std::mem::size_of::<u32>()) as u32;
        let table_ptr = buf.as_mut_ptr() as *mut MIB_IFTABLE;
        if GetIfTable(Some(table_ptr), &mut buf_bytes, false) != 0 {
            return None;
        }
        let header_bytes = std::mem::size_of::<u32>();
        let row_bytes = std::mem::size_of::<MIB_IFROW>();
        let avail_bytes = (buf.len() * std::mem::size_of::<u32>()).saturating_sub(header_bytes);
        let max_rows = avail_bytes / row_bytes;

        let table = &*table_ptr;
        let count = (table.dwNumEntries as usize).min(max_rows);
        let rows = std::slice::from_raw_parts(table.table.as_ptr(), count);
        for r in rows {
            // IF_TYPE_ETHERNET_CSMACD == 6, IF_OPER_STATUS_OPERATIONAL == 5 (or CONNECTED == 4)
            if r.dwType == 6 && r.dwOperStatus.0 >= 4 && r.dwSpeed > 0 {
                let desc_len = (r.dwDescrLen as usize).min(r.bDescr.len());
                let desc = String::from_utf8_lossy(&r.bDescr[..desc_len]).to_lowercase();
                if desc.contains("virtual")
                    || desc.contains("hyper-v")
                    || desc.contains("vpn")
                    || desc.contains("tap-")
                    || desc.contains("bluetooth")
                    || desc.contains("loopback")
                    || desc.contains("vmware")
                    || desc.contains("vbox")
                {
                    continue;
                }
                let mbps = r.dwSpeed / 1_000_000;
                if mbps >= 1000 {
                    let gbps = (mbps as f32) / 1000.0;
                    if (gbps - gbps.round()).abs() < 0.05 {
                        return Some(format!("{} Gbps", gbps.round() as u32));
                    }
                    return Some(format!("{:.1} Gbps", gbps));
                } else if mbps > 0 {
                    return Some(format!("{} Mbps", mbps));
                }
            }
        }
        None
    }
}

/// Returns true if Windows Airplane Mode is currently active.
pub fn query_airplane_mode() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w!(r"SYSTEM\CurrentControlSet\Control\RadioManagement\SystemRadioState"),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut val: u32 = 0;
        let mut sz = std::mem::size_of::<u32>() as u32;
        let ok = RegQueryValueExW(
            hkey,
            w!(""),
            None,
            None,
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut sz),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        ok && val == 1
    }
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
