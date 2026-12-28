//! Ultra-low-overhead native Windows process & performance telemetry engine.
//!
//! Design goals:
//! - 1 single `NtQuerySystemInformation(SystemProcessInformation)` syscall per tick
//!   for all processes (PID, ImageName, CPU time, WorkingSet RAM, threads, I/O bytes).
//! - ZERO `OpenProcess` calls in steady-state ticks: executable paths are resolved once
//!   per `(pid, create_time)` and cached.
//! - ZERO Registry writes, ZERO kernel drivers, ZERO default UAC elevation.
//! - Dedicated background worker sleeps on a `Condvar` when paused or minimized (0% CPU).

use crate::system::sys_monitor::{compute_net_rx_tx_delta, read_net_counters};
use crate::system::taskmgr_extras::{list_network_ports, GpuProbe, PortEntry};
use crate::system::windows_tracker::launch_app;
use std::collections::HashMap;
use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{s, w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, GlobalFree, FILETIME, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetSystemTimes, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    SetPriorityClass, TerminateProcess, BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS,
    NORMAL_PRIORITY_CLASS, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_INFORMATION, PROCESS_TERMINATE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL};

pub const HISTORY_LEN: usize = 60;
const SYSTEM_PROCESS_INFORMATION_CLASS: u32 = 5;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
const CF_UNICODETEXT: u32 = 13;

type NtQuerySystemInformationFn = unsafe extern "system" fn(
    system_information_class: u32,
    system_information: *mut c_void,
    system_information_length: u32,
    return_length: *mut u32,
) -> i32;

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    #[cfg(target_pointer_width = "64")]
    _pad: u32,
    buffer: *const u16,
}

#[repr(C)]
struct SystemProcessInformation {
    next_entry_offset: u32,
    number_of_threads: u32,
    working_set_private_size: i64,
    hard_fault_count: u32,
    number_of_threads_high_watermark: u32,
    cycle_time: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UnicodeString,
    base_priority: i32,
    #[cfg(target_pointer_width = "64")]
    _pad2: u32,
    unique_process_id: usize,
    inherited_from_unique_process_id: usize,
    handle_count: u32,
    session_id: u32,
    unique_process_key: usize,
    peak_virtual_size: usize,
    virtual_size: usize,
    page_fault_count: u32,
    #[cfg(target_pointer_width = "64")]
    _pad3: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_page_count: usize,
    read_operation_count: i64,
    write_operation_count: i64,
    other_operation_count: i64,
    read_transfer_count: i64,
    write_transfer_count: i64,
    other_transfer_count: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RefreshRate {
    Fast500ms,
    #[default]
    Normal1s,
    Slow2s,
    Paused,
}

impl RefreshRate {
    pub fn duration(self) -> Option<Duration> {
        match self {
            Self::Fast500ms => Some(Duration::from_millis(500)),
            Self::Normal1s => Some(Duration::from_secs(1)),
            Self::Slow2s => Some(Duration::from_secs(2)),
            Self::Paused => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Fast500ms => "0.5s",
            Self::Normal1s => "1s",
            Self::Slow2s => "2s",
            Self::Paused => "Pausa",
        }
    }

