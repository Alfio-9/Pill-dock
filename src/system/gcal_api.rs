//! Native two-way Google Calendar API v3 client for PillDock.
//! - Desktop OAuth 2.0 loopback (`http://127.0.0.1:<port>`)
//! - Refresh/access tokens encrypted at rest via Windows DPAPI (`CryptProtectData`)
//! - Non-blocking background CRUD (`GET`, `POST`, `PATCH`, `DELETE`) via native `curl.exe`

use crate::system::gcal::{local_utc_offset_minutes, CalendarEvent};
use crate::system::lyrics::url_encode;
use crate::system::windows_tracker::launch_app;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const GCAL_SCOPE: &str = "https://www.googleapis.com/auth/calendar.events";

#[derive(Debug, Clone, Deserialize)]
struct InstalledCreds {
    client_id: String,
    #[serde(default)]
    client_secret: String,
}

#[derive(Debug, Clone, Deserialize)]
struct GoogleOAuthFile {
    installed: Option<InstalledCreds>,
    web: Option<InstalledCreds>,
    client_id: Option<String>,
    client_secret: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredToken {
    access_token: String,
    refresh_token: String,
    expires_at_unix: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GCalApiStatus {
    /// `%APPDATA%\PillDock\google_oauth.json` not present yet.
    NoCredentials,
    /// Credentials found, waiting for 1-click browser sign-in.
    NeedsLogin,
    /// Browser OAuth flow in progress.
    Authorizing,
    /// Connected and syncing two-way with Google Calendar API v3.
    Connected,
}

pub struct GoogleCalendarApiService {
    events: Arc<Mutex<Vec<CalendarEvent>>>,
    status: Arc<Mutex<GCalApiStatus>>,
    last_fetch: Option<Instant>,
    fetching: Arc<Mutex<bool>>,
}

impl GoogleCalendarApiService {
    pub fn new() -> Self {
        let init_status = if load_credentials().is_none() {
            GCalApiStatus::NoCredentials
        } else if load_token_dpapi().is_some() {
            GCalApiStatus::Connected
        } else {
            GCalApiStatus::NeedsLogin
        };
        Self {
            events: Arc::new(Mutex::new(Vec::new())),
            status: Arc::new(Mutex::new(init_status)),
            last_fetch: None,
            fetching: Arc::new(Mutex::new(false)),
        }
    }

    pub fn status(&self) -> GCalApiStatus {
        let current = self
            .status
            .lock()
            .map(|g| *g)
            .unwrap_or(GCalApiStatus::NoCredentials);
        // Re-check disk if user just dropped `google_oauth.json` into %APPDATA%\PillDock\
        if current == GCalApiStatus::NoCredentials && load_credentials().is_some() {
            let next = if load_token_dpapi().is_some() {
                GCalApiStatus::Connected
            } else {
                GCalApiStatus::NeedsLogin
            };
            if let Ok(mut g) = self.status.lock() {
                *g = next;
            }
            return next;
        }
        current
    }

    pub fn is_connected(&self) -> bool {
        self.status() == GCalApiStatus::Connected
    }

    pub fn snapshot(&self) -> Vec<CalendarEvent> {
        self.events.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn force_refresh(&mut self) {
        self.last_fetch = None;
        self.poll();
    }

    pub fn poll(&mut self) {
        if self.status() != GCalApiStatus::Connected {
            return;
        }
        let should_fetch = match self.last_fetch {
            None => true,
            Some(t) => t.elapsed() >= Duration::from_secs(5 * 60),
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

        let events_arc = self.events.clone();
        let fetching_arc = self.fetching.clone();
        let status_arc = self.status.clone();
        std::thread::spawn(move || {
            if let Some(token) = ensure_valid_access_token() {
                if let Some(list) = api_list_events(&token) {
                    if let Ok(mut g) = events_arc.lock() {
                        *g = list;
                    }
                }
            } else if load_credentials().is_some() {
                if let Ok(mut s) = status_arc.lock() {
                    *s = GCalApiStatus::NeedsLogin;
                }
            }
            if let Ok(mut f) = fetching_arc.lock() {
                *f = false;
            }
        });
    }

    /// Launches the 1-click OAuth 2.0 loopback browser sign-in flow in a background thread.
    pub fn start_login(&mut self) {
        let Some(creds) = load_credentials() else {
            // Open %APPDATA%\PillDock so the user sees where to place `google_oauth.json`
            if let Some(dir) = appdata_dir() {
                launch_app(&dir.to_string_lossy(), "");
            }
            return;
        };
        if self.status() == GCalApiStatus::Authorizing {
            return;
        }
        if let Ok(mut s) = self.status.lock() {
            *s = GCalApiStatus::Authorizing;
        }

        let status_arc = self.status.clone();
        let events_arc = self.events.clone();
        std::thread::spawn(move || {
            let ok = run_oauth_loopback(&creds);
            if ok {
                if let Ok(mut s) = status_arc.lock() {
                    *s = GCalApiStatus::Connected;
                }
                if let Some(token) = ensure_valid_access_token() {
                    if let Some(list) = api_list_events(&token) {
                        if let Ok(mut g) = events_arc.lock() {
                            *g = list;
                        }
                    }
                }
            } else if let Ok(mut s) = status_arc.lock() {
                *s = GCalApiStatus::NeedsLogin;
            }
        });
    }

    /// Creates an event on Google Calendar (`POST`) in a background thread and refreshes cache.
    pub fn create_event(&mut self, year: i32, month: i32, day: i32, start_time: String, title: String) {
        if !self.is_connected() {
            return;
        }
        let events_arc = self.events.clone();
        std::thread::spawn(move || {
            if let Some(token) = ensure_valid_access_token() {
                let body = build_event_json(year, month, day, &start_time, &title);
                if api_request(
                    "POST",
                    "https://www.googleapis.com/calendar/v3/calendars/primary/events",
                    &token,
                    Some(&body),
                )
                .is_some()
                {
                    if let Some(list) = api_list_events(&token) {
                        if let Ok(mut g) = events_arc.lock() {
                            *g = list;
                        }
                    }
                }
            }
        });
    }

    /// Updates an existing Google Calendar event (`PATCH`) in a background thread and refreshes cache.
    pub fn update_event(
        &mut self,
        google_id: String,
        year: i32,
        month: i32,
        day: i32,
        start_time: String,
        title: String,
    ) {
        if !self.is_connected() {
            return;
        }
        let events_arc = self.events.clone();
        std::thread::spawn(move || {
            if let Some(token) = ensure_valid_access_token() {
                let url = format!(
                    "https://www.googleapis.com/calendar/v3/calendars/primary/events/{}",
                    url_encode(&google_id)
                );
                let body = build_event_json(year, month, day, &start_time, &title);
                if api_request("PATCH", &url, &token, Some(&body)).is_some() {
                    if let Some(list) = api_list_events(&token) {
                        if let Ok(mut g) = events_arc.lock() {
                            *g = list;
                        }
                    }
                }
            }
        });
    }

    /// Deletes a Google Calendar event (`DELETE`) in a background thread and refreshes cache.
    pub fn delete_event(&mut self, google_id: String) {
        if !self.is_connected() {
            return;
        }
        // Optimistically remove from in-memory snapshot immediately for snappy UI
        if let Ok(mut g) = self.events.lock() {
            g.retain(|e| e.google_id.as_deref() != Some(google_id.as_str()));
        }
        let events_arc = self.events.clone();
        std::thread::spawn(move || {
            if let Some(token) = ensure_valid_access_token() {
                let url = format!(
                    "https://www.googleapis.com/calendar/v3/calendars/primary/events/{}",
                    url_encode(&google_id)
                );
                let _ = api_request("DELETE", &url, &token, None);
                if let Some(list) = api_list_events(&token) {
                    if let Ok(mut g) = events_arc.lock() {
                        *g = list;
                    }
                }
            }
        });
    }
}

fn appdata_dir() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    let dir = PathBuf::from(appdata).join("PillDock");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir)
}

fn oauth_creds_path() -> Option<PathBuf> {
    Some(appdata_dir()?.join("google_oauth.json"))
}

fn token_path() -> Option<PathBuf> {
    Some(appdata_dir()?.join("google_token.bin"))
}

fn load_credentials() -> Option<InstalledCreds> {
    let raw = std::fs::read_to_string(oauth_creds_path()?).ok()?;
    let parsed: GoogleOAuthFile = serde_json::from_str(&raw).ok()?;
    if let Some(c) = parsed.installed.or(parsed.web) {
        if !c.client_id.trim().is_empty() {
            return Some(c);
        }
    }
    if let Some(cid) = parsed.client_id {
        if !cid.trim().is_empty() {
            return Some(InstalledCreds {
                client_id: cid,
                client_secret: parsed.client_secret.unwrap_or_default(),
            });
        }
    }
    None
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn run_oauth_loopback(creds: &InstalledCreds) -> bool {
    let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
        return false;
    };
    let Ok(addr) = listener.local_addr() else {
        return false;
    };
    let redirect_uri = format!("http://127.0.0.1:{}", addr.port());
    let auth_url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent",
        url_encode(&creds.client_id),
        url_encode(&redirect_uri),
        url_encode(GCAL_SCOPE),
    );
    launch_app(&auth_url, "");

    let _ = listener.set_nonblocking(true);
    let started = Instant::now();
    let code = loop {
        if started.elapsed() > Duration::from_secs(180) {
            return false;
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let extracted = extract_query_param(&req, "code");
                let body = if extracted.is_some() {
                    "<html><body style='font-family:Segoe UI,sans-serif;background:#11131a;color:#eef;text-align:center;padding:60px'><h2>PillDock collegato a Google Calendar!</h2><p>Puoi chiudere questa scheda.</p></body></html>"
                } else {
                    "<html><body style='font-family:Segoe UI,sans-serif;background:#11131a;color:#f88;text-align:center;padding:60px'><h2>Autorizzazione annullata</h2></body></html>"
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                break extracted;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(_) => return false,
        }
    };

    let Some(auth_code) = code else {
        return false;
    };

    // Exchange authorization code for access + refresh tokens
    let form = format!(
        "code={}&client_id={}&client_secret={}&redirect_uri={}&grant_type=authorization_code",
        url_encode(&auth_code),
        url_encode(&creds.client_id),
        url_encode(&creds.client_secret),
        url_encode(&redirect_uri),
    );
    let out = Command::new("curl.exe")
        .args([
            "-s",
            "-X",
            "POST",
            "--max-time",
            "12",
            "-H",
            "Content-Type: application/x-www-form-urlencoded",
            "-d",
            &form,
            "https://oauth2.googleapis.com/token",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok();
    let Some(out) = out else {
        return false;
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return false;
    };
    let Some(access) = v.get("access_token").and_then(|x| x.as_str()) else {
        return false;
    };
    let refresh = v
        .get("refresh_token")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let expires_in = v.get("expires_in").and_then(|x| x.as_u64()).unwrap_or(3500);
    let tok = StoredToken {
        access_token: access.to_string(),
        refresh_token: refresh,
        expires_at_unix: now_unix() + expires_in.saturating_sub(60),
    };
    save_token_dpapi(&tok)
}

fn ensure_valid_access_token() -> Option<String> {
    let mut tok = load_token_dpapi()?;
    if now_unix() < tok.expires_at_unix && !tok.access_token.is_empty() {
        return Some(tok.access_token);
    }
    if tok.refresh_token.is_empty() {
        return None;
    }
    let creds = load_credentials()?;
    let form = format!(
        "client_id={}&client_secret={}&refresh_token={}&grant_type=refresh_token",
        url_encode(&creds.client_id),
        url_encode(&creds.client_secret),
        url_encode(&tok.refresh_token),
    );
    let out = Command::new("curl.exe")
        .args([
            "-s",
            "-X",
            "POST",
            "--max-time",
            "10",
            "-H",
            "Content-Type: application/x-www-form-urlencoded",
            "-d",
            &form,
            "https://oauth2.googleapis.com/token",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let access = v.get("access_token")?.as_str()?.to_string();
    let expires_in = v.get("expires_in").and_then(|x| x.as_u64()).unwrap_or(3500);
    tok.access_token = access.clone();
    tok.expires_at_unix = now_unix() + expires_in.saturating_sub(60);
    let _ = save_token_dpapi(&tok);
    Some(access)
}

fn api_request(method: &str, url: &str, token: &str, json_body: Option<&str>) -> Option<String> {
    let auth = format!("Authorization: Bearer {}", token);
    let mut cmd = Command::new("curl.exe");
    cmd.args(["-s", "-X", method, "--max-time", "10", "-H", &auth]);
    if let Some(body) = json_body {
        cmd.args(["-H", "Content-Type: application/json", "-d", body]);
    }
    cmd.arg(url).creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

fn api_list_events(token: &str) -> Option<Vec<CalendarEvent>> {
    // Fetch a wide window: 30 days back through 180 days ahead
    let now_s = now_unix();
    let min_s = now_s.saturating_sub(30 * 86_400);
    let max_s = now_s + 180 * 86_400;
    let t_min = unix_to_rfc3339_utc(min_s);
    let t_max = unix_to_rfc3339_utc(max_s);
    let url = format!(
        "https://www.googleapis.com/calendar/v3/calendars/primary/events?singleEvents=true&orderBy=startTime&maxResults=250&timeMin={}&timeMax={}",
        url_encode(&t_min),
        url_encode(&t_max),
    );
    let raw = api_request("GET", &url, token, None)?;
    parse_gcal_events_json(&raw)
}

pub fn parse_gcal_events_json(raw: &str) -> Option<Vec<CalendarEvent>> {
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    let items = v.get("items")?.as_array()?;
    let mut out = Vec::new();
    for item in items {
        let id = item.get("id").and_then(|x| x.as_str()).map(|s| s.to_string());
        let title = item
            .get("summary")
            .and_then(|x| x.as_str())
            .unwrap_or("(Senza titolo)")
            .trim()
            .to_string();
        let Some(start) = item.get("start") else {
            continue;
        };
        if let Some(dt) = start.get("dateTime").and_then(|x| x.as_str()) {
            // Format: "2026-12-26T15:30:00+01:00"
            if dt.len() >= 16 {
                let y: i32 = dt.get(0..4).and_then(|s| s.parse().ok()).unwrap_or(2026);
                let m: i32 = dt.get(5..7).and_then(|s| s.parse().ok()).unwrap_or(1);
                let d: i32 = dt.get(8..10).and_then(|s| s.parse().ok()).unwrap_or(1);
                let hh: u32 = dt.get(11..13).and_then(|s| s.parse().ok()).unwrap_or(0);
                let mm: u32 = dt.get(14..16).and_then(|s| s.parse().ok()).unwrap_or(0);
                out.push(CalendarEvent {
                    local_id: None,
                    google_id: id,
                    year: y,
                    month: m,
                    day: d,
                    start_time: format!("{:02}:{:02}", hh, mm),
                    sort_mins: hh * 60 + mm,
                    title,
                });
            }
        } else if let Some(date) = start.get("date").and_then(|x| x.as_str()) {
            // Format: "2026-12-26"
            if date.len() >= 10 {
                let y: i32 = date.get(0..4).and_then(|s| s.parse().ok()).unwrap_or(2026);
                let m: i32 = date.get(5..7).and_then(|s| s.parse().ok()).unwrap_or(1);
                let d: i32 = date.get(8..10).and_then(|s| s.parse().ok()).unwrap_or(1);
                out.push(CalendarEvent {
                    local_id: None,
                    google_id: id,
                    year: y,
                    month: m,
                    day: d,
                    start_time: "Tutto il giorno".to_string(),
                    sort_mins: 0,
                    title,
                });
            }
        }
    }
    Some(out)
}

pub fn build_event_json(year: i32, month: i32, day: i32, start_time: &str, title: &str) -> String {
    let t = start_time.trim();
    if let Some((h_s, m_s)) = t.split_once(':') {
        if let (Ok(h), Ok(m)) = (h_s.trim().parse::<u32>(), m_s.trim().parse::<u32>()) {
            if h < 24 && m < 60 {
                let end_h = (h + 1).min(23);
                let end_m = if h == 23 { 59 } else { m };
                let off = local_rfc3339_offset();
                let start_iso = format!("{:04}-{:02}-{:02}T{:02}:{:02}:00{}", year, month, day, h, m, off);
                let end_iso = format!("{:04}-{:02}-{:02}T{:02}:{:02}:00{}", year, month, day, end_h, end_m, off);
                return serde_json::json!({
                    "summary": title,
                    "start": { "dateTime": start_iso },
                    "end": { "dateTime": end_iso }
                })
                .to_string();
            }
        }
    }
    // All-day event (end date is exclusive in Google Calendar API)
    let (ny, nm, nd) = next_day(year, month, day);
    serde_json::json!({
        "summary": title,
        "start": { "date": format!("{:04}-{:02}-{:02}", year, month, day) },
        "end": { "date": format!("{:04}-{:02}-{:02}", ny, nm, nd) }
    })
    .to_string()
}

fn next_day(y: i32, m: i32, d: i32) -> (i32, i32, i32) {
    let dim = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 29 } else { 28 },
        _ => 30,
    };
    if d < dim {
        (y, m, d + 1)
    } else if m < 12 {
        (y, m + 1, 1)
    } else {
        (y + 1, 1, 1)
    }
}

fn local_rfc3339_offset() -> String {
    let mins = local_utc_offset_minutes();
    let sign = if mins >= 0 { '+' } else { '-' };
    let abs = mins.abs();
    format!("{}{:02}:{:02}", sign, abs / 60, abs % 60)
}

fn unix_to_rfc3339_utc(secs: u64) -> String {
    // Civil date from Unix days (Howard Hinnant algorithm)
    let z = (secs / 86_400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02}T00:00:00Z", y, m, d)
}

fn extract_query_param(http_req: &str, key: &str) -> Option<String> {
    let first_line = http_req.lines().next()?;
    let path = first_line.split_whitespace().nth(1)?;
    let query = path.split_once('?')?.1;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key && !v.is_empty() {
                return Some(url_decode(v));
            }
        }
    }
    None
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// --- Windows DPAPI (CryptProtectData / CryptUnprotectData) ---

#[repr(C)]
struct DataBlob {
    cb_data: u32,
    pb_data: *mut u8,
}

#[link(name = "crypt32")]
extern "system" {
    fn CryptProtectData(
        p_data_in: *const DataBlob,
        sz_data_descr: *const u16,
        p_optional_entropy: *const DataBlob,
        pv_reserved: *mut std::ffi::c_void,
        p_prompt_struct: *mut std::ffi::c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;
    fn CryptUnprotectData(
        p_data_in: *const DataBlob,
        ppsz_data_descr: *mut *mut u16,
        p_optional_entropy: *const DataBlob,
        pv_reserved: *mut std::ffi::c_void,
        p_prompt_struct: *mut std::ffi::c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(hmem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
}

fn save_token_dpapi(tok: &StoredToken) -> bool {
    let Some(path) = token_path() else { return false };
    let Ok(mut plain) = serde_json::to_vec(tok) else { return false };
    let in_blob = DataBlob {
        cb_data: plain.len() as u32,
        pb_data: plain.as_mut_ptr(),
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    unsafe {
        if CryptProtectData(
            &in_blob,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            &mut out_blob,
        ) == 0
        {
            return false;
        }
        let slice = std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize);
        let ok = std::fs::write(path, slice).is_ok();
        LocalFree(out_blob.pb_data as *mut std::ffi::c_void);
        ok
    }
}

fn load_token_dpapi() -> Option<StoredToken> {
    let mut enc = std::fs::read(token_path()?).ok()?;
    if enc.is_empty() {
        return None;
    }
    let in_blob = DataBlob {
        cb_data: enc.len() as u32,
        pb_data: enc.as_mut_ptr(),
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    unsafe {
        if CryptUnprotectData(
            &in_blob,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            &mut out_blob,
        ) == 0
        {
            return None;
        }
        let slice = std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize);
        let parsed = serde_json::from_slice::<StoredToken>(slice).ok();
        LocalFree(out_blob.pb_data as *mut std::ffi::c_void);
        parsed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_gcal_events_json_parses_timed_and_all_day() {
        let raw = r#"{
            "items": [
                {"id": "ev1", "summary": "Dentista", "start": {"dateTime": "2026-12-26T15:30:00+01:00"}},
                {"id": "ev2", "summary": "Vacanza", "start": {"date": "2026-12-27"}}
            ]
        }"#;
        let list = parse_gcal_events_json(raw).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].google_id.as_deref(), Some("ev1"));
        assert_eq!(list[0].start_time, "15:30");
        assert_eq!(list[1].start_time, "Tutto il giorno");
    }

    #[test]
    fn build_event_json_handles_all_day_and_timed() {
        let all_day = build_event_json(2026, 12, 31, "", "Capodanno");
        assert!(all_day.contains("2026-12-31"));
        assert!(all_day.contains("2027-01-01"));

        let timed = build_event_json(2026, 12, 26, "14:30", "Call");
        assert!(timed.contains("2026-12-26T14:30:00"));
        assert!(timed.contains("2026-12-26T15:30:00"));
    }
}
