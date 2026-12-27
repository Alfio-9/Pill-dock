use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::NetworkManagement::IpHelper::{GetIfTable, MIB_IFROW, MIB_IFTABLE};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SysStats {
    pub cpu_pct: u32,
    pub ram_pct: u32,
    pub net_label: String,
}

pub struct SysMonitor {
    last_sample: Option<Instant>,
    prev_idle: u64,
    prev_total: u64,
    prev_net_counters: HashMap<u32, (u32, u32)>,
    pub stats: SysStats,
}

impl SysMonitor {
    pub fn new() -> Self {
        let mut m = Self {
            last_sample: None,
            prev_idle: 0,
            prev_total: 0,
            prev_net_counters: HashMap::new(),
            stats: SysStats {
                cpu_pct: 0,
                ram_pct: 0,
                net_label: "0K".to_string(),
            },
        };
        m.sample();
        m
    }

    /// Samples CPU %, RAM %, and network throughput at most once per second.
    /// Returns true if the displayed stats changed.
    pub fn sample(&mut self) -> bool {
        let now = Instant::now();
        let elapsed_s = match self.last_sample {
            Some(prev) => {
                let dt = now.duration_since(prev);
                if dt < Duration::from_millis(950) {
                    return false;
                }
                dt.as_secs_f64().max(0.1)
            }
            None => 0.0,
        };
        self.last_sample = Some(now);

        let old = self.stats.clone();

        // 1. CPU % via GetSystemTimes
        let mut idle_ft = FILETIME::default();
        let mut kernel_ft = FILETIME::default();
        let mut user_ft = FILETIME::default();
        if unsafe { GetSystemTimes(Some(&mut idle_ft), Some(&mut kernel_ft), Some(&mut user_ft)) }
            .is_ok()
        {
            let idle = ft_to_u64(idle_ft);
            let total = ft_to_u64(kernel_ft).saturating_add(ft_to_u64(user_ft));
            if self.prev_total > 0 && total > self.prev_total {
                let d_idle = idle.saturating_sub(self.prev_idle);
                let d_total = total.saturating_sub(self.prev_total);
                let busy = d_total.saturating_sub(d_idle);
                self.stats.cpu_pct = ((busy * 100) / d_total).min(100) as u32;
            }
            self.prev_idle = idle;
            self.prev_total = total;
        }

        // 2. RAM % via GlobalMemoryStatusEx
        let mut ms = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_ok() {
            self.stats.ram_pct = ms.dwMemoryLoad.min(100);
        }

        // 3. Network speed via GetIfTable (non-loopback interfaces, wrap-safe u32 deltas)
        let curr = read_net_counters();
        if elapsed_s > 0.0 && !self.prev_net_counters.is_empty() {
            let delta = compute_net_delta(&self.prev_net_counters, &curr);
            let bps = (delta as f64) / elapsed_s;
            self.stats.net_label = format_net_speed(bps);
        } else {
            self.stats.net_label = "0K".to_string();
        }
        self.prev_net_counters = curr;

        self.stats != old
    }
}

fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

/// Computes `(rx_bytes, tx_bytes)` transferred across interfaces using 32-bit wrapping
/// subtraction so 4 GiB counter wrap-arounds never cause throughput to drop to 0.
pub fn compute_net_rx_tx_delta(
    prev: &HashMap<u32, (u32, u32)>,
    curr: &HashMap<u32, (u32, u32)>,
) -> (u64, u64) {
    let mut rx: u64 = 0;
    let mut tx: u64 = 0;
    for (idx, &(in_oct, out_oct)) in curr {
        if let Some(&(prev_in, prev_out)) = prev.get(idx) {
            rx = rx.saturating_add(in_oct.wrapping_sub(prev_in) as u64);
            tx = tx.saturating_add(out_oct.wrapping_sub(prev_out) as u64);
        }
    }
    (rx, tx)
}

/// Computes total transferred bytes across interfaces using 32-bit wrapping subtraction
/// so 4 GiB counter wrap-arounds never cause throughput to drop to 0.
pub(crate) fn compute_net_delta(
    prev: &HashMap<u32, (u32, u32)>,
    curr: &HashMap<u32, (u32, u32)>,
) -> u64 {
    let (rx, tx) = compute_net_rx_tx_delta(prev, curr);
    rx.saturating_add(tx)
}