    pub const ALL: [RefreshRate; 4] = [
        RefreshRate::Fast500ms,
        RefreshRate::Normal1s,
        RefreshRate::Slow2s,
        RefreshRate::Paused,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ProcessPriority {
    BelowNormal,
    #[default]
    Normal,
    High,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollectorMode {
    Processes,
    Performance,
    NetPorts,
}

#[derive(Clone, Debug)]
pub struct ProcessEntry {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub name_lower: String,
    pub exe_path: String,
    pub cpu_pct: f32,
    pub ram_bytes: u64,
    pub threads: u32,
    pub base_priority: i32,
}

#[derive(Clone, Debug)]
pub struct HistoryRing {
    data: [f32; HISTORY_LEN],
    head: usize,
    len: usize,
}

impl Default for HistoryRing {
    fn default() -> Self {
        Self {
            data: [0.0; HISTORY_LEN],
            head: 0,
            len: 0,
        }
    }
}

impl HistoryRing {
    pub fn push(&mut self, value: f32) {
        self.data[self.head] = value;
        self.head = (self.head + 1) % HISTORY_LEN;
        if self.len < HISTORY_LEN {
            self.len += 1;
        }
    }

    /// Writes samples oldest-to-newest into `out` and returns the valid slice.
    pub fn ordered<'a>(&self, out: &'a mut [f32; HISTORY_LEN]) -> &'a [f32] {
        let n = self.len;
        if n == 0 {
            return &out[..0];
        }
        let start = if n < HISTORY_LEN { 0 } else { self.head };
        for i in 0..n {
            out[i] = self.data[(start + i) % HISTORY_LEN];
        }
        &out[..n]
    }
}

#[derive(Clone, Debug, Default)]
pub struct TaskMgrSnapshot {
    pub processes: Vec<ProcessEntry>,
    pub process_count: usize,
    pub thread_count: u32,
    pub cpu_pct: f32,
    pub ram_pct: f32,
    pub ram_used_bytes: u64,
    pub ram_total_bytes: u64,
    pub disk_read_bps: f64,
    pub disk_write_bps: f64,
    pub net_rx_bps: f64,
    pub net_tx_bps: f64,
    pub gpu_name: String,
    pub gpu_pct: Option<f32>,
    pub vram_used_bytes: u64,
    pub vram_total_bytes: u64,
    pub cpu_history: HistoryRing,
    pub ram_history: HistoryRing,
    pub disk_history: HistoryRing,
    pub net_history: HistoryRing,
    pub gpu_history: HistoryRing,
    pub ports: Vec<PortEntry>,
}

struct WorkerControl {
    rate: RefreshRate,
    mode: CollectorMode,
    minimized: bool,
    stop: bool,
    force_refresh: bool,
}

pub struct TaskMgrEngine {
    ctrl: Arc<(Mutex<WorkerControl>, Condvar)>,
    latest: Arc<Mutex<Arc<TaskMgrSnapshot>>>,
}

impl TaskMgrEngine {
    pub fn start(notify_hwnd: HWND, notify_msg: u32) -> Self {
        let ctrl = Arc::new((
            Mutex::new(WorkerControl {
                rate: RefreshRate::Normal1s,
                mode: CollectorMode::Processes,
                minimized: false,
                stop: false,
                force_refresh: true,
            }),
            Condvar::new(),
        ));
        let latest = Arc::new(Mutex::new(Arc::new(TaskMgrSnapshot::default())));

        let ctrl_bg = Arc::clone(&ctrl);
        let latest_bg = Arc::clone(&latest);
        let hwnd_raw = notify_hwnd.0 as isize;

        let _ = thread::Builder::new()
            .name("pill-taskmgr-poller".to_string())
            .spawn(move || {
                let mut collector = TelemetryCollector::new();
                // Prime baseline counters so the first visible sample has accurate deltas after ~120ms.
                let initial = Arc::new(collector.collect(CollectorMode::Processes));
                if let Ok(mut guard) = latest_bg.lock() {
                    *guard = initial;
                }
                post_notify(hwnd_raw, notify_msg);
                thread::sleep(Duration::from_millis(140));

                loop {
                    let cur_mode = ctrl_bg
                        .0
                        .lock()
                        .map(|s| s.mode)
                        .unwrap_or(CollectorMode::Processes);
                    let snap = Arc::new(collector.collect(cur_mode));
                    if let Ok(mut guard) = latest_bg.lock() {
                        *guard = snap;
                    }
                    post_notify(hwnd_raw, notify_msg);

                    let (lock, cv) = &*ctrl_bg;
                    let Ok(mut state) = lock.lock() else {
                        break;
                    };
                    if state.stop {
                        break;
                    }
                    state.force_refresh = false;

                    // Sleep indefinitely while minimized or paused (0.0% CPU).
                    loop {
                        if state.stop {
                            return;
                        }
                        if state.force_refresh {
                            state.force_refresh = false;
                            break;
                        }
                        if state.minimized || state.rate == RefreshRate::Paused {
                            let Ok(g) = cv.wait(state) else {
                                return;
                            };
                            state = g;
                            continue;
                        }
                        let wait_dur = state.rate.duration().unwrap_or(Duration::from_secs(1));
                        let Ok((g, timeout_res)) = cv.wait_timeout(state, wait_dur) else {
                            return;
                        };
                        state = g;
                        if timeout_res.timed_out() || state.force_refresh {
                            state.force_refresh = false;
                            break;
                        }
                    }
                }
            });

        Self { ctrl, latest }
    }

