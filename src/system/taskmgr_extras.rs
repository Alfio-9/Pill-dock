//! Native Windows subsystems for Pill Task Manager:
//! - GPU utilization (PDH) + VRAM usage/budget (DXGI `IDXGIAdapter3`)
//! - Network Port Inspector (`GetExtendedTcpTable` / `GetExtendedUdpTable`, IPv4 + IPv6)
//! - File Lock Inspector via Windows Restart Manager (`RmStartSession` / `RmGetList`)
//! - Process Efficiency Mode (EcoQoS), Suspend/Resume (`NtSuspendProcess`/`NtResumeProcess`),
//!   and Process Tree termination.
//!
//! Zero Registry writes, zero kernel drivers, zero external crates.

use crate::system::taskmgr_engine::{format_ram, terminate_process, ProcessEntry};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{c_void, OsStr};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::{s, w, Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_MORE_DATA, HANDLE, WIN32_ERROR};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter3, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
    DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6TABLE_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
    MIB_UDP6TABLE_OWNER_PID, MIB_UDPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL,
    UDP_TABLE_OWNER_PID,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE,
};
use windows::Win32::System::RestartManager::{
    RmEndSession, RmGetList, RmRegisterResources, RmStartSession, CCH_RM_SESSION_KEY,
    RM_APP_TYPE, RM_PROCESS_INFO,
};
use windows::Win32::System::Threading::{
    OpenProcess, ProcessPowerThrottling, SetPriorityClass, SetProcessInformation,
    IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    PROCESS_SET_INFORMATION, PROCESS_SUSPEND_RESUME,
};

const AF_INET_U32: u32 = 2;
const AF_INET6_U32: u32 = 23;
const PDH_MORE_DATA_STATUS: u32 = 0x8000_07D2;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

type NtProcessHandleFn = unsafe extern "system" fn(HANDLE) -> i32;

// ---------------------------------------------------------------------------
// 1. GPU Utilization (PDH) + VRAM (DXGI)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct GpuSample {
    pub name: String,
    pub util_pct: Option<f32>,
    pub vram_used_bytes: u64,
    pub vram_total_bytes: u64,
}

pub struct GpuProbe {
    adapter: Option<IDXGIAdapter3>,
    adapter_name: String,
    dedicated_vram: u64,
    pdh_query: isize,
    pdh_counter: isize,
    pdh_primed: bool,
    pdh_buf: Vec<u8>,
}

impl GpuProbe {
    pub fn new() -> Self {
        let (adapter, adapter_name, dedicated_vram) = init_dxgi_adapter();
        let (pdh_query, pdh_counter) = init_pdh_gpu_query();
        Self {
            adapter,
            adapter_name,
            dedicated_vram,
            pdh_query,
            pdh_counter,
            pdh_primed: false,
            pdh_buf: Vec::new(),
        }
    }

    pub fn sample(&mut self) -> GpuSample {
        let mut vram_used = 0u64;
        let mut vram_total = self.dedicated_vram;

        if let Some(ad) = &self.adapter {
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            if unsafe { ad.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) }
                .is_ok()
            {
                vram_used = info.CurrentUsage;
                if vram_total == 0 {
                    vram_total = info.Budget;
                }
            }
        }

        let util_pct = self.sample_pdh_gpu_pct();