pub fn read_net_counters() -> HashMap<u32, (u32, u32)> {
    unsafe {
        let mut size: u32 = 0;
        let _ = GetIfTable(None, &mut size, false);
        if size == 0 || size > 512 * 1024 {
            return HashMap::new();
        }
        // Allocate u32-backed buffer to satisfy MIB_IFTABLE 4-byte alignment
        let word_len = (size as usize).div_ceil(std::mem::size_of::<u32>());
        let mut buf = vec![0u32; word_len];
        let mut buf_bytes = (buf.len() * std::mem::size_of::<u32>()) as u32;
        let table_ptr = buf.as_mut_ptr() as *mut MIB_IFTABLE;
        if GetIfTable(Some(table_ptr), &mut buf_bytes, false) != 0 {
            return HashMap::new();
        }
        let header_bytes = std::mem::size_of::<u32>();
        let row_bytes = std::mem::size_of::<MIB_IFROW>();
        let avail_bytes = (buf.len() * std::mem::size_of::<u32>()).saturating_sub(header_bytes);
        let max_rows = avail_bytes / row_bytes;

        let table = &*table_ptr;
        let count = (table.dwNumEntries as usize).min(max_rows);
        let rows = std::slice::from_raw_parts(table.table.as_ptr(), count);
        let mut map = HashMap::with_capacity(count);
        for r in rows {
            // Skip software loopback (dwType == 24)
            if r.dwType == 24 {
                continue;
            }
            map.insert(r.dwIndex, (r.dwInOctets, r.dwOutOctets));
        }
        map
    }
}