    /// O(1) snapshot retrieval — returns a shared `Arc` without cloning process vectors.
    pub fn snapshot(&self) -> Arc<TaskMgrSnapshot> {
        self.latest
            .lock()
            .map(|g| Arc::clone(&g))
            .unwrap_or_else(|_| Arc::new(TaskMgrSnapshot::default()))
    }

    pub fn set_mode(&self, mode: CollectorMode) {
        let (lock, cv) = &*self.ctrl;
        if let Ok(mut st) = lock.lock() {
            if st.mode != mode {
                st.mode = mode;
                if st.rate != RefreshRate::Paused && !st.minimized {
                    st.force_refresh = true;
                }
                cv.notify_one();
            }
        }
    }

    pub fn set_refresh_rate(&self, rate: RefreshRate) {
        let (lock, cv) = &*self.ctrl;
        if let Ok(mut st) = lock.lock() {
            st.rate = rate;
            if rate != RefreshRate::Paused {
                st.force_refresh = true;
            }
            cv.notify_one();
        }
    }

    pub fn set_minimized(&self, minimized: bool) {
        let (lock, cv) = &*self.ctrl;
        if let Ok(mut st) = lock.lock() {
            let was_min = st.minimized;
            st.minimized = minimized;
            if was_min && !minimized && st.rate != RefreshRate::Paused {
                st.force_refresh = true;
            }
            cv.notify_one();
        }
    }