        GpuSample {
            name: self.adapter_name.clone(),
            util_pct,
            vram_used_bytes: vram_used,
            vram_total_bytes: vram_total,
        }
    }

    fn sample_pdh_gpu_pct(&mut self) -> Option<f32> {
        if self.pdh_query == 0 || self.pdh_counter == 0 {
            return None;
        }
        unsafe {
            if PdhCollectQueryData(self.pdh_query) != 0 {
                return None;
            }
            if !self.pdh_primed {
                self.pdh_primed = true;
                return Some(0.0);
            }

            let mut buf_size = self.pdh_buf.len() as u32;
            let mut item_count = 0u32;
            let mut status = PdhGetFormattedCounterArrayW(
                self.pdh_counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut item_count,
                if buf_size > 0 {
                    Some(self.pdh_buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W)
                } else {
                    None
                },
            );
            if status == PDH_MORE_DATA_STATUS && buf_size > 0 && buf_size <= 4 * 1024 * 1024 {
                self.pdh_buf.resize(buf_size as usize, 0);
                item_count = 0;
                status = PdhGetFormattedCounterArrayW(
                    self.pdh_counter,
                    PDH_FMT_DOUBLE,
                    &mut buf_size,
                    &mut item_count,
                    Some(self.pdh_buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W),
                );
            }
            if status != 0 || item_count == 0 {
                return None;
            }

            let items = std::slice::from_raw_parts(
                self.pdh_buf.as_ptr() as *const PDH_FMT_COUNTERVALUE_ITEM_W,
                item_count as usize,
            );
            // Aggregate per engine type (e.g. 3D, Copy, VideoDecode) and take peak engine load
            let mut engine_totals: HashMap<String, f64> = HashMap::new();
            let mut fallback_sum = 0.0_f64;
            for item in items {
                if item.FmtValue.CStatus != 0 {
                    continue;
                }
                let val = item.FmtValue.Anonymous.doubleValue;
                if !val.is_finite() || val <= 0.0 {
                    continue;
                }
                fallback_sum += val;
                if !item.szName.is_null() {
                    if let Ok(inst) = item.szName.to_string() {
                        if let Some(pos) = inst.find("engtype_") {
                            let key = &inst[pos..];
                            *engine_totals.entry(key.to_string()).or_insert(0.0) += val;
                        }
                    }
                }
            }

            let pct = if !engine_totals.is_empty() {
                engine_totals
                    .values()
                    .copied()
                    .fold(0.0_f64, f64::max)
            } else {
                fallback_sum
            };
            Some(pct.clamp(0.0, 100.0) as f32)
        }
    }
}

impl Drop for GpuProbe {
    fn drop(&mut self) {
        if self.pdh_query != 0 {
            unsafe {
                let _ = PdhCloseQuery(self.pdh_query);
            }
        }
    }
}

fn init_dxgi_adapter() -> (Option<IDXGIAdapter3>, String, u64) {
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return (None, String::new(), 0);
        };
        let mut best: Option<(IDXGIAdapter3, String, u64)> = None;
        let mut idx = 0u32;
        while let Ok(ad1) = factory.EnumAdapters1(idx) {
            idx += 1;
            let Ok(desc) = ad1.GetDesc1() else {
                continue;
            };
            if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
                continue;
            }
            let Ok(ad3) = ad1.cast::<IDXGIAdapter3>() else {
                continue;
            };
            let vram = desc.DedicatedVideoMemory as u64;
            let nul = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..nul])
                .trim()
                .to_string();
            let take = match &best {
                None => true,
                Some((_, _, best_vram)) => vram > *best_vram,
            };
            if take {
                best = Some((ad3, name, vram));
            }
        }
        match best {
            Some((ad, name, vram)) => (Some(ad), name, vram),
            None => (None, String::new(), 0),
        }
    }
}

fn init_pdh_gpu_query() -> (isize, isize) {
    unsafe {
        let mut query = 0isize;
        if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
            return (0, 0);
        }
        let mut counter = 0isize;
        let status = PdhAddEnglishCounterW(
            query,
            w!(r"\GPU Engine(*)\Utilization Percentage"),
            0,
            &mut counter,
        );
        if status != 0 {
            let _ = PdhCloseQuery(query);
            return (0, 0);
        }
        let _ = PdhCollectQueryData(query);
        (query, counter)
    }
}

// ---------------------------------------------------------------------------
// 2. Network & Ports Inspector (GetExtendedTcpTable / GetExtendedUdpTable)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortProto {
    Tcp4,
    Tcp6,
    Udp4,
    Udp6,
}

