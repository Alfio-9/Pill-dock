//! Asynchronous background loader for QuickLook previews.
//!
//! Runs on a single dedicated STA worker thread so disk I/O, WIC image decoding,
//! and high-res Shell icon extraction never block the UI thread. Stale requests
//! (e.g. rapid arrow-key navigation) are discarded in O(1) via `generation_id`.

use crate::core::icons::{extract_shell_icon, IconData};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{FILETIME, HWND, LPARAM, SYSTEMTIME, WPARAM};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Time::FileTimeToSystemTime;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const MAX_IMAGE_W: u32 = 1440;
const MAX_IMAGE_H: u32 = 960;
const MAX_TEXT_BYTES: usize = 256 * 1024;
const MAX_TEXT_LINES: usize = 2000;
const MAX_DIR_ITEMS_SCAN: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilePreviewKind {
    Image,
    Text(&'static str),
    Other,
}

pub enum QuickLookPayload {
    Image {
        width: u32,
        height: u32,
        orig_w: u32,
        orig_h: u32,
        bgra: Vec<u8>,
    },
    Text {
        lines: Vec<String>,
        truncated: bool,
        language: &'static str,
    },
    Info {
        icon: Option<IconData>,
        is_dir: bool,
        item_count: Option<(usize, bool)>,
        type_label: String,
    },
    Error(String),
}

pub struct QuickLookResult {
    pub generation: u64,
    pub path: PathBuf,
    pub file_name: String,
    pub size_bytes: u64,
    pub modified_str: String,
    pub small_icon: Option<IconData>,
    pub payload: QuickLookPayload,
}

pub struct QuickLookLoader {
    tx: mpsc::Sender<(u64, PathBuf)>,
    generation: Arc<AtomicU64>,
    latest: Arc<Mutex<Option<QuickLookResult>>>,
}

impl QuickLookLoader {
    pub fn start(notify_hwnd: HWND, notify_msg: u32) -> Self {
        let (tx, rx) = mpsc::channel::<(u64, PathBuf)>();
        let generation = Arc::new(AtomicU64::new(0));
        let latest = Arc::new(Mutex::new(None));

        let gen_bg = Arc::clone(&generation);
        let latest_bg = Arc::clone(&latest);
        let hwnd_raw = notify_hwnd.0 as isize;

        let _ = thread::Builder::new()
            .name("pilldock-quicklook".to_string())
            .spawn(move || {
                let com_ok =
                    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
                while let Ok((mut req_gen, mut req_path)) = rx.recv() {
                    // Drain queued requests so rapid arrow navigation only loads the latest file.
                    while let Ok((g, p)) = rx.try_recv() {
                        req_gen = g;
                        req_path = p;
                    }
                    if req_gen < gen_bg.load(Ordering::Acquire) {
                        continue;
                    }

                    let res = load_preview(req_gen, req_path, &gen_bg);
                    if req_gen < gen_bg.load(Ordering::Acquire) {
                        continue;
                    }
                    if let Ok(mut guard) = latest_bg.lock() {
                        *guard = Some(res);
                    }
                    unsafe {
                        let h = HWND(hwnd_raw as *mut std::ffi::c_void);
                        let _ = PostMessageW(h, notify_msg, WPARAM(req_gen as usize), LPARAM(0));
                    }
                }
                if com_ok {
                    unsafe { CoUninitialize() };
                }
            });

        Self {
            tx,
            generation,
            latest,
        }
    }

    pub fn request(&self, path: PathBuf) -> u64 {
        let g = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.tx.send((g, path));
        g
    }

    pub fn cancel_pending(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut guard) = self.latest.lock() {
            *guard = None;
        }
    }

    pub fn take_latest(&self) -> Option<QuickLookResult> {
        let cur = self.generation.load(Ordering::Acquire);
        let mut guard = self.latest.lock().ok()?;
        let res = guard.take()?;
        if res.generation == cur {
            Some(res)
        } else {
            None
        }
    }
}

