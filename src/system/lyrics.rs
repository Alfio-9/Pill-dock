use crate::system::media::MediaState;
use serde::Deserialize;
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{mpsc, Arc, Mutex};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricLine {
    pub time_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricsSnapshot {
    pub track_key: String,
    pub line_index: usize,
    pub prev: String,
    pub current: String,
    pub next: String,
}

#[derive(Debug, Clone)]
enum CachedTrackLyrics {
    Loading,
    Synced(Vec<LyricLine>),
    Instrumental,
    NotFound,
}

struct LyricsRequest {
    track_key: String,
    title: String,
    artist: String,
    album: String,
    duration_sec: u64,
}

#[derive(Deserialize)]
struct LrcLibResponse {
    #[serde(rename = "syncedLyrics")]
    synced_lyrics: Option<String>,
    #[serde(default)]
    instrumental: bool,
    #[serde(default)]
    duration: Option<f64>,
}

/// Asynchronous LRCLIB lyrics fetcher with in-memory + disk cache and O(log n) line lookup.
pub struct LyricsService {
    cache: Arc<Mutex<HashMap<String, CachedTrackLyrics>>>,
    tx: mpsc::Sender<LyricsRequest>,
    last_requested_key: String,
}

impl LyricsService {
    pub fn start() -> Self {
        let cache: Arc<Mutex<HashMap<String, CachedTrackLyrics>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let (tx, rx) = mpsc::channel::<LyricsRequest>();
        let cache_bg = Arc::clone(&cache);

        std::thread::spawn(move || {
            while let Ok(mut req) = rx.recv() {
                // Coalesce rapid skips: always process only the latest track request
                while let Ok(newer) = rx.try_recv() {
                    req = newer;
                }
                let result = load_or_fetch_lyrics(&req);
                if let Ok(mut map) = cache_bg.lock() {
                    // Keep memory cache bounded to 64 tracks
                    if map.len() > 64 {
                        map.clear();
                    }
                    map.insert(req.track_key, result);
                }
            }
        });

        Self {
            cache,
            tx,
            last_requested_key: String::new(),
        }
    }

    /// Ensures lyrics are fetched for `media` (non-blocking) and returns the active
    /// synchronized lyric lines for its smoothly interpolated playback position.
    pub fn resolve(&mut self, media: Option<&MediaState>) -> Option<LyricsSnapshot> {
        let ms = media?;
        if ms.title.trim().is_empty() {
            return None;
        }

        // Trigger background fetch once per unique track_key
        if ms.track_key != self.last_requested_key {
            self.last_requested_key = ms.track_key.clone();
            let needs_fetch = if let Ok(mut map) = self.cache.lock() {
                if map.contains_key(&ms.track_key) {
                    false
                } else {
                    map.insert(ms.track_key.clone(), CachedTrackLyrics::Loading);
                    true
                }
            } else {
                false
            };

            if needs_fetch {
                let _ = self.tx.send(LyricsRequest {
                    track_key: ms.track_key.clone(),
                    title: ms.title.clone(),
                    artist: ms.artist.clone(),
                    album: ms.album.clone(),
                    duration_sec: ms.duration_ms / 1000,
                });
            }
        }

        let pos_ms = ms.interpolated_position_ms();
        let guard = self.cache.lock().ok()?;
        let entry = guard.get(&ms.track_key)?;
        match entry {
            CachedTrackLyrics::Synced(lines) => {
                let (idx, prev, current, next) = lookup_lines(lines, pos_ms)?;
                Some(LyricsSnapshot {
                    track_key: ms.track_key.clone(),
                    line_index: idx,
                    prev,
                    current,
                    next,
                })
            }
            CachedTrackLyrics::Loading
            | CachedTrackLyrics::Instrumental
            | CachedTrackLyrics::NotFound => None,
        }
    }
}

/// Binary-search lookup for the active lyric line at `pos_ms` (with a small 180ms look-ahead
/// so the visual highlight feels locked to the vocal attack).
pub fn lookup_lines(lines: &[LyricLine], pos_ms: u64) -> Option<(usize, String, String, String)> {
    if lines.is_empty() {
        return None;
    }
    let effective_ms = pos_ms.saturating_add(180);
    let next_idx = lines.partition_point(|l| l.time_ms <= effective_ms);
    if next_idx == 0 {
        // Intro before first line: show upcoming line as `next` so card isn't empty
        return Some((
            0,
            String::new(),
            "♪  ·  ·  ·".to_string(),
            lines[0].text.clone(),
        ));
    }
    let idx = next_idx - 1;
    let prev = if idx > 0 {
        lines[idx - 1].text.clone()
    } else {
        String::new()
    };
    let current = lines[idx].text.clone();
    let next = lines
        .get(idx + 1)
        .map(|l| l.text.clone())
        .unwrap_or_default();
    Some((idx + 1, prev, current, next))
}

/// Parses LRC formatted text (`[mm:ss.xx]` or `[mm:ss.xxx]`, including multi-timestamp lines)
/// into a sorted `Vec<LyricLine>`.
pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let mut rest = line.trim();
        let mut timestamps = Vec::new();

        while rest.starts_with('[') {
            if let Some(close) = rest.find(']') {
                let tag = &rest[1..close];
                if let Some(ms) = parse_lrc_timestamp(tag) {
                    timestamps.push(ms);
                    rest = rest[close + 1..].trim_start();
                    continue;
                }
            }
            break;
        }

        if timestamps.is_empty() {
            continue;
        }
        let text = rest.trim();
        if text.is_empty() {
            continue;
        }
        for ts in timestamps {
            out.push(LyricLine {
                time_ms: ts,
                text: text.to_string(),
            });
        }
    }
    out.sort_by_key(|l| l.time_ms);
    out
}