impl PortProto {
    pub fn label(self) -> &'static str {
        match self {
            Self::Tcp4 => "TCP",
            Self::Tcp6 => "TCP6",
            Self::Udp4 => "UDP",
            Self::Udp6 => "UDP6",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PortEntry {
    pub proto: PortProto,
    pub local_addr: String,
    pub local_port: u16,
    pub remote_addr: String,
    pub remote_port: u16,
    pub state: &'static str,
    pub pid: u32,
    pub process_name: String,
    pub search_blob: String,
}

pub fn list_network_ports(pid_names: &HashMap<u32, String>) -> Vec<PortEntry> {
    let mut out = Vec::with_capacity(128);
    collect_tcp4(pid_names, &mut out);
    collect_tcp6(pid_names, &mut out);
    collect_udp4(pid_names, &mut out);
    collect_udp6(pid_names, &mut out);

    out.sort_by(|a, b| {
        state_rank(a.state)
            .cmp(&state_rank(b.state))
            .then_with(|| a.local_port.cmp(&b.local_port))
            .then_with(|| a.pid.cmp(&b.pid))
    });
    out
}

fn state_rank(state: &str) -> u8 {
    match state {
        "LISTEN" => 0,
        "ESTABLISHED" => 1,
        "UDP" => 2,
        _ => 3,
    }
}

fn tcp_state_name(dw_state: u32) -> &'static str {
    match dw_state {
        1 => "CLOSED",
        2 => "LISTEN",
        3 => "SYN_SENT",
        4 => "SYN_RCVD",
        5 => "ESTABLISHED",
        6 => "FIN_WAIT1",
        7 => "FIN_WAIT2",
        8 => "CLOSE_WAIT",
        9 => "CLOSING",
        10 => "LAST_ACK",
        11 => "TIME_WAIT",
        12 => "DELETE_TCB",
        _ => "OTHER",
    }
}

#[inline]
fn ntohs_from_u32(raw: u32) -> u16 {
    u16::from_be((raw & 0xFFFF) as u16)
}

fn push_port(
    out: &mut Vec<PortEntry>,
    pid_names: &HashMap<u32, String>,
    proto: PortProto,
    local_addr: String,
    local_port: u16,
    remote_addr: String,
    remote_port: u16,
    state: &'static str,
    pid: u32,
) {
    let process_name = pid_names
        .get(&pid)
        .cloned()
        .unwrap_or_else(|| if pid == 0 { "Idle".to_string() } else { format!("PID {}", pid) });
    let search_blob = format!(
        "{} {} {} {} {} {}",
        proto.label(),
        local_port,
        remote_port,
        state,
        pid,
        process_name
    )
    .to_lowercase();
    out.push(PortEntry {
        proto,
        local_addr,
        local_port,
        remote_addr,
        remote_port,
        state,
        pid,
        process_name,
        search_blob,
    });
}

fn collect_tcp4(pid_names: &HashMap<u32, String>, out: &mut Vec<PortEntry>) {
    unsafe {
        let mut size = 0u32;
        let _ = GetExtendedTcpTable(None, &mut size, false, AF_INET_U32, TCP_TABLE_OWNER_PID_ALL, 0);
        if size == 0 || size > 4 * 1024 * 1024 {
            return;
        }
        let mut buf = vec![0u32; (size as usize).div_ceil(4)];
        let mut sz = (buf.len() * 4) as u32;
        if GetExtendedTcpTable(
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut sz,
            false,
            AF_INET_U32,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        ) != 0
        {
            return;
        }
        let table = &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
        let max_rows = (buf.len() * 4).saturating_sub(4) / std::mem::size_of_val(&table.table[0]);
        let count = (table.dwNumEntries as usize).min(max_rows);
        let rows = std::slice::from_raw_parts(table.table.as_ptr(), count);
        for r in rows {
            let local_ip = Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes()).to_string();
            let remote_ip = Ipv4Addr::from(r.dwRemoteAddr.to_ne_bytes()).to_string();
            let lport = ntohs_from_u32(r.dwLocalPort);
            let rport = if r.dwState == 2 { 0 } else { ntohs_from_u32(r.dwRemotePort) };
            push_port(
                out,
                pid_names,
                PortProto::Tcp4,
                local_ip,
                lport,
                remote_ip,
                rport,
                tcp_state_name(r.dwState),
                r.dwOwningPid,
            );
        }
    }
}

fn collect_tcp6(pid_names: &HashMap<u32, String>, out: &mut Vec<PortEntry>) {
    unsafe {
        let mut size = 0u32;
        let _ = GetExtendedTcpTable(None, &mut size, false, AF_INET6_U32, TCP_TABLE_OWNER_PID_ALL, 0);
        if size == 0 || size > 4 * 1024 * 1024 {
            return;
        }
        let mut buf = vec![0u32; (size as usize).div_ceil(4)];
        let mut sz = (buf.len() * 4) as u32;
        if GetExtendedTcpTable(
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut sz,
            false,
            AF_INET6_U32,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        ) != 0
        {
            return;
        }
        let table = &*(buf.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID);
        let max_rows = (buf.len() * 4).saturating_sub(4) / std::mem::size_of_val(&table.table[0]);
        let count = (table.dwNumEntries as usize).min(max_rows);
        let rows = std::slice::from_raw_parts(table.table.as_ptr(), count);
        for r in rows {
            let local_ip = Ipv6Addr::from(r.ucLocalAddr).to_string();
            let remote_ip = Ipv6Addr::from(r.ucRemoteAddr).to_string();
            let lport = ntohs_from_u32(r.dwLocalPort);
            let rport = if r.dwState == 2 { 0 } else { ntohs_from_u32(r.dwRemotePort) };
            push_port(
                out,
                pid_names,
                PortProto::Tcp6,
                local_ip,
                lport,
                remote_ip,
                rport,
                tcp_state_name(r.dwState),
                r.dwOwningPid,
            );
        }
    }
}