    pub fn request_immediate_refresh(&self) {
        let (lock, cv) = &*self.ctrl;
        if let Ok(mut st) = lock.lock() {
            st.force_refresh = true;
            cv.notify_one();
        }
    }
}

impl Drop for TaskMgrEngine {
    fn drop(&mut self) {
        let (lock, cv) = &*self.ctrl;
        if let Ok(mut st) = lock.lock() {
            st.stop = true;
            cv.notify_one();
        }
    }
}

fn post_notify(hwnd_raw: isize, msg: u32) {
    if hwnd_raw != 0 {
        unsafe {
            let _ = PostMessageW(
                HWND(hwnd_raw as *mut c_void),
                msg,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

struct TelemetryCollector {
    nt_query: Option<NtQuerySystemInformationFn>,
    raw_buf: Vec<u8>,
    prev_sys_idle: u64,
    prev_sys_total: u64,
    prev_proc_cpu: HashMap<(u32, i64), u64>,
    prev_proc_io: HashMap<(u32, i64), (u64, u64)>,
    exe_cache: HashMap<(u32, i64), String>,
    prev_net: HashMap<u32, (u32, u32)>,
    gpu_probe: Option<GpuProbe>,
    last_time: Option<Instant>,
    cpu_history: HistoryRing,
    ram_history: HistoryRing,
    disk_history: HistoryRing,
    net_history: HistoryRing,
    gpu_history: HistoryRing,
}

impl TelemetryCollector {
    fn new() -> Self {
        Self {
            nt_query: resolve_nt_query_system_information(),
            raw_buf: vec![0u8; 256 * 1024],
            prev_sys_idle: 0,
            prev_sys_total: 0,
            prev_proc_cpu: HashMap::with_capacity(256),
            prev_proc_io: HashMap::with_capacity(256),
            exe_cache: HashMap::with_capacity(256),
            prev_net: HashMap::new(),
            gpu_probe: None,
            last_time: None,
            cpu_history: HistoryRing::default(),
            ram_history: HistoryRing::default(),
            disk_history: HistoryRing::default(),
            net_history: HistoryRing::default(),
            gpu_history: HistoryRing::default(),
        }
    }

    fn collect(&mut self, mode: CollectorMode) -> TaskMgrSnapshot {
        let now = Instant::now();
        let dt_secs = self
            .last_time
            .map(|t| now.duration_since(t).as_secs_f64().max(0.05))
            .unwrap_or(0.0);
        self.last_time = Some(now);

        // 1. System-wide CPU time delta
        let mut sys_total_delta: u64 = 0;
        let mut cpu_pct: f32 = 0.0;
        let mut idle_ft = FILETIME::default();
        let mut kernel_ft = FILETIME::default();
        let mut user_ft = FILETIME::default();
        if unsafe { GetSystemTimes(Some(&mut idle_ft), Some(&mut kernel_ft), Some(&mut user_ft)) }
            .is_ok()
        {
            let idle = ft_to_u64(idle_ft);
            let total = ft_to_u64(kernel_ft).saturating_add(ft_to_u64(user_ft));
            if self.prev_sys_total > 0 && total > self.prev_sys_total {
                let d_idle = idle.saturating_sub(self.prev_sys_idle);
                let d_total = total.saturating_sub(self.prev_sys_total);
                sys_total_delta = d_total;
                let busy = d_total.saturating_sub(d_idle);
                cpu_pct = ((busy as f64 / d_total as f64) * 100.0).clamp(0.0, 100.0) as f32;
            }
            self.prev_sys_idle = idle;
            self.prev_sys_total = total;
        }

        // 2. System RAM via GlobalMemoryStatusEx
        let mut ram_pct = 0.0_f32;
        let mut ram_used_bytes = 0u64;
        let mut ram_total_bytes = 0u64;
        let mut ms = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_ok() {
            ram_total_bytes = ms.ullTotalPhys;
            ram_used_bytes = ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys);
            ram_pct = if ram_total_bytes > 0 {
                ((ram_used_bytes as f64 / ram_total_bytes as f64) * 100.0).clamp(0.0, 100.0) as f32
            } else {
                ms.dwMemoryLoad as f32
            };
        }

        // 3. Network RX / TX (only sampled on Performance tab to save CPU)
        let (net_rx_bps, net_tx_bps) = if mode == CollectorMode::Performance {
            let curr_net = read_net_counters();
            let rates = if dt_secs > 0.0 && !self.prev_net.is_empty() {
                let (rx, tx) = compute_net_rx_tx_delta(&self.prev_net, &curr_net);
                (rx as f64 / dt_secs, tx as f64 / dt_secs)
            } else {
                (0.0, 0.0)
            };
            self.prev_net = curr_net;
            rates
        } else {
            self.prev_net.clear();
            (0.0, 0.0)
        };

        // 3b. GPU + VRAM (lazy-initialized on Performance tab, released immediately when leaving it)
        let gpu_sample = if mode == CollectorMode::Performance {
            self.gpu_probe.get_or_insert_with(GpuProbe::new).sample()
        } else {
            if self.gpu_probe.is_some() {
                self.gpu_probe = None;
            }
            Default::default()
        };

        // 4. All processes + Disk I/O in ONE NtQuerySystemInformation call
        let mut processes = Vec::with_capacity(self.prev_proc_cpu.len().max(128));
        let mut next_cpu_map = HashMap::with_capacity(256);
        let mut next_io_map = HashMap::with_capacity(256);
        let mut next_exe_cache = HashMap::with_capacity(256);
        let mut total_threads: u32 = 0;
        let mut disk_read_delta: u64 = 0;
        let mut disk_write_delta: u64 = 0;

        if self.query_process_buffer() {
            let mut offset = 0usize;
            let buf_len = self.raw_buf.len();
            let struct_sz = std::mem::size_of::<SystemProcessInformation>();

            while offset + struct_sz <= buf_len {
                let info = unsafe {
                    &*(self.raw_buf.as_ptr().add(offset) as *const SystemProcessInformation)
                };
                let pid = info.unique_process_id as u32;
                let create_time = info.create_time;
                total_threads = total_threads.saturating_add(info.number_of_threads);

                let proc_cpu = (info.kernel_time.max(0) as u64)
                    .saturating_add(info.user_time.max(0) as u64);
                let read_bytes = info.read_transfer_count.max(0) as u64;
                let write_bytes = info.write_transfer_count.max(0) as u64;
                let key = (pid, create_time);

                if pid != 0 {
                    let p_cpu_pct = if sys_total_delta > 0 {
                        if let Some(&prev) = self.prev_proc_cpu.get(&key) {
                            let d = proc_cpu.saturating_sub(prev);
                            ((d as f64 / sys_total_delta as f64) * 100.0).clamp(0.0, 100.0) as f32
                        } else {
                            0.0
                        }
                    } else {
                        0.0
                    };

                    if let Some(&(pr, pw)) = self.prev_proc_io.get(&key) {
                        disk_read_delta =
                            disk_read_delta.saturating_add(read_bytes.saturating_sub(pr));
                        disk_write_delta =
                            disk_write_delta.saturating_add(write_bytes.saturating_sub(pw));
                    }

                    next_cpu_map.insert(key, proc_cpu);
                    next_io_map.insert(key, (read_bytes, write_bytes));

                    let name = read_unicode_string(&info.image_name)
                        .unwrap_or_else(|| if pid == 4 { "System".to_string() } else { format!("PID {}", pid) });
                    let name_lower = name.to_lowercase();

                    let exe_path = if let Some(cached) = self.exe_cache.remove(&key) {
                        cached
                    } else if pid > 4 {
                        query_exe_path_once(pid).unwrap_or_default()
                    } else {
                        String::new()
                    };
                    next_exe_cache.insert(key, exe_path.clone());

                    // Use private working set when available, fallback to WorkingSetSize
                    let ram_bytes = if info.working_set_private_size > 0 {
                        info.working_set_private_size as u64
                    } else {
                        info.working_set_size as u64
                    };

                    processes.push(ProcessEntry {
                        pid,
                        ppid: info.inherited_from_unique_process_id as u32,
                        name,
                        name_lower,
                        exe_path,
                        cpu_pct: p_cpu_pct,
                        ram_bytes,
                        threads: info.number_of_threads,
                        base_priority: info.base_priority,
                    });
                }

                if info.next_entry_offset == 0 {
                    break;
                }
                let next_off = offset.saturating_add(info.next_entry_offset as usize);
                if next_off <= offset {
                    break;
                }
                offset = next_off;
            }
        }

        self.prev_proc_cpu = next_cpu_map;
        self.prev_proc_io = next_io_map;
        self.exe_cache = next_exe_cache;

        let (disk_read_bps, disk_write_bps) = if dt_secs > 0.0 {
            (
                disk_read_delta as f64 / dt_secs,
                disk_write_delta as f64 / dt_secs,
            )
        } else {
            (0.0, 0.0)
        };

        if dt_secs > 0.0 {
            self.cpu_history.push(cpu_pct);
            self.ram_history.push(ram_pct);
            self.disk_history
                .push(((disk_read_bps + disk_write_bps) / (1024.0 * 1024.0)) as f32);
            if mode == CollectorMode::Performance {
                self.net_history
                    .push(((net_rx_bps + net_tx_bps) / 1024.0) as f32);
                if let Some(gp) = gpu_sample.util_pct {
                    self.gpu_history.push(gp);
                }
            }
        }

        // 5. Network ports (sampled ONLY when NetPorts tab is active — 0 overhead elsewhere!)
        let ports = if mode == CollectorMode::NetPorts {
            let mut pid_names = HashMap::with_capacity(processes.len());
            for p in &processes {
                pid_names.insert(p.pid, p.name.clone());
            }
            list_network_ports(&pid_names)
        } else {
            Vec::new()
        };

        let process_count = processes.len();
        TaskMgrSnapshot {
            processes,
            process_count,
            thread_count: total_threads,
            cpu_pct,
            ram_pct,
            ram_used_bytes,
            ram_total_bytes,
            disk_read_bps,
            disk_write_bps,
            net_rx_bps,
            net_tx_bps,
            gpu_name: gpu_sample.name,
            gpu_pct: gpu_sample.util_pct,
            vram_used_bytes: gpu_sample.vram_used_bytes,
            vram_total_bytes: gpu_sample.vram_total_bytes,
            cpu_history: self.cpu_history.clone(),
            ram_history: self.ram_history.clone(),
            disk_history: self.disk_history.clone(),
            net_history: self.net_history.clone(),
            gpu_history: self.gpu_history.clone(),
            ports,
        }
    }

    fn query_process_buffer(&mut self) -> bool {
        let Some(nt_query) = self.nt_query else {
            return false;
        };
        for _ in 0..5 {
            let mut needed = 0u32;
            let status = unsafe {
                nt_query(
                    SYSTEM_PROCESS_INFORMATION_CLASS,
                    self.raw_buf.as_mut_ptr() as *mut c_void,
                    self.raw_buf.len() as u32,
                    &mut needed,
                )
            };
            if status >= 0 {
                return true;
            }
            if status == STATUS_INFO_LENGTH_MISMATCH {
                let target = (needed as usize).max(self.raw_buf.len() * 2) + 64 * 1024;
                self.raw_buf.resize(target.min(16 * 1024 * 1024), 0);
            } else {
                return false;
            }
        }
        false
    }
}

fn resolve_nt_query_system_information() -> Option<NtQuerySystemInformationFn> {
    unsafe {
        let ntdll = GetModuleHandleW(w!("ntdll.dll")).ok()?;
        let proc = GetProcAddress(ntdll, s!("NtQuerySystemInformation"))?;
        Some(std::mem::transmute::<_, NtQuerySystemInformationFn>(proc))
    }
}

fn read_unicode_string(us: &UnicodeString) -> Option<String> {
    if us.buffer.is_null() || us.length == 0 {
        return None;
    }
    let count = (us.length / 2) as usize;
    let slice = unsafe { std::slice::from_raw_parts(us.buffer, count) };
    let s = String::from_utf16_lossy(slice);
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn query_exe_path_once(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok && len > 0 {
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            None
        }
    }
}

fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

pub fn terminate_process(pid: u32) -> bool {
    if pid <= 4 {
        return false;
    }
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) else {
            return false;
        };
        let ok = TerminateProcess(h, 1).is_ok();
        let _ = CloseHandle(h);
        ok
    }
}

pub fn set_process_priority(pid: u32, priority: ProcessPriority) -> bool {
    if pid <= 4 {
        return false;
    }
    let class = match priority {
        ProcessPriority::BelowNormal => BELOW_NORMAL_PRIORITY_CLASS,
        ProcessPriority::Normal => NORMAL_PRIORITY_CLASS,
        ProcessPriority::High => HIGH_PRIORITY_CLASS,
    };
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SET_INFORMATION, false, pid) else {
            return false;
        };
        let ok = SetPriorityClass(h, class).is_ok();
        let _ = CloseHandle(h);
        ok
    }
}

pub fn open_file_location(exe_path: &str) {
    if exe_path.is_empty() {
        return;
    }
    let arg = format!("/select,\"{}\"", exe_path);
    launch_app("explorer.exe", &arg);
}

pub fn copy_text_to_clipboard(hwnd: HWND, text: &str) -> bool {
    let wide: Vec<u16> = OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let bytes = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            let _ = GlobalFree(hmem);
            let _ = CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(hmem);
        let ok = SetClipboardData(CF_UNICODETEXT, HANDLE(hmem.0)).is_ok();
        if !ok {
            let _ = GlobalFree(hmem);
        }
        let _ = CloseClipboard();
        ok
    }
}