fn format_net_speed(bytes_per_sec: f64) -> String {
    let kb = bytes_per_sec / 1024.0;
    if kb >= 1024.0 {
        format!("{:.1}M", kb / 1024.0)
    } else if kb >= 10.0 {
        format!("{}K", kb.round() as u64)
    } else if kb >= 1.0 {
        format!("{:.0}K", kb)
    } else {
        "0K".to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherKind {
    Clear,
    PartlyCloudy,
    Cloudy,
    Rain,
    Storm,
    Snow,
    Fog,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HourlySlot {
    pub time_label: String,
    pub temp_str: String,
    pub kind: WeatherKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayForecast {
    pub day_label: String,
    pub min_c: i32,
    pub max_c: i32,
    pub rain_pct: i32,
    pub kind: WeatherKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeatherData {
    pub temp_str: String,
    pub kind: WeatherKind,
    pub city: String,
    pub condition: String,
    pub feels_like: String,
    pub humidity: String,
    pub wind_kmh: String,
    pub hourly: Vec<HourlySlot>,
    pub forecast: Vec<DayForecast>,
}

pub struct WeatherService {
    data: Arc<Mutex<Option<WeatherData>>>,
    last_fetch: Option<Instant>,
    last_city: String,
    fetching: Arc<Mutex<bool>>,
}

impl WeatherService {
    pub fn new() -> Self {
        Self {
            data: Arc::new(Mutex::new(None)),
            last_fetch: None,
            last_city: String::new(),
            fetching: Arc::new(Mutex::new(false)),
        }
    }

    pub fn current(&self) -> Option<WeatherData> {
        self.data.lock().ok().and_then(|g| g.clone())
    }

    /// Forces an immediate non-blocking background refresh (e.g. from popup Refresh button).
    pub fn force_refresh(&mut self) {
        self.last_fetch = None;
        let c = self.last_city.clone();
        self.poll(true, &c);
    }

    /// Triggers a non-blocking background weather fetch at startup, when `city` changes, and every 30 minutes.
    pub fn poll(&mut self, enabled: bool, city: &str) {
        if !enabled {
            return;
        }
        let city_norm = city.trim().to_string();
        let city_changed = city_norm != self.last_city;
        if city_changed {
            self.last_city = city_norm.clone();
            self.last_fetch = None;
        }
        let should_fetch = match self.last_fetch {
            None => true,
            Some(t) => {
                let has_data = self.data.lock().map(|g| g.is_some()).unwrap_or(false);
                let interval = if has_data {
                    Duration::from_secs(30 * 60)
                } else {
                    Duration::from_secs(90)
                };
                t.elapsed() >= interval
            }
        };
        if !should_fetch {
            return;
        }

        if let Ok(mut f) = self.fetching.lock() {
            if *f {
                return;
            }
            *f = true;
        }
        self.last_fetch = Some(Instant::now());

        let data_arc = self.data.clone();
        let fetching_arc = self.fetching.clone();
        std::thread::spawn(move || {
            let fetched = fetch_weather_wttr_json(&city_norm)
                .or_else(|| fetch_weather_wttr_simple(&city_norm));
            if let Some(w) = fetched {
                if let Ok(mut g) = data_arc.lock() {
                    *g = Some(w);
                }
            }
            if let Ok(mut f) = fetching_arc.lock() {
                *f = false;
            }
        });
    }
}

fn classify_weather_kind(raw_cond: &str) -> WeatherKind {
    let cond = raw_cond.to_lowercase();
    if cond.contains("thunder") || cond.contains("storm") || cond.contains("temporal") {
        WeatherKind::Storm
    } else if cond.contains("snow")
        || cond.contains("sleet")
        || cond.contains("ice")
        || cond.contains("nev")
    {
        WeatherKind::Snow
    } else if cond.contains("rain")
        || cond.contains("drizzle")
        || cond.contains("shower")
        || cond.contains("piogg")
    {
        WeatherKind::Rain
    } else if cond.contains("fog")
        || cond.contains("mist")
        || cond.contains("haze")
        || cond.contains("nebb")
    {
        WeatherKind::Fog
    } else if cond.contains("partly") || cond.contains("parzial") {
        WeatherKind::PartlyCloudy
    } else if cond.contains("cloud") || cond.contains("overcast") || cond.contains("nuvol") {
        WeatherKind::Cloudy
    } else {
        WeatherKind::Clear
    }
}

fn italian_weekday_short(date_str: &str) -> String {
    let mut parts = date_str.split('-');
    let y: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(2026);
    let m: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    let d: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let yy = if m < 3 { y - 1 } else { y };
    let sun0 = (yy + yy / 4 - yy / 100 + yy / 400 + T[(m.clamp(1, 12) - 1) as usize] + d) % 7;
    match sun0 {
        0 => "Dom",
        1 => "Lun",
        2 => "Mar",
        3 => "Mer",
        4 => "Gio",
        5 => "Ven",
        _ => "Sab",
    }
    .to_string()
}

fn wttr_city_segment(city: &str) -> String {
    let trimmed = city.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(trimmed.len() * 2);
    for b in trimmed.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn fetch_weather_wttr_json(city_override: &str) -> Option<WeatherData> {
    let seg = wttr_city_segment(city_override);
    let url = format!("https://wttr.in/{}?format=j1&lang=it", seg);
    let out = Command::new("curl.exe")
        .args(["-s", "-L", "--max-time", "8", &url])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let cur = v.get("current_condition")?.get(0)?;
    let temp_c = cur.get("temp_C")?.as_str()?.trim();
    if temp_c.is_empty() {
        return None;
    }
    let temp_str = format!("{}°", temp_c.trim_start_matches('+'));
    let feels_like = cur
        .get("FeelsLikeC")
        .and_then(|x| x.as_str())
        .map(|s| format!("{}°", s.trim().trim_start_matches('+')))
        .unwrap_or_else(|| temp_str.clone());
    let humidity = cur
        .get("humidity")
        .and_then(|x| x.as_str())
        .map(|s| format!("{}%", s.trim()))
        .unwrap_or_else(|| "--%".to_string());
    let wind_kmh = cur
        .get("windspeedKmph")
        .and_then(|x| x.as_str())
        .map(|s| format!("{} km/h", s.trim()))
        .unwrap_or_else(|| "-- km/h".to_string());

    let en_desc = cur
        .get("weatherDesc")
        .and_then(|a| a.get(0))
        .and_then(|o| o.get("value"))
        .and_then(|s| s.as_str())
        .unwrap_or("Clear");
    let it_desc = cur
        .get("lang_it")
        .and_then(|a| a.get(0))
        .and_then(|o| o.get("value"))
        .and_then(|s| s.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(en_desc)
        .trim()
        .to_string();
    let kind = classify_weather_kind(en_desc);

    let detected_city = v
        .get("nearest_area")
        .and_then(|a| a.get(0))
        .and_then(|o| o.get("areaName"))
        .and_then(|a| a.get(0))
        .and_then(|o| o.get("value"))
        .and_then(|s| s.as_str())
        .unwrap_or("Meteo locale")
        .trim()
        .to_string();
    let city = if !city_override.trim().is_empty() {
        city_override.trim().to_string()
    } else {
        detected_city
    };

    // Extract 4 representative hourly slots (06:00, 12:00, 18:00, 21:00) from today
    let mut hourly = Vec::new();
    if let Some(h_arr) = v
        .get("weather")
        .and_then(|w| w.get(0))
        .and_then(|d| d.get("hourly"))
        .and_then(|h| h.as_array())
    {
        for idx in [2usize, 4, 6, 7] {
            if let Some(slot) = h_arr.get(idx) {
                let raw_t: i32 = slot
                    .get("time")
                    .and_then(|x| x.as_str())
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                let hh = raw_t / 100;
                let t_c = slot
                    .get("tempC")
                    .and_then(|x| x.as_str())
                    .unwrap_or("0")
                    .trim();
                let desc = slot
                    .get("weatherDesc")
                    .and_then(|a| a.get(0))
                    .and_then(|o| o.get("value"))
                    .and_then(|s| s.as_str())
                    .unwrap_or("Clear");
                hourly.push(HourlySlot {
                    time_label: format!("{:02}:00", hh),
                    temp_str: format!("{}°", t_c.trim_start_matches('+')),
                    kind: classify_weather_kind(desc),
                });
            }
        }
    }

    // Extract 3-day forecast
    let mut forecast = Vec::new();
    if let Some(days) = v.get("weather").and_then(|w| w.as_array()) {
        for (i, d) in days.iter().take(3).enumerate() {
            let date_s = d.get("date").and_then(|x| x.as_str()).unwrap_or("");
            let day_label = match i {
                0 => "Oggi".to_string(),
                1 => "Domani".to_string(),
                _ => italian_weekday_short(date_s),
            };
            let min_c: i32 = d
                .get("mintempC")
                .and_then(|x| x.as_str())
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
            let max_c: i32 = d
                .get("maxtempC")
                .and_then(|x| x.as_str())
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
            // Midday slot (index 4 = 12:00) for icon + max rain chance across the day
            let mut max_rain = 0;
            let mut day_kind = kind;
            if let Some(h_arr) = d.get("hourly").and_then(|h| h.as_array()) {
                for slot in h_arr {
                    let r: i32 = slot
                        .get("chanceofrain")
                        .and_then(|x| x.as_str())
                        .and_then(|s| s.trim().parse().ok())
                        .unwrap_or(0);
                    if r > max_rain {
                        max_rain = r;
                    }
                }
                if let Some(mid) = h_arr.get(4).or_else(|| h_arr.first()) {
                    let desc = mid
                        .get("weatherDesc")
                        .and_then(|a| a.get(0))
                        .and_then(|o| o.get("value"))
                        .and_then(|s| s.as_str())
                        .unwrap_or("Clear");
                    day_kind = classify_weather_kind(desc);
                }
            }
            forecast.push(DayForecast {
                day_label,
                min_c,
                max_c,
                rain_pct: max_rain,
                kind: day_kind,
            });
        }
    }

    Some(WeatherData {
        temp_str,
        kind,
        city,
        condition: it_desc,
        feels_like,
        humidity,
        wind_kmh,
        hourly,
        forecast,
    })
}

fn fetch_weather_wttr_simple(city_override: &str) -> Option<WeatherData> {
    let seg = wttr_city_segment(city_override);
    let url = format!("https://wttr.in/{}?format=%t|%C|%l", seg);
    let out = Command::new("curl.exe")
        .args(["-s", "-L", "--max-time", "6", &url])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let mut parts = text.splitn(3, '|');
    let raw_temp = parts.next()?;
    let raw_cond = parts.next()?;
    let raw_loc = parts.next().unwrap_or("").trim();
    let temp_clean = raw_temp
        .trim()
        .trim_start_matches('+')
        .replace("°C", "°")
        .replace("°F", "°");
    if temp_clean.is_empty() || temp_clean.len() > 8 {
        return None;
    }
    let kind = classify_weather_kind(raw_cond);
    let city = if !city_override.trim().is_empty() {
        city_override.trim().to_string()
    } else if !raw_loc.is_empty() {
        raw_loc.split(',').next().unwrap_or(raw_loc).trim().to_string()
    } else {
        "Meteo locale".to_string()
    };

    Some(WeatherData {
        temp_str: temp_clean.clone(),
        kind,
        city,
        condition: raw_cond.trim().to_string(),
        feels_like: temp_clean,
        humidity: "--%".to_string(),
        wind_kmh: "-- km/h".to_string(),
        hourly: Vec::new(),
        forecast: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn net_delta_handles_u32_wraparound() {
        let mut prev = HashMap::new();
        let mut curr = HashMap::new();
        // Interface 1 wraps around u32::MAX on both rx and tx
        prev.insert(1, (u32::MAX - 500, u32::MAX - 10));
        curr.insert(1, (1500, 90));

        let delta = compute_net_delta(&prev, &curr);
        // (501 + 1500) + (11 + 90) = 2001 + 101 = 2102
        assert_eq!(delta, 2102);
    }

    #[test]
    fn net_delta_ignores_newly_added_interface_baseline() {
        let mut prev = HashMap::new();
        let mut curr = HashMap::new();
        prev.insert(1, (1000, 2000));
        curr.insert(1, (1500, 2500));
        // Newly appearing adapter should not spike throughput
        curr.insert(2, (999_999, 888_888));

        assert_eq!(compute_net_delta(&prev, &curr), 1000);
    }
}