fn collect_udp4(pid_names: &HashMap<u32, String>, out: &mut Vec<PortEntry>) {
    unsafe {
        let mut size = 0u32;
        let _ = GetExtendedUdpTable(None, &mut size, false, AF_INET_U32, UDP_TABLE_OWNER_PID, 0);
        if size == 0 || size > 4 * 1024 * 1024 {
            return;
        }
        let mut buf = vec![0u32; (size as usize).div_ceil(4)];
        let mut sz = (buf.len() * 4) as u32;
        if GetExtendedUdpTable(
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut sz,
            false,
            AF_INET_U32,
            UDP_TABLE_OWNER_PID,
            0,
        ) != 0
        {
            return;
        }
        let table = &*(buf.as_ptr() as *const MIB_UDPTABLE_OWNER_PID);
        let max_rows = (buf.len() * 4).saturating_sub(4) / std::mem::size_of_val(&table.table[0]);
        let count = (table.dwNumEntries as usize).min(max_rows);
        let rows = std::slice::from_raw_parts(table.table.as_ptr(), count);
        for r in rows {
            let local_ip = Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes()).to_string();
            push_port(
                out,
                pid_names,
                PortProto::Udp4,
                local_ip,
                ntohs_from_u32(r.dwLocalPort),
                "*".to_string(),
                0,
                "UDP",
                r.dwOwningPid,
            );
        }
    }
}

fn collect_udp6(pid_names: &HashMap<u32, String>, out: &mut Vec<PortEntry>) {
    unsafe {
        let mut size = 0u32;
        let _ = GetExtendedUdpTable(None, &mut size, false, AF_INET6_U32, UDP_TABLE_OWNER_PID, 0);
        if size == 0 || size > 4 * 1024 * 1024 {
            return;
        }
        let mut buf = vec![0u32; (size as usize).div_ceil(4)];
        let mut sz = (buf.len() * 4) as u32;
        if GetExtendedUdpTable(
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut sz,
            false,
            AF_INET6_U32,
            UDP_TABLE_OWNER_PID,
            0,
        ) != 0
        {
            return;
        }
        let table = &*(buf.as_ptr() as *const MIB_UDP6TABLE_OWNER_PID);
        let max_rows = (buf.len() * 4).saturating_sub(4) / std::mem::size_of_val(&table.table[0]);
        let count = (table.dwNumEntries as usize).min(max_rows);
        let rows = std::slice::from_raw_parts(table.table.as_ptr(), count);
        for r in rows {
            let local_ip = Ipv6Addr::from(r.ucLocalAddr).to_string();
            push_port(
                out,
                pid_names,
                PortProto::Udp6,
                local_ip,
                ntohs_from_u32(r.dwLocalPort),
                "*".to_string(),
                0,
                "UDP",
                r.dwOwningPid,
            );
        }
    }
}

// ---------------------------------------------------------------------------
// 3. File Lock Inspector via Windows Restart Manager (Zero kernel drivers!)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct FileLockOwner {
    pub pid: u32,
    pub app_name: String,
    pub kind_label: &'static str,
}