pub fn classify_extension(path: &Path) -> FilePreviewKind {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "ico" | "tif" | "tiff" | "jfif") => {
            FilePreviewKind::Image
        }
        Some("rs") => FilePreviewKind::Text("Rust"),
        Some("toml") => FilePreviewKind::Text("TOML"),
        Some("json" | "jsonc") => FilePreviewKind::Text("JSON"),
        Some("yaml" | "yml") => FilePreviewKind::Text("YAML"),
        Some("md" | "markdown") => FilePreviewKind::Text("Markdown"),
        Some("txt" | "text" | "nfo") => FilePreviewKind::Text("Testo"),
        Some("log") => FilePreviewKind::Text("Log"),
        Some("py" | "pyw") => FilePreviewKind::Text("Python"),
        Some("js" | "mjs" | "cjs") => FilePreviewKind::Text("JavaScript"),
        Some("ts" | "mts") => FilePreviewKind::Text("TypeScript"),
        Some("jsx" | "tsx") => FilePreviewKind::Text("React"),
        Some("html" | "htm") => FilePreviewKind::Text("HTML"),
        Some("css" | "scss" | "less") => FilePreviewKind::Text("CSS"),
        Some("c" | "h") => FilePreviewKind::Text("C"),
        Some("cpp" | "cc" | "cxx" | "hpp") => FilePreviewKind::Text("C++"),
        Some("cs") => FilePreviewKind::Text("C#"),
        Some("java") => FilePreviewKind::Text("Java"),
        Some("go") => FilePreviewKind::Text("Go"),
        Some("sql") => FilePreviewKind::Text("SQL"),
        Some("xml" | "svg" | "xaml" | "csproj" | "plist") => FilePreviewKind::Text("XML"),
        Some("sh" | "bash" | "zsh") => FilePreviewKind::Text("Shell"),
        Some("ps1" | "psm1") => FilePreviewKind::Text("PowerShell"),
        Some("bat" | "cmd") => FilePreviewKind::Text("Batch"),
        Some("ini" | "cfg" | "conf" | "env" | "properties" | "gitignore" | "editorconfig") => {
            FilePreviewKind::Text("Config")
        }
        Some("csv" | "tsv") => FilePreviewKind::Text("CSV"),
        _ => {
            // Extensionless well-known text files (README, LICENSE, Dockerfile, Makefile)
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_ascii_lowercase());
            match name.as_deref() {
                Some("readme" | "license" | "makefile" | "dockerfile" | ".gitignore" | ".env") => {
                    FilePreviewKind::Text("Testo")
                }
                _ => FilePreviewKind::Other,
            }
        }
    }
}

fn load_preview(generation: u64, path: PathBuf, gen_atomic: &AtomicU64) -> QuickLookResult {
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string());
    let path_str = path.to_string_lossy().to_string();

    let meta = match fs::metadata(&path) {
        Ok(m) => m,
        Err(e) => {
            return QuickLookResult {
                generation,
                path,
                file_name,
                size_bytes: 0,
                modified_str: String::new(),
                small_icon: None,
                payload: QuickLookPayload::Error(format!(
                    "Impossibile leggere il file ({})",
                    friendly_io_error(&e)
                )),
            };
        }
    };

    let is_dir = meta.is_dir();
    let size_bytes = if is_dir { 0 } else { meta.len() };
    let modified_str = meta
        .modified()
        .ok()
        .map(format_system_time)
        .unwrap_or_default();
    let small_icon = extract_shell_icon(&path_str, 24);

    if generation < gen_atomic.load(Ordering::Acquire) {
        return QuickLookResult {
            generation,
            path,
            file_name,
            size_bytes,
            modified_str,
            small_icon,
            payload: QuickLookPayload::Error(String::new()),
        };
    }

    if is_dir {
        let item_count = count_dir_items(&path, MAX_DIR_ITEMS_SCAN);
        let icon = extract_shell_icon(&path_str, 128);
        return QuickLookResult {
            generation,
            path,
            file_name,
            size_bytes: 0,
            modified_str,
            small_icon,
            payload: QuickLookPayload::Info {
                icon,
                is_dir: true,
                item_count,
                type_label: "Cartella".to_string(),
            },
        };
    }

    let payload = match classify_extension(&path) {
        FilePreviewKind::Image => match decode_image_wic(&path, MAX_IMAGE_W, MAX_IMAGE_H) {
            Some((width, height, orig_w, orig_h, bgra)) => QuickLookPayload::Image {
                width,
                height,
                orig_w,
                orig_h,
                bgra,
            },
            None => build_info_fallback(&path, &path_str),
        },
        FilePreviewKind::Text(language) => match read_text_preview(&path, size_bytes) {
            Ok(Some((lines, truncated))) => QuickLookPayload::Text {
                lines,
                truncated,
                language,
            },
            Ok(None) => build_info_fallback(&path, &path_str),
            Err(msg) => QuickLookPayload::Error(msg),
        },
        FilePreviewKind::Other => build_info_fallback(&path, &path_str),
    };

    QuickLookResult {
        generation,
        path,
        file_name,
        size_bytes,
        modified_str,
        small_icon,
        payload,
    }
}