/// Checks whether the current process is running with elevated Administrator privileges.
pub fn is_process_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elev = TOKEN_ELEVATION::default();
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elev as *mut _ as *mut c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elev.TokenIsElevated != 0
    }
}

/// Optional on-demand elevation triggered ONLY by the user clicking "Riavvia come Amministratore".
/// Uses `ShellExecuteW` with `"runas"` — never touches Registry or system files.
pub fn restart_self_as_admin() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let wide_exe: Vec<u16> = OsStr::new(&exe)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let wide_arg: Vec<u16> = OsStr::new("--elevated")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let res = ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(wide_exe.as_ptr()),
            PCWSTR(wide_arg.as_ptr()),
            None,
            SW_SHOWNORMAL,
        );
        (res.0 as isize) > 32
    }
}

/// Launches sibling `pill-taskmgr.exe` located next to `pill-dock.exe` (falls back to native `taskmgr.exe`
/// if the standalone binary is missing). Never modifies Registry or system files.
pub fn launch_pill_taskmgr() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("pill-taskmgr.exe");
            if candidate.exists() {
                launch_app(&candidate.to_string_lossy(), "");
                return;
            }
        }
    }
    launch_app("taskmgr.exe", "");
}

pub fn format_ram(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        format!("{:.2} GB", mb / 1024.0)
    } else if mb >= 10.0 {
        format!("{:.1} MB", mb)
    } else {
        format!("{:.2} MB", mb)
    }
}