pub fn query_file_locks(file_path: &str) -> Result<Vec<FileLockOwner>, String> {
    if file_path.is_empty() {
        return Err("Percorso file vuoto".to_string());
    }
    let wide_path: Vec<u16> = OsStr::new(file_path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut session_handle = 0u32;
        let mut session_key = [0u16; (CCH_RM_SESSION_KEY as usize) + 1];
        let err = RmStartSession(&mut session_handle, 0, PWSTR(session_key.as_mut_ptr()));
        if err != WIN32_ERROR(0) {
            return Err(format!("Restart Manager non disponibile (codice {})", err.0));
        }

        let files = [PCWSTR(wide_path.as_ptr())];
        let reg_err = RmRegisterResources(session_handle, Some(&files), None, None);
        if reg_err != WIN32_ERROR(0) {
            let _ = RmEndSession(session_handle);
            return Err(format!("Impossibile ispezionare il file (codice {})", reg_err.0));
        }

        let mut needed = 0u32;
        let mut count = 0u32;
        let mut reason = 0u32;
        let list_err = RmGetList(session_handle, &mut needed, &mut count, None, &mut reason);

        let mut owners = Vec::new();
        if list_err == ERROR_MORE_DATA && needed > 0 {
            let mut infos = vec![RM_PROCESS_INFO::default(); needed as usize];
            count = needed;
            let err2 = RmGetList(
                session_handle,
                &mut needed,
                &mut count,
                Some(infos.as_mut_ptr()),
                &mut reason,
            );
            if err2 == WIN32_ERROR(0) {
                let mut seen_pids = HashSet::new();
                for info in infos.iter().take(count as usize) {
                    let pid = info.Process.dwProcessId;
                    if !seen_pids.insert(pid) {
                        continue;
                    }
                    let nul = info
                        .strAppName
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(info.strAppName.len());
                    let app_name = String::from_utf16_lossy(&info.strAppName[..nul])
                        .trim()
                        .to_string();
                    let kind_label = match info.ApplicationType {
                        RM_APP_TYPE(1) => "App",
                        RM_APP_TYPE(2) => "Finestra",
                        RM_APP_TYPE(3) => "Servizio",
                        RM_APP_TYPE(4) => "Esplora File",
                        RM_APP_TYPE(5) => "Console",
                        RM_APP_TYPE(6_i32..=i32::MAX) => "Sistema",
                        _ => "Processo",
                    };
                    owners.push(FileLockOwner {
                        pid,
                        app_name: if app_name.is_empty() {
                            format!("PID {}", pid)
                        } else {
                            app_name
                        },
                        kind_label,
                    });
                }
            }
        }

        let _ = RmEndSession(session_handle);
        Ok(owners)
    }
}

// ---------------------------------------------------------------------------
// 4. EcoQoS (Efficiency Mode), Suspend/Resume, Process Tree Termination
// ---------------------------------------------------------------------------

/// Enables or disables Windows 11 Efficiency Mode (EcoQoS) via `ProcessPowerThrottling`
/// combined with Idle/Normal priority class.
pub fn set_eco_mode(pid: u32, enable: bool) -> bool {
    if pid <= 4 || pid == std::process::id() {
        return false;
    }
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SET_INFORMATION, false, pid) else {
            return false;
        };
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: if enable {
                PROCESS_POWER_THROTTLING_EXECUTION_SPEED
            } else {
                0
            },
        };
        let ok_throttle = SetProcessInformation(
            h,
            ProcessPowerThrottling,
            &state as *const _ as *const c_void,
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
        .is_ok();
        let prio = if enable {
            IDLE_PRIORITY_CLASS
        } else {
            NORMAL_PRIORITY_CLASS
        };
        let ok_prio = SetPriorityClass(h, prio).is_ok();
        let _ = CloseHandle(h);
        ok_throttle || ok_prio
    }
}

/// Suspends or resumes a user process via native `NtSuspendProcess` / `NtResumeProcess`.
/// Refuses system PIDs (`<= 4`) and self-PID so the UI cannot freeze itself.
pub fn set_process_suspended(pid: u32, suspend: bool) -> bool {
    if pid <= 4 || pid == std::process::id() {
        return false;
    }
    unsafe {
        let Ok(ntdll) = GetModuleHandleW(w!("ntdll.dll")) else {
            return false;
        };
        let sym = if suspend {
            s!("NtSuspendProcess")
        } else {
            s!("NtResumeProcess")
        };
        let Some(proc) = GetProcAddress(ntdll, sym) else {
            return false;
        };
        let func: NtProcessHandleFn = std::mem::transmute(proc);
        let Ok(h) = OpenProcess(PROCESS_SUSPEND_RESUME, false, pid) else {
            return false;
        };
        let status = func(h);
        let _ = CloseHandle(h);
        status >= 0
    }
}