fn parse_lrc_timestamp(tag: &str) -> Option<u64> {
    let (min_s, sec_part) = tag.split_once(':')?;
    let mins: u64 = min_s.trim().parse().ok()?;
    let (secs, frac_ms) = if let Some((s, f)) = sec_part.split_once('.') {
        let s_val: u64 = s.trim().parse().ok()?;
        let f_trim = f.trim();
        let f_val: u64 = f_trim.parse().ok()?;
        let ms = match f_trim.len() {
            1 => f_val * 100,
            2 => f_val * 10,
            3 => f_val,
            _ => f_val / 10u64.pow((f_trim.len() as u32).saturating_sub(3)),
        };
        (s_val, ms)
    } else {
        (sec_part.trim().parse().ok()?, 0)
    };
    Some(mins * 60_000 + secs * 1_000 + frac_ms)
}

fn cache_dir() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    let dir = PathBuf::from(appdata).join("PillDock").join("lyrics_cache");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir)
}

fn cache_file_path(track_key: &str) -> Option<PathBuf> {
    // Stable FNV-1a 64-bit hash for clean ASCII filenames
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in track_key.to_lowercase().as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    Some(cache_dir()?.join(format!("{:016x}.lrc", hash)))
}

fn load_or_fetch_lyrics(req: &LyricsRequest) -> CachedTrackLyrics {
    // 1. Disk cache hit
    if let Some(path) = cache_file_path(&req.track_key) {
        if let Ok(content) = std::fs::read_to_string(&path) {
            if content == "__INSTRUMENTAL__" {
                return CachedTrackLyrics::Instrumental;
            }
            let lines = parse_lrc(&content);
            if !lines.is_empty() {
                return CachedTrackLyrics::Synced(lines);
            }
        }
    }

    // 2. Clean title/artist for better LRCLIB matching (strip YouTube/Spotify suffixes like "(Official Video)")
    let clean_title = clean_track_name(&req.title);
    let clean_artist = clean_artist_name(&req.artist);

    // 3. Try exact LRCLIB /api/get first
    if let Some(res) = fetch_lrclib_get(&clean_title, &clean_artist, &req.album, req.duration_sec) {
        return save_and_convert(&req.track_key, res);
    }

    // 4. Fallback to LRCLIB /api/search
    if let Some(res) = fetch_lrclib_search(&clean_title, &clean_artist, req.duration_sec) {
        return save_and_convert(&req.track_key, res);
    }

    CachedTrackLyrics::NotFound
}

fn save_and_convert(track_key: &str, res: LrcLibResponse) -> CachedTrackLyrics {
    if res.instrumental {
        if let Some(path) = cache_file_path(track_key) {
            let _ = std::fs::write(path, "__INSTRUMENTAL__");
        }
        return CachedTrackLyrics::Instrumental;
    }
    if let Some(raw) = res.synced_lyrics {
        let lines = parse_lrc(&raw);
        if !lines.is_empty() {
            if let Some(path) = cache_file_path(track_key) {
                let _ = std::fs::write(path, &raw);
            }
            return CachedTrackLyrics::Synced(lines);
        }
    }
    CachedTrackLyrics::NotFound
}

fn fetch_lrclib_get(
    title: &str,
    artist: &str,
    album: &str,
    duration_sec: u64,
) -> Option<LrcLibResponse> {
    if title.is_empty() || artist.is_empty() {
        return None;
    }
    let mut url = format!(
        "https://lrclib.net/api/get?track_name={}&artist_name={}",
        url_encode(title),
        url_encode(artist),
    );
    if !album.trim().is_empty() {
        url.push_str("&album_name=");
        url.push_str(&url_encode(album.trim()));
    }
    if duration_sec > 0 {
        url.push_str(&format!("&duration={}", duration_sec));
    }
    let body = http_get(&url)?;
    let parsed: LrcLibResponse = serde_json::from_str(&body).ok()?;
    if parsed.instrumental || parsed.synced_lyrics.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false) {
        Some(parsed)
    } else {
        None
    }
}

