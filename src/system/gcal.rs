use serde::{Deserialize, Serialize};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarEvent {
    #[serde(default)]
    pub local_id: Option<u64>,
    #[serde(default)]
    pub google_id: Option<String>,
    pub year: i32,
    pub month: i32,
    pub day: i32,
    pub start_time: String, // "HH:MM" or "Tutto il giorno"
    pub sort_mins: u32,
    pub title: String,
}

pub fn parse_time_sort_mins(time_str: &str) -> (String, u32) {
    let t = time_str.trim();
    if t.is_empty() {
        return ("Tutto il giorno".to_string(), 0);
    }
    if let Some((h_s, m_s)) = t.split_once(':') {
        if let (Ok(h), Ok(m)) = (h_s.trim().parse::<u32>(), m_s.trim().parse::<u32>()) {
            if h < 24 && m < 60 {
                return (format!("{:02}:{:02}", h, m), h * 60 + m);
            }
        }
    }
    (t.to_string(), 0)
}

fn local_events_path() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    let dir = PathBuf::from(appdata).join("PillDock");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join("events.json"))
}

pub fn load_local_events() -> Vec<CalendarEvent> {
    let Some(path) = local_events_path() else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_local_events(events: &[CalendarEvent]) {
    if let Some(path) = local_events_path() {
        if let Ok(json) = serde_json::to_string_pretty(events) {
            let _ = std::fs::write(path, json);
        }
    }
}

/// Asynchronous Google Calendar iCal (`.ics`) synchronization service.
/// Uses the user's private Google Calendar iCal URL with zero OAuth overhead and local parsing.
pub struct GoogleCalendarService {
    events: Arc<Mutex<Vec<CalendarEvent>>>,
    last_url: String,
    last_fetch: Option<Instant>,
    fetching: Arc<Mutex<bool>>,
}

impl GoogleCalendarService {
    pub fn new() -> Self {
        Self {
            events: Arc::new(Mutex::new(Vec::new())),
            last_url: String::new(),
            last_fetch: None,
            fetching: Arc::new(Mutex::new(false)),
        }
    }

    pub fn snapshot(&self) -> Vec<CalendarEvent> {
        self.events.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn force_refresh(&mut self, url: &str) {
        self.last_fetch = None;
        self.poll(url);
    }

    pub fn poll(&mut self, url: &str) {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            if !self.last_url.is_empty() {
                self.last_url.clear();
                self.last_fetch = None;
                if let Ok(mut g) = self.events.lock() {
                    g.clear();
                }
            }
            return;
        }

        if trimmed != self.last_url {
            self.last_url = trimmed.to_string();
            self.last_fetch = None;
        }

        let should_fetch = match self.last_fetch {
            None => true,
            Some(t) => t.elapsed() >= Duration::from_secs(10 * 60),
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

        let url_owned = trimmed.to_string();
        let events_arc = self.events.clone();
        let fetching_arc = self.fetching.clone();
        std::thread::spawn(move || {
            if let Some(raw) = fetch_ics(&url_owned) {
                let parsed = parse_ics(&raw, local_utc_offset_minutes());
                if let Ok(mut g) = events_arc.lock() {
                    *g = parsed;
                }
            }
            if let Ok(mut f) = fetching_arc.lock() {
                *f = false;
            }
        });
    }
}

fn fetch_ics(url: &str) -> Option<String> {
    let out = Command::new("curl.exe")
        .args(["-s", "-L", "--max-time", "10", url])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

/// Returns local timezone offset from UTC in minutes (e.g. +60 for CET, +120 for CEST).
pub fn local_utc_offset_minutes() -> i32 {
    #[repr(C)]
    struct SystemTimeRaw {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }
    #[repr(C)]
    struct TimeZoneInfoRaw {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTimeRaw,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTimeRaw,
        daylight_bias: i32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTimeZoneInformation(lp_tzi: *mut TimeZoneInfoRaw) -> u32;
    }
    unsafe {
        let mut tzi: TimeZoneInfoRaw = std::mem::zeroed();
        let id = GetTimeZoneInformation(&mut tzi);
        let bias = if id == 2 {
            tzi.bias + tzi.daylight_bias
        } else {
            tzi.bias + tzi.standard_bias
        };
        // Windows Bias is UTC = local + bias => local = UTC - bias
        -bias
    }
}

/// Parses RFC 5545 iCalendar (`.ics`) text into sorted `CalendarEvent`s.
pub fn parse_ics(raw: &str, utc_offset_mins: i32) -> Vec<CalendarEvent> {
    // 1. Unfold folded lines (CRLF/LF followed by space or tab)
    let mut lines: Vec<String> = Vec::new();
    for raw_line in raw.lines() {
        let line = raw_line.trim_end_matches('\r');
        if let Some(stripped) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(last) = lines.last_mut() {
                last.push_str(stripped);
            }
        } else {
            lines.push(line.to_string());
        }
    }

    let mut events = Vec::new();
    let mut in_event = false;
    let mut summary = String::new();
    let mut dtstart = String::new();

    for line in lines {
        if line == "BEGIN:VEVENT" {
            in_event = true;
            summary.clear();
            dtstart.clear();
        } else if line == "END:VEVENT" {
            if in_event && !summary.is_empty() && !dtstart.is_empty() {
                if let Some((y, m, d, start_time, sort_mins)) =
                    parse_ics_datetime(&dtstart, utc_offset_mins)
                {
                    events.push(CalendarEvent {
                        local_id: None,
                        google_id: None,
                        year: y,
                        month: m,
                        day: d,
                        start_time,
                        sort_mins,
                        title: unescape_ics_text(&summary),
                    });
                }
            }
            in_event = false;
        } else if in_event {
            if let Some(val) = line.strip_prefix("SUMMARY:") {
                summary = val.to_string();
            } else if let Some((key, val)) = line.split_once(':') {
                if key == "SUMMARY" || key.starts_with("SUMMARY;") {
                    summary = val.to_string();
                } else if key == "DTSTART" || key.starts_with("DTSTART;") {
                    dtstart = val.trim().to_string();
                }
            }
        }
    }

    events.sort_by(|a, b| {
        (a.year, a.month, a.day, a.sort_mins, &a.title).cmp(&(
            b.year,
            b.month,
            b.day,
            b.sort_mins,
            &b.title,
        ))
    });
    events
}

fn parse_ics_datetime(val: &str, utc_offset_mins: i32) -> Option<(i32, i32, i32, String, u32)> {
    if val.len() < 8 {
        return None;
    }
    let y: i32 = val.get(0..4)?.parse().ok()?;
    let m: i32 = val.get(4..6)?.parse().ok()?;
    let d: i32 = val.get(6..8)?.parse().ok()?;
    if val.len() >= 15 && val.as_bytes().get(8) == Some(&b'T') {
        let mut hh: i32 = val.get(9..11)?.parse().ok()?;
        let mut mm: i32 = val.get(11..13)?.parse().ok()?;
        let mut day = d;
        let mut month = m;
        let mut year = y;
        if val.ends_with('Z') {
            let total = hh * 60 + mm + utc_offset_mins;
            if total >= 1440 {
                let adj = total - 1440;
                hh = adj / 60;
                mm = adj % 60;
                day += 1;
                let dim = days_in_month(year, month);
                if day > dim {
                    day = 1;
                    month += 1;
                    if month > 12 {
                        month = 1;
                        year += 1;
                    }
                }
            } else if total < 0 {
                let adj = total + 1440;
                hh = adj / 60;
                mm = adj % 60;
                day -= 1;
                if day < 1 {
                    month -= 1;
                    if month < 1 {
                        month = 12;
                        year -= 1;
                    }
                    day = days_in_month(year, month);
                }
            } else {
                hh = total / 60;
                mm = total % 60;
            }
        }
        let sort_mins = (hh.max(0) as u32) * 60 + (mm.max(0) as u32);
        Some((year, month, day, format!("{:02}:{:02}", hh, mm), sort_mins))
    } else {
        Some((y, m, d, "Tutto il giorno".to_string(), 0))
    }
}

fn days_in_month(y: i32, m: i32) -> i32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

fn unescape_ics_text(s: &str) -> String {
    s.replace("\\,", ",")
        .replace("\\;", ";")
        .replace("\\n", " ")
        .replace("\\N", " ")
        .replace("\\\\", "\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ics_handles_unfolding_all_day_and_utc_offset() {
        let sample = "\
BEGIN:VCALENDAR\r
BEGIN:VEVENT\r
DTSTART;VALUE=DATE:20261226\r
SUMMARY:Santo Stefano\\, festa\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART:20261226T143000Z\r
SUMMARY:Riunione \r
 team PillDock\r
END:VEVENT\r
END:VCALENDAR\r
";
        let evs = parse_ics(sample, 60); // UTC+1
        assert_eq!(evs.len(), 2);
        assert_eq!(evs[0].title, "Santo Stefano, festa");
        assert_eq!(evs[0].start_time, "Tutto il giorno");
        assert_eq!(evs[1].title, "Riunione team PillDock");
        assert_eq!(evs[1].start_time, "15:30");
    }
}