/// Collects all descendant PIDs of `root_pid` in O(N) using a parent->children adjacency map
/// and terminates them bottom-up (children first, then root).
pub fn collect_process_tree_pids(root_pid: u32, all_procs: &[ProcessEntry]) -> Vec<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for p in all_procs {
        if p.pid != p.ppid {
            children.entry(p.ppid).or_default().push(p.pid);
        }
    }
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    let mut order = Vec::new();
    visited.insert(root_pid);
    queue.push_back(root_pid);
    while let Some(cur) = queue.pop_front() {
        order.push(cur);
        if let Some(kids) = children.get(&cur) {
            for &k in kids {
                if visited.insert(k) {
                    queue.push_back(k);
                }
            }
        }
    }
    // Reverse so leaf children are terminated before parents (prevents auto-respawn)
    order.reverse();
    order
}

pub fn terminate_process_tree(root_pid: u32, all_procs: &[ProcessEntry]) -> (usize, usize) {
    let pids = collect_process_tree_pids(root_pid, all_procs);
    let mut killed = 0usize;
    let mut failed = 0usize;
    for pid in pids {
        if pid <= 4 || pid == std::process::id() {
            continue;
        }
        if terminate_process(pid) {
            killed += 1;
        } else {
            failed += 1;
        }
    }
    (killed, failed)
}

// ---------------------------------------------------------------------------
// 5. Ask Agy (Read-Only Interactive Process Explanation via Antigravity CLI)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct AgyProcessContext {
    pub name: String,
    pub exe_path: String,
    pub pid: u32,
    pub ppid: u32,
    pub cpu_pct: f32,
    pub ram_bytes: u64,
    pub threads: u32,
    pub status: String,
    pub priority: String,
    pub group_instances: Option<usize>,
}

/// Builds the strictly read-only Italian prompt sent to `agy --mode plan -i`.
pub fn build_agy_process_prompt(ctx: &AgyProcessContext) -> String {
    let exe_display = if ctx.exe_path.trim().is_empty() {
        "Non accessibile / processo di sistema"
    } else {
        ctx.exe_path.trim()
    };
    let ram_str = format_ram(ctx.ram_bytes);
    let group_line = match ctx.group_instances {
        Some(n) if n > 1 => format!(
            "\n- Istanze nel gruppo: {} (CPU/RAM/Thread sommati sull'intero gruppo)",
            n
        ),
        _ => String::new(),
    };

    format!(
        "Spiegami questo processo Windows in modo chiaro e conciso (SOLO INFORMAZIONI — NON modificare, terminare, sospendere o eseguire alcun comando su questo processo né toccare file di sistema):\n\n\
         - Processo: {name}\n\
         - Percorso: {exe}\n\
         - PID / PPID: {pid} / {ppid}\n\
         - Risorse attuali: CPU {cpu:.1}%, RAM {ram}, Thread {threads}{group}\n\
         - Stato / Priorità: {status} / {priority}\n\n\
         Dimmi in italiano:\n\
         1. Cos'è e a cosa serve (quale programma o componente di Windows lo installa).\n\
         2. Se è legittimo/normale (controlla se il percorso è coerente col nome del processo).\n\
         3. Se l'uso attuale di CPU/RAM è normale.\n\
         4. Se si può chiudere in sicurezza o mettere in Modalità Eco, e cosa succede se lo termino.",
        name = ctx.name,
        exe = exe_display,
        pid = ctx.pid,
        ppid = ctx.ppid,
        cpu = ctx.cpu_pct,
        ram = ram_str,
        threads = ctx.threads,
        group = group_line,
        status = ctx.status,
        priority = ctx.priority,
    )
}

