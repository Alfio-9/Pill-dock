use crate::core::icons::IconData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};

#[derive(Clone)]
pub struct MediaState {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub is_playing: bool,
    pub track_key: String,
    pub album_art: Option<Arc<IconData>>,
    pub accent_rgb: (f32, f32, f32),
    /// Playback position in milliseconds at `sampled_at`.
    pub position_ms: u64,
    /// Track duration in milliseconds (0 if unknown).
    pub duration_ms: u64,
    /// Monotonic instant when `position_ms` was sampled from SMTC.
    pub sampled_at: Instant,
}

impl MediaState {
    /// Returns the smoothly interpolated playback position in milliseconds.
    /// Freezes automatically when paused and clamps to `duration_ms` when known.
    pub fn interpolated_position_ms(&self) -> u64 {
        let pos = if self.is_playing {
            self.position_ms
                .saturating_add(self.sampled_at.elapsed().as_millis() as u64)
        } else {
            self.position_ms
        };
        if self.duration_ms > 0 {
            pos.min(self.duration_ms)
        } else {
            pos
        }
    }
}

pub enum MediaCommand {
    TogglePlayPause,
    Next,
    Previous,
}

pub struct MediaController {
    enabled: Arc<AtomicBool>,
    state: Arc<Mutex<Option<MediaState>>>,
    tx: mpsc::Sender<MediaCommand>,
}

impl MediaController {
    pub fn start(initial_enabled: bool) -> Self {
        let enabled = Arc::new(AtomicBool::new(initial_enabled));
        let state = Arc::new(Mutex::new(None));
        let (tx, rx) = mpsc::channel::<MediaCommand>();
        let enabled_bg = Arc::clone(&enabled);
        let state_bg = Arc::clone(&state);

        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            media_worker_loop(enabled_bg, state_bg, rx);
            unsafe {
                CoUninitialize();
            }
        });

        Self { enabled, state, tx }
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
        if !on {
            if let Ok(mut guard) = self.state.lock() {
                *guard = None;
            }
        }
    }

    pub fn snapshot(&self) -> Option<MediaState> {
        if !self.enabled.load(Ordering::Relaxed) {
            return None;
        }
        self.state.lock().ok().and_then(|g| g.clone())
    }

    pub fn send(&self, cmd: MediaCommand) {
        let _ = self.tx.send(cmd);
    }
}

