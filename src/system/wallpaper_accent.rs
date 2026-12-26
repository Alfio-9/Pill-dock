use crate::core::config::set_wallpaper_accent_rgb;
use std::fs;
use std::path::PathBuf;
use std::time::{Instant, SystemTime};
use windows::core::PCWSTR;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

/// Watches the active Windows desktop wallpaper and extracts a vibrant Material You
/// accent color whenever the wallpaper file or saturation boost changes.
pub struct WallpaperAccentWatcher {
    last_check: Option<Instant>,
    last_path: String,
    last_mtime: Option<SystemTime>,
    last_boost: f32,
    initialized: bool,
}

impl WallpaperAccentWatcher {
    pub fn new() -> Self {
        Self {
            last_check: None,
            last_path: String::new(),
            last_mtime: None,
            last_boost: 1.25,
            initialized: false,
        }
    }

    /// Polls at most once every 4 seconds (0% CPU when wallpaper hasn't changed).
    /// Returns `true` if the extracted dynamic accent color changed.
    pub fn poll(&mut self, enabled: bool, auto_refresh: bool, boost: f32) -> bool {
        if !enabled {
            return false;
        }
        let boost_clamped = boost.clamp(0.8, 1.8);
        let boost_changed = (boost_clamped - self.last_boost).abs() > 0.02;

        if self.initialized && !boost_changed {
            if !auto_refresh {
                return false;
            }
            if let Some(prev) = self.last_check {
                if prev.elapsed().as_secs() < 4 {
                    return false;
                }
            }
        }
        self.last_check = Some(Instant::now());

        let Some(path) = get_current_wallpaper_path() else {
            return false;
        };
        let path_str = path.to_string_lossy().to_string();
        let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok();

        if self.initialized
            && !boost_changed
            && path_str == self.last_path
            && mtime == self.last_mtime
        {
            return false;
        }

        self.refresh_from_path(&path, path_str, mtime, boost_clamped)
    }

    /// Forces an immediate re-extraction from the active Windows wallpaper.
    pub fn force_refresh(&mut self, boost: f32) -> bool {
        let boost_clamped = boost.clamp(0.8, 1.8);
        self.last_check = Some(Instant::now());
        let Some(path) = get_current_wallpaper_path() else {
            return false;
        };
        let path_str = path.to_string_lossy().to_string();
        let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok();
        self.refresh_from_path(&path, path_str, mtime, boost_clamped)
    }

    fn refresh_from_path(
        &mut self,
        path: &PathBuf,
        path_str: String,
        mtime: Option<SystemTime>,
        boost: f32,
    ) -> bool {
        let Some(bgra) = decode_wallpaper_thumbnail_wic(path, 64, 64) else {
            return false;
        };
        let (r, g, b) = extract_material_you_accent(&bgra, boost);
        set_wallpaper_accent_rgb(r, g, b);
        self.last_path = path_str;
        self.last_mtime = mtime;
        self.last_boost = boost;
        self.initialized = true;
        true
    }
}

/// Queries the current Windows desktop wallpaper path, falling back to TranscodedWallpaper.
pub fn get_current_wallpaper_path() -> Option<PathBuf> {
    let mut buf = [0u16; 520];
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    if ok {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
        if !s.is_empty() {
            let p = PathBuf::from(&s);
            if p.exists() {
                return Some(p);
            }
        }
    }

    // Fallback: Windows stores the active transcoded wallpaper here (e.g. Spotlight / Slideshow)
    if let Ok(appdata) = std::env::var("APPDATA") {
        let p = PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Themes")
            .join("TranscodedWallpaper");
        if p.exists() {
            return Some(p);
        }
    }
    None
}

/// Decodes the wallpaper directly into a tiny 64x64 PBGRA thumbnail via WIC (~16 KB transient RAM).
fn decode_wallpaper_thumbnail_wic(path: &PathBuf, target_w: u32, target_h: u32) -> Option<Vec<u8>> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                windows::Win32::Foundation::GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;

        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, target_w, target_h, WICBitmapInterpolationModeFant)
            .ok()?;

        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let stride = target_w * 4;
        let mut bgra = vec![0u8; (stride * target_h) as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut bgra)
            .ok()?;
        Some(bgra)
    }
}