/// Resolves the working directory for `agy`: prefers `C:\Agy`, then `%USERPROFILE%`, then cwd.
pub fn resolve_agy_working_dir() -> PathBuf {
    let preferred = Path::new(r"C:\Agy");
    if preferred.is_dir() {
        return preferred.to_path_buf();
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let p = PathBuf::from(profile);
        if p.is_dir() {
            return p;
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Searches `PATH` directly (without spawning a shell) for `<name>.exe`, `.cmd`, `.bat`, or `<name>`.
pub fn find_executable_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let candidates = [
        format!("{}.exe", name),
        format!("{}.cmd", name),
        format!("{}.bat", name),
        name.to_string(),
    ];
    for dir in std::env::split_paths(&path_var) {
        for cand in &candidates {
            let full = dir.join(cand);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

/// Windows Terminal treats `;` as a subcommand delimiter; escape literal semicolons for `wt.exe`.
fn escape_wt_arg(arg: &str) -> String {
    if arg.contains(';') {
        arg.replace(';', r"\;")
    } else {
        arg.to_string()
    }
}

/// Opens an interactive read-only Antigravity CLI (`agy --mode plan -i`) terminal explaining
/// the selected process. Never modifies the target process, Registry, or system files.
pub fn launch_agy_process_info(ctx: &AgyProcessContext) -> Result<(), String> {
    let Some(agy_path) = find_executable_in_path("agy") else {
        return Err("Antigravity CLI (agy) non trovato nel PATH".to_string());
    };

    let work_dir = resolve_agy_working_dir();
    let prompt = build_agy_process_prompt(ctx);

    // Primary path: Windows Terminal (`wt.exe -d <dir> agy --mode plan -i <prompt>`)
    if let Some(wt_path) = find_executable_in_path("wt") {
        let dir_str = work_dir.to_string_lossy().to_string();
        let wt_prompt = escape_wt_arg(&prompt);
        let wt_spawn = Command::new(&wt_path)
            .arg("-d")
            .arg(&dir_str)
            .arg("agy")
            .arg("--mode")
            .arg("plan")
            .arg("-i")
            .arg(&wt_prompt)
            .spawn();
        if wt_spawn.is_ok() {
            return Ok(());
        }
    }

    // Fallback: direct `agy` executable in a fresh console window (zero cmd.exe shell)
    Command::new(&agy_path)
        .current_dir(&work_dir)
        .args(["--mode", "plan", "-i", &prompt])
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(|_| ())
        .map_err(|_| "Impossibile avviare Antigravity CLI (agy)".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_proc(pid: u32, ppid: u32) -> ProcessEntry {
        ProcessEntry {
            pid,
            ppid,
            name: format!("p{}", pid),
            name_lower: format!("p{}", pid),
            exe_path: String::new(),
            cpu_pct: 0.0,
            ram_bytes: 0,
            threads: 1,
            base_priority: 8,
        }
    }

    #[test]
    fn process_tree_collects_leaves_before_parents_and_handles_cycles() {
        let procs = vec![
            mk_proc(10, 1),
            mk_proc(20, 10),
            mk_proc(21, 10),
            mk_proc(30, 20),
            mk_proc(99, 99), // self-parent edge case
        ];
        let tree = collect_process_tree_pids(10, &procs);
        assert_eq!(tree.len(), 4);
        assert_eq!(*tree.last().unwrap(), 10);
        assert_eq!(tree[0], 30);
    }

    #[test]
    fn ntohs_converts_network_byte_order_port() {
        assert_eq!(ntohs_from_u32(80u16.to_be() as u32), 80);
        assert_eq!(ntohs_from_u32(8080u16.to_be() as u32), 8080);
        assert_eq!(ntohs_from_u32(443u16.to_be() as u32), 443);
    }

    #[test]
    fn agy_prompt_handles_single_system_process_and_group_totals() {
        let sys_ctx = AgyProcessContext {
            name: "dwm.exe".to_string(),
            exe_path: String::new(),
            pid: 1200,
            ppid: 800,
            cpu_pct: 1.4,
            ram_bytes: 96 * 1024 * 1024,
            threads: 18,
            status: "In esecuzione".to_string(),
            priority: "Alta".to_string(),
            group_instances: None,
        };
        let p_sys = build_agy_process_prompt(&sys_ctx);
        assert!(p_sys.contains("SOLO INFORMAZIONI"));
        assert!(p_sys.contains("Non accessibile / processo di sistema"));
        assert!(!p_sys.contains("Istanze nel gruppo"));

        let grp_ctx = AgyProcessContext {
            name: "chrome.exe".to_string(),
            exe_path: r"C:\Program Files\Google\Chrome\Application\chrome.exe".to_string(),
            pid: 4200,
            ppid: 1000,
            cpu_pct: 12.5,
            ram_bytes: 1024 * 1024 * 1024,
            threads: 240,
            status: "EcoQoS attivo".to_string(),
            priority: "Normale".to_string(),
            group_instances: Some(14),
        };
        let p_grp = build_agy_process_prompt(&grp_ctx);
        assert!(p_grp.contains("Istanze nel gruppo: 14"));
        assert!(p_grp.contains("CPU 12.5%"));
    }

    #[test]
    fn escape_wt_arg_escapes_semicolons_only() {
        assert_eq!(escape_wt_arg("abc;def"), r"abc\;def");
        assert_eq!(escape_wt_arg("clean text"), "clean text");
    }
}