fn build_info_fallback(path: &Path, path_str: &str) -> QuickLookPayload {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_uppercase())
        .unwrap_or_default();
    let type_label = if ext.is_empty() {
        "File".to_string()
    } else {
        format!("File {}", ext)
    };
    let icon = extract_shell_icon(path_str, 128);
    QuickLookPayload::Info {
        icon,
        is_dir: false,
        item_count: None,
        type_label,
    }
}

fn count_dir_items(path: &Path, cap: usize) -> Option<(usize, bool)> {
    let rd = fs::read_dir(path).ok()?;
    let mut n = 0usize;
    for entry in rd {
        if entry.is_ok() {
            n += 1;
            if n > cap {
                return Some((cap, true));
            }
        }
    }
    Some((n, false))
}

fn read_text_preview(path: &Path, total_bytes: u64) -> Result<Option<(Vec<String>, bool)>, String> {
    let file = File::open(path)
        .map_err(|e| format!("Impossibile aprire il file ({})", friendly_io_error(&e)))?;
    let mut buf = Vec::with_capacity((total_bytes as usize).min(MAX_TEXT_BYTES));
    file.take(MAX_TEXT_BYTES as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Errore lettura file ({})", friendly_io_error(&e)))?;

    let bytes_truncated = total_bytes > MAX_TEXT_BYTES as u64;
    Ok(decode_text_bytes(&buf, bytes_truncated))
}

pub fn decode_text_bytes(buf: &[u8], bytes_truncated: bool) -> Option<(Vec<String>, bool)> {
    // Handle UTF-16 LE BOM cleanly; otherwise reject files containing NUL bytes in the prefix.
    let decoded: String = if buf.len() >= 2 && buf[0] == 0xFF && buf[1] == 0xFE {
        let u16s: Vec<u16> = buf[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        let check_len = buf.len().min(4096);
        if buf[..check_len].contains(&0) {
            return None;
        }
        let slice = if buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
            &buf[3..]
        } else {
            buf
        };
        String::from_utf8_lossy(slice).into_owned()
    };

    let mut lines = Vec::new();
    let mut lines_truncated = false;
    for raw in decoded.lines() {
        if lines.len() >= MAX_TEXT_LINES {
            lines_truncated = true;
            break;
        }
        let clean = if raw.contains('\t') {
            raw.replace('\t', "    ")
        } else {
            raw.to_string()
        };
        lines.push(clean);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    Some((lines, bytes_truncated || lines_truncated))
}

/// Decodes any WIC-supported image into premultiplied PBGRA, downscaling proportionally
/// when larger than `max_w x max_h` to keep memory bounded even on high-MP photos.
fn decode_image_wic(path: &Path, max_w: u32, max_h: u32) -> Option<(u32, u32, u32, u32, Vec<u8>)> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let wide: Vec<u16> = OsStr::new(path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                windows::Win32::Foundation::GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let mut orig_w = 0u32;
        let mut orig_h = 0u32;
        frame.GetSize(&mut orig_w, &mut orig_h).ok()?;
        if orig_w == 0 || orig_h == 0 {
            return None;
        }

        let (dst_w, dst_h) = fit_dimensions(orig_w, orig_h, max_w, max_h);
        let source: IWICBitmapSource = if dst_w != orig_w || dst_h != orig_h {
            let scaler = factory.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(&frame, dst_w, dst_h, WICBitmapInterpolationModeFant)
                .ok()?;
            scaler.into()
        } else {
            frame.into()
        };

        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &source,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let stride = dst_w.checked_mul(4)?;
        let total = (stride as usize).checked_mul(dst_h as usize)?;
        let mut bgra = vec![0u8; total];
        converter.CopyPixels(std::ptr::null(), stride, &mut bgra).ok()?;
        Some((dst_w, dst_h, orig_w, orig_h, bgra))
    }
}

pub fn fit_dimensions(orig_w: u32, orig_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if orig_w <= max_w && orig_h <= max_h {
        return (orig_w, orig_h);
    }
    let sx = max_w as f64 / orig_w as f64;
    let sy = max_h as f64 / orig_h as f64;
    let s = sx.min(sy);
    (
        ((orig_w as f64 * s).round() as u32).max(1),
        ((orig_h as f64 * s).round() as u32).max(1),
    )
}

pub fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.2} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
    }
}