fn fetch_lrclib_search(title: &str, artist: &str, duration_sec: u64) -> Option<LrcLibResponse> {
    if title.is_empty() {
        return None;
    }
    let url = if !artist.is_empty() {
        format!(
            "https://lrclib.net/api/search?track_name={}&artist_name={}",
            url_encode(title),
            url_encode(artist)
        )
    } else {
        format!("https://lrclib.net/api/search?q={}", url_encode(title))
    };
    let body = http_get(&url)?;
    let list: Vec<LrcLibResponse> = serde_json::from_str(&body).ok()?;

    // Prefer entries with syncedLyrics, closest in duration when known
    let mut best: Option<(u64, LrcLibResponse)> = None;
    for item in list {
        let has_synced = item
            .synced_lyrics
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        if !has_synced {
            continue;
        }
        let diff = if duration_sec > 0 {
            item.duration
                .map(|d| (d.round() as i64 - duration_sec as i64).unsigned_abs())
                .unwrap_or(999)
        } else {
            0
        };
        if best.as_ref().map(|(bd, _)| diff < *bd).unwrap_or(true) {
            best = Some((diff, item));
        }
    }
    best.map(|(_, item)| item)
}

fn http_get(url: &str) -> Option<String> {
    let out = Command::new("curl.exe")
        .args([
            "-s",
            "-L",
            "--max-time",
            "6",
            "-A",
            "PillDock/1.0 (https://github.com/pill-dock)",
            url,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn find_ascii_case_insensitive(haystack: &str, needle_ascii: &str) -> Option<usize> {
    let hb = haystack.as_bytes();
    let nb = needle_ascii.as_bytes();
    if nb.is_empty() || nb.len() > hb.len() {
        return None;
    }
    for i in 0..=(hb.len() - nb.len()) {
        if hb[i..i + nb.len()].eq_ignore_ascii_case(nb)
            && haystack.is_char_boundary(i)
            && haystack.is_char_boundary(i + nb.len())
        {
            return Some(i);
        }
    }
    None
}

fn clean_track_name(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    for pat in [
        "(Official Video)",
        "(Official Music Video)",
        "(Official Audio)",
        "[Official Video]",
        "[Official Audio]",
        "(Lyric Video)",
        "(Lyrics)",
        "[Lyrics]",
    ] {
        while let Some(pos) = find_ascii_case_insensitive(&s, pat) {
            s.replace_range(pos..pos + pat.len(), "");
        }
    }
    s.trim().to_string()
}

fn clean_artist_name(raw: &str) -> String {
    let s = raw.trim();
    // Strip " - Topic" suffix from YouTube Music auto-generated channels
    s.strip_suffix(" - Topic").unwrap_or(s).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lrc_handles_centiseconds_milliseconds_and_multi_tags() {
        let raw = "\
[ar:Test Artist]
[ti:Test Song]
[00:10.50]First line
[00:05.250][00:20.00]Repeated chorus
[00:15.0]Short frac
";
        let lines = parse_lrc(raw);
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0], LyricLine { time_ms: 5_250, text: "Repeated chorus".into() });
        assert_eq!(lines[1], LyricLine { time_ms: 10_500, text: "First line".into() });
        assert_eq!(lines[2], LyricLine { time_ms: 15_000, text: "Short frac".into() });
        assert_eq!(lines[3], LyricLine { time_ms: 20_000, text: "Repeated chorus".into() });
    }

    #[test]
    fn lookup_lines_returns_prev_current_next_accurately() {
        let lines = vec![
            LyricLine { time_ms: 5_000, text: "Line A".into() },
            LyricLine { time_ms: 10_000, text: "Line B".into() },
            LyricLine { time_ms: 15_000, text: "Line C".into() },
        ];
        // Intro before first line
        let (_, prev0, cur0, next0) = lookup_lines(&lines, 1_000).unwrap();
        assert_eq!(prev0, "");
        assert!(cur0.contains('♪'));
        assert_eq!(next0, "Line A");

        // During Line B
        let (_, prev1, cur1, next1) = lookup_lines(&lines, 11_000).unwrap();
        assert_eq!(prev1, "Line A");
        assert_eq!(cur1, "Line B");
        assert_eq!(next1, "Line C");
    }

    #[test]
    fn url_encode_escapes_spaces_and_unicode() {
        assert_eq!(url_encode("Hello World & More"), "Hello%20World%20%26%20More");
    }

    #[test]
    fn clean_track_name_handles_unicode_case_expansion_without_panic() {
        // Turkish capital I with dot (İ, 2 bytes) expands to 3 bytes on to_lowercase().
        let title = "İstanbul (Official Video)";
        assert_eq!(clean_track_name(title), "İstanbul");
    }
}