/// Extracts a vibrant, readable Material You accent `(r, g, b)` in `0.0..=1.0`
/// from a premultiplied BGRA pixel buffer using hue-bucketed chroma weighting.
pub(crate) fn extract_material_you_accent(bgra: &[u8], boost: f32) -> (f32, f32, f32) {
    // 12 hue buckets (30° each) to avoid averaging complementary colors into gray
    let mut bucket_r = [0.0f64; 12];
    let mut bucket_g = [0.0f64; 12];
    let mut bucket_b = [0.0f64; 12];
    let mut bucket_w = [0.0f64; 12];

    for px in bgra.chunks_exact(4) {
        let a = px[3] as f32 / 255.0;
        if a < 0.5 {
            continue;
        }
        let b = (px[0] as f32 / 255.0 / a).clamp(0.0, 1.0);
        let g = (px[1] as f32 / 255.0 / a).clamp(0.0, 1.0);
        let r = (px[2] as f32 / 255.0 / a).clamp(0.0, 1.0);

        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let delta = max_c - min_c;
        let sat = if max_c > 0.01 { delta / max_c } else { 0.0 };
        let lum = 0.299 * r + 0.587 * g + 0.114 * b;

        if sat < 0.08 || lum < 0.08 || lum > 0.95 {
            continue;
        }

        let hue = if delta < 1e-4 {
            0.0
        } else if (max_c - r).abs() < 1e-4 {
            ((g - b) / delta).rem_euclid(6.0)
        } else if (max_c - g).abs() < 1e-4 {
            ((b - r) / delta) + 2.0
        } else {
            ((r - g) / delta) + 4.0
        };
        let idx = ((hue * 2.0).floor() as usize).min(11);

        // Favor rich mid-tones so the accent pops cleanly on dark glass UI
        let lum_w = 1.0 - ((lum - 0.54).abs() * 1.4).min(0.8);
        let w = ((sat * sat * 4.0 + 0.1) * lum_w) as f64;
        bucket_r[idx] += r as f64 * w;
        bucket_g[idx] += g as f64 * w;
        bucket_b[idx] += b as f64 * w;
        bucket_w[idx] += w;
    }

    let mut best_idx = 0usize;
    let mut best_w = 0.0f64;
    for i in 0..12 {
        if bucket_w[i] > best_w {
            best_w = bucket_w[i];
            best_idx = i;
        }
    }

    if best_w < 1e-3 {
        return (0.45, 0.72, 1.0);
    }

    let mut r = (bucket_r[best_idx] / best_w) as f32;
    let mut g = (bucket_g[best_idx] / best_w) as f32;
    let mut b = (bucket_b[best_idx] / best_w) as f32;

    // Apply user-configurable vibrancy boost
    let avg = (r + g + b) / 3.0;
    let b_fac = boost.clamp(0.8, 1.8);
    r = (avg + (r - avg) * b_fac).clamp(0.08, 1.0);
    g = (avg + (g - avg) * b_fac).clamp(0.08, 1.0);
    b = (avg + (b - avg) * b_fac).clamp(0.08, 1.0);

    // Ensure minimum brightness so dark wallpapers still yield a visible accent
    let lum = 0.299 * r + 0.587 * g + 0.114 * b;
    if lum < 0.42 && lum > 0.01 {
        let lift = (0.42 / lum).min(2.2);
        r = (r * lift).min(1.0);
        g = (g * lift).min(1.0);
        b = (b * lift).min(1.0);
    }

    (r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_material_you_accent_picks_dominant_hue_without_graying() {
        // 75% vibrant cyan-blue, 25% orange -> should pick cyan-blue, not gray
        let mut buf = Vec::new();
        for _ in 0..75 {
            buf.extend_from_slice(&[240, 180, 40, 255]); // BGRA -> R=40, G=180, B=240
        }
        for _ in 0..25 {
            buf.extend_from_slice(&[30, 140, 240, 255]); // BGRA -> orange
        }
        let (r, g, b) = extract_material_you_accent(&buf, 1.25);
        assert!(b > r && b > 0.7, "expected cyan-blue dominance, got ({r}, {g}, {b})");
        assert!(g > r);
    }
}