fn format_system_time(t: SystemTime) -> String {
    let Ok(dur) = t.duration_since(UNIX_EPOCH) else {
        return String::new();
    };
    // Convert Unix epoch seconds to Windows FILETIME (100-ns intervals since 1601-01-01)
    let ticks = dur.as_secs().saturating_mul(10_000_000) + 116_444_736_000_000_000;
    let ft = FILETIME {
        dwLowDateTime: (ticks & 0xFFFF_FFFF) as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut local_ft = FILETIME::default();
    let mut st = SYSTEMTIME::default();
    unsafe {
        if FileTimeToLocalFileTime(&ft, &mut local_ft).is_ok()
            && FileTimeToSystemTime(&local_ft, &mut st).is_ok()
        {
            return format!(
                "{:02}/{:02}/{:04} {:02}:{:02}",
                st.wDay, st.wMonth, st.wYear, st.wHour, st.wMinute
            );
        }
    }
    String::new()
}

fn friendly_io_error(err: &std::io::Error) -> &'static str {
    match err.kind() {
        std::io::ErrorKind::PermissionDenied => "accesso negato",
        std::io::ErrorKind::NotFound => "file non trovato",
        _ => "file in uso o illeggibile",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_extension_recognizes_images_code_and_fallback() {
        assert_eq!(classify_extension(Path::new("photo.PNG")), FilePreviewKind::Image);
        assert_eq!(classify_extension(Path::new("main.rs")), FilePreviewKind::Text("Rust"));
        assert_eq!(classify_extension(Path::new("Cargo.toml")), FilePreviewKind::Text("TOML"));
        assert_eq!(classify_extension(Path::new("README")), FilePreviewKind::Text("Testo"));
        assert_eq!(classify_extension(Path::new("archive.zip")), FilePreviewKind::Other);
    }

    #[test]
    fn format_file_size_formats_bytes_kb_mb_gb() {
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(2048), "2.0 KB");
        assert_eq!(format_file_size(3 * 1024 * 1024), "3.00 MB");
    }

    #[test]
    fn decode_text_bytes_handles_utf8_truncation_and_rejects_binary() {
        let (lines, trunc) = decode_text_bytes(b"line1\n\tline2\r\nline3", false).unwrap();
        assert_eq!(lines, vec!["line1", "    line2", "line3"]);
        assert!(!trunc);

        let (_, trunc2) = decode_text_bytes(b"hello", true).unwrap();
        assert!(trunc2);

        assert!(decode_text_bytes(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR", false).is_none());
    }

    #[test]
    fn fit_dimensions_preserves_aspect_and_bounds() {
        assert_eq!(fit_dimensions(800, 600, 1440, 960), (800, 600));
        assert_eq!(fit_dimensions(4000, 2000, 1440, 960), (1440, 720));
        assert_eq!(fit_dimensions(2000, 4000, 1440, 960), (480, 960));
    }
}