pub fn format_rate(bps: f64) -> String {
    let kb = bps / 1024.0;
    if kb >= 1024.0 {
        format!("{:.2} MB/s", kb / 1024.0)
    } else if kb >= 1.0 {
        format!("{:.0} KB/s", kb)
    } else {
        "0 KB/s".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn system_process_information_matches_win64_abi() {
        assert_eq!(std::mem::size_of::<SystemProcessInformation>(), 256);
        assert_eq!(std::mem::offset_of!(SystemProcessInformation, image_name), 0x38);
        assert_eq!(std::mem::offset_of!(SystemProcessInformation, unique_process_id), 0x50);
        assert_eq!(std::mem::offset_of!(SystemProcessInformation, working_set_size), 0x90);
        assert_eq!(std::mem::offset_of!(SystemProcessInformation, read_transfer_count), 0xE8);
    }

    #[test]
    fn history_ring_preserves_chronological_order_across_wrap() {
        let mut ring = HistoryRing::default();
        for i in 0..75 {
            ring.push(i as f32);
        }
        let mut out = [0.0_f32; HISTORY_LEN];
        let slice = ring.ordered(&mut out);
        assert_eq!(slice.len(), HISTORY_LEN);
        assert_eq!(slice[0], 15.0);
        assert_eq!(slice[HISTORY_LEN - 1], 74.0);
    }

    #[test]
    fn format_helpers_display_human_units() {
        assert_eq!(format_ram(512 * 1024 * 1024), "512.0 MB");
        assert_eq!(format_ram(2 * 1024 * 1024 * 1024), "2.00 GB");
        assert_eq!(format_rate(512.0), "0 KB/s");
        assert_eq!(format_rate(2048.0), "2 KB/s");
        assert_eq!(format_rate(2.5 * 1024.0 * 1024.0), "2.50 MB/s");
    }
}