fn media_worker_loop(
    enabled: Arc<AtomicBool>,
    state: Arc<Mutex<Option<MediaState>>>,
    rx: mpsc::Receiver<MediaCommand>,
) {
    let mut manager: Option<GlobalSystemMediaTransportControlsSessionManager> = None;
    let mut last_track_key = String::new();
    let mut cached_art: Option<Arc<IconData>> = None;

    loop {
        let is_on = enabled.load(Ordering::Relaxed);
        if is_on && manager.is_none() {
            if let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() {
                if let Ok(mgr) = op.get() {
                    manager = Some(mgr);
                }
            }
        }

        // Handle any pending commands first (works even when visual media UI is off)
        while let Ok(cmd) = rx.try_recv() {
            if manager.is_none() {
                if let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() {
                    if let Ok(mgr) = op.get() {
                        manager = Some(mgr);
                    }
                }
            }
            if let Some(mgr) = &manager {
                if let Ok(session) = mgr.GetCurrentSession() {
                    match cmd {
                        MediaCommand::TogglePlayPause => {
                            if let Ok(op) = session.TryTogglePlayPauseAsync() {
                                let _ = op.get();
                            }
                        }
                        MediaCommand::Next => {
                            if let Ok(op) = session.TrySkipNextAsync() {
                                let _ = op.get();
                            }
                        }
                        MediaCommand::Previous => {
                            if let Ok(op) = session.TrySkipPreviousAsync() {
                                let _ = op.get();
                            }
                        }
                    }
                }
            }
        }

        if !is_on {
            last_track_key.clear();
            cached_art = None;
            match rx.recv_timeout(Duration::from_millis(600)) {
                Ok(cmd) => {
                    if manager.is_none() {
                        if let Ok(op) =
                            GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                        {
                            if let Ok(mgr) = op.get() {
                                manager = Some(mgr);
                            }
                        }
                    }
                    if let Some(mgr) = &manager {
                        if let Ok(session) = mgr.GetCurrentSession() {
                            match cmd {
                                MediaCommand::TogglePlayPause => {
                                    if let Ok(op) = session.TryTogglePlayPauseAsync() {
                                        let _ = op.get();
                                    }
                                }
                                MediaCommand::Next => {
                                    if let Ok(op) = session.TrySkipNextAsync() {
                                        let _ = op.get();
                                    }
                                }
                                MediaCommand::Previous => {
                                    if let Ok(op) = session.TrySkipPreviousAsync() {
                                        let _ = op.get();
                                    }
                                }
                            }
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            continue;
        }

        // Poll current SMTC session
        let new_state = if let Some(mgr) = &manager {
            query_current_media(mgr, &mut last_track_key, &mut cached_art)
        } else {
            None
        };

        if let Ok(mut guard) = state.lock() {
            *guard = new_state;
        }

        // Wait up to 450ms or wake immediately on a command (keeps seek/pause sync snappy)
        match rx.recv_timeout(Duration::from_millis(450)) {
            Ok(cmd) => {
                if let Some(mgr) = &manager {
                    if let Ok(session) = mgr.GetCurrentSession() {
                        match cmd {
                            MediaCommand::TogglePlayPause => {
                                if let Ok(op) = session.TryTogglePlayPauseAsync() {
                                    let _ = op.get();
                                }
                            }
                            MediaCommand::Next => {
                                if let Ok(op) = session.TrySkipNextAsync() {
                                    let _ = op.get();
                                }
                            }
                            MediaCommand::Previous => {
                                if let Ok(op) = session.TrySkipPreviousAsync() {
                                    let _ = op.get();
                                }
                            }
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn query_current_media(
    mgr: &GlobalSystemMediaTransportControlsSessionManager,
    last_track_key: &mut String,
    cached_art: &mut Option<Arc<IconData>>,
) -> Option<MediaState> {
    let session = mgr.GetCurrentSession().ok()?;
    let playback = session.GetPlaybackInfo().ok()?;
    let status = playback.PlaybackStatus().ok()?;

    let is_playing = match status {
        GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing => true,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused => false,
        _ => return None,
    };

    let props = session.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let title = props.Title().ok().map(|s| s.to_string()).unwrap_or_default();
    let artist = props
        .Artist()
        .ok()
        .map(|s| s.to_string())
        .unwrap_or_default();
    let album = props
        .AlbumTitle()
        .ok()
        .map(|s| s.to_string())
        .unwrap_or_default();

    if title.trim().is_empty() {
        return None;
    }

    // Read SMTC timeline (100-nanosecond ticks -> milliseconds)
    let (position_ms, duration_ms) = if let Ok(tl) = session.GetTimelineProperties() {
        let start = tl.StartTime().map(|t| t.Duration.max(0) as u64).unwrap_or(0);
        let end = tl.EndTime().map(|t| t.Duration.max(0) as u64).unwrap_or(0);
        let pos = tl.Position().map(|t| t.Duration.max(0) as u64).unwrap_or(0);
        let rel_pos_ms = pos.saturating_sub(start) / 10_000;
        let dur_ms = end.saturating_sub(start) / 10_000;
        (rel_pos_ms, dur_ms)
    } else {
        (0, 0)
    };

    let track_key = format!("{}||{}", title, artist);
    if track_key != *last_track_key {
        *last_track_key = track_key.clone();
        *cached_art = props
            .Thumbnail()
            .ok()
            .and_then(|thumb_ref| decode_thumbnail_ref(&thumb_ref))
            .map(Arc::new);
    }

    let accent_rgb = cached_art
        .as_deref()
        .map(extract_dominant_color)
        .unwrap_or((0.35, 0.55, 0.95));

    Some(MediaState {
        title,
        artist,
        album,
        is_playing,
        track_key,
        album_art: cached_art.clone(),
        accent_rgb,
        position_ms,
        duration_ms,
        sampled_at: Instant::now(),
    })
}

/// Extracts a vibrant dominant RGB accent color (0.0..1.0) from premultiplied BGRA album art.
fn extract_dominant_color(icon: &IconData) -> (f32, f32, f32) {
    let mut sum_r = 0.0f64;
    let mut sum_g = 0.0f64;
    let mut sum_b = 0.0f64;
    let mut total_w = 0.0f64;

    // Sample every 4th pixel for speed
    for px in icon.bgra.chunks_exact(4).step_by(4) {
        let a = px[3] as f32 / 255.0;
        if a < 0.5 {
            continue;
        }
        let b = (px[0] as f32 / 255.0 / a).clamp(0.0, 1.0);
        let g = (px[1] as f32 / 255.0 / a).clamp(0.0, 1.0);
        let r = (px[2] as f32 / 255.0 / a).clamp(0.0, 1.0);

        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let sat = if max_c > 0.01 {
            (max_c - min_c) / max_c
        } else {
            0.0
        };
        let lum = 0.299 * r + 0.587 * g + 0.114 * b;

        // Favor vibrant mid-to-bright colors, downweight near-black and near-white
        let lum_weight = if lum < 0.12 || lum > 0.92 { 0.15 } else { 1.0 };
        let w = ((sat * sat * 3.0 + 0.08) * lum_weight) as f64;

        sum_r += r as f64 * w;
        sum_g += g as f64 * w;
        sum_b += b as f64 * w;
        total_w += w;
    }

    if total_w < 1e-3 {
        return (0.35, 0.55, 0.95);
    }

    let mut r = (sum_r / total_w) as f32;
    let mut g = (sum_g / total_w) as f32;
    let mut b = (sum_b / total_w) as f32;

    // Gentle saturation boost so the obsidian ambient glow feels rich yet tasteful
    let avg = (r + g + b) / 3.0;
    r = (avg + (r - avg) * 1.25).clamp(0.08, 1.0);
    g = (avg + (g - avg) * 1.25).clamp(0.08, 1.0);
    b = (avg + (b - avg) * 1.25).clamp(0.08, 1.0);
    (r, g, b)
}

fn decode_thumbnail_ref(thumb_ref: &IRandomAccessStreamReference) -> Option<IconData> {
    let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 10 * 1024 * 1024 {
        return None;
    }

    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    reader.LoadAsync(size as u32).ok()?.get().ok()?;

    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes).ok()?;

    decode_image_bytes_wic(&bytes, 192, 192)
}

fn decode_image_bytes_wic(bytes: &[u8], target_w: u32, target_h: u32) -> Option<IconData> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let wic_stream = factory.CreateStream().ok()?;
        wic_stream.InitializeFromMemory(bytes).ok()?;

        let decoder = factory
            .CreateDecoderFromStream(&wic_stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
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
        converter.CopyPixels(std::ptr::null(), stride, &mut bgra).ok()?;

        Some(IconData {
            width: target_w,
            height: target_h,
            bgra,
        })
    }
}
