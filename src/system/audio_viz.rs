use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::GUID;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};

const WAVE_FORMAT_PCM: u16 = 0x0001;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const KSDATAFORMAT_SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID =
    GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SampleFormat {
    Float32,
    Pcm16,
    Pcm24,
    Pcm32,
    Unsupported,
}

impl SampleFormat {
    fn bytes_per_sample(self) -> usize {
        match self {
            SampleFormat::Float32 | SampleFormat::Pcm32 => 4,
            SampleFormat::Pcm24 => 3,
            SampleFormat::Pcm16 => 2,
            SampleFormat::Unsupported => 0,
        }
    }
}

pub(crate) fn classify_sample_format(
    format_tag: u16,
    bits_per_sample: u16,
    subformat: Option<GUID>,
) -> SampleFormat {
    let is_float = match format_tag {
        WAVE_FORMAT_IEEE_FLOAT => true,
        WAVE_FORMAT_EXTENSIBLE => subformat == Some(KSDATAFORMAT_SUBTYPE_IEEE_FLOAT),
        _ => false,
    };
    let is_pcm = match format_tag {
        WAVE_FORMAT_PCM => true,
        WAVE_FORMAT_EXTENSIBLE => subformat == Some(KSDATAFORMAT_SUBTYPE_PCM),
        _ => false,
    };

    if is_float && bits_per_sample == 32 {
        SampleFormat::Float32
    } else if is_pcm {
        match bits_per_sample {
            16 => SampleFormat::Pcm16,
            24 => SampleFormat::Pcm24,
            32 => SampleFormat::Pcm32,
            _ => SampleFormat::Unsupported,
        }
    } else {
        SampleFormat::Unsupported
    }
}

unsafe fn detect_sample_format(mix_ptr: *const WAVEFORMATEX) -> SampleFormat {
    let wf = std::ptr::read_unaligned(mix_ptr);
    let subformat = if wf.wFormatTag == WAVE_FORMAT_EXTENSIBLE && wf.cbSize >= 22 {
        let ext = std::ptr::read_unaligned(mix_ptr as *const WAVEFORMATEXTENSIBLE);
        Some(ext.SubFormat)
    } else {
        None
    };
    classify_sample_format(wf.wFormatTag, wf.wBitsPerSample, subformat)
}

pub(crate) fn decode_mono_samples(
    raw: &[u8],
    frames: usize,
    channels: usize,
    fmt: SampleFormat,
    out: &mut Vec<f32>,
) {
    let bps = fmt.bytes_per_sample();
    if bps == 0 || channels == 0 || frames == 0 {
        return;
    }
    let frame_bytes = channels.saturating_mul(bps);
    if frame_bytes == 0 {
        return;
    }
    let safe_frames = frames.min(raw.len() / frame_bytes);
    let inv_ch = 1.0 / (channels as f32);

    for f in 0..safe_frames {
        let base = f * frame_bytes;
        let mut sum = 0.0_f32;
        for c in 0..channels {
            let off = base + c * bps;
            let sample = match fmt {
                SampleFormat::Float32 => {
                    let v = f32::from_le_bytes([
                        raw[off],
                        raw[off + 1],
                        raw[off + 2],
                        raw[off + 3],
                    ]);
                    if v.is_finite() {
                        v.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    }
                }
                SampleFormat::Pcm16 => {
                    let v = i16::from_le_bytes([raw[off], raw[off + 1]]);
                    (v as f32) / 32768.0
                }
                SampleFormat::Pcm24 => {
                    // Sign-extend 24-bit signed little-endian integer into i32
                    let v = ((raw[off] as i32) << 8
                        | (raw[off + 1] as i32) << 16
                        | (raw[off + 2] as i32) << 24)
                        >> 8;
                    (v as f32) / 8_388_608.0
                }
                SampleFormat::Pcm32 => {
                    let v = i32::from_le_bytes([
                        raw[off],
                        raw[off + 1],
                        raw[off + 2],
                        raw[off + 3],
                    ]);
                    (v as f32) / 2_147_483_648.0
                }
                SampleFormat::Unsupported => 0.0,
            };
            sum += sample;
        }
        out.push(sum * inv_ch);
    }
}

pub const VIZ_BANDS: usize = 12;

/// Musically spaced center frequencies (Hz) for the 12-band Goertzel analyzer.
const BAND_FREQS: [f32; VIZ_BANDS] = [
    65.0, 115.0, 195.0, 320.0, 520.0, 820.0, 1300.0, 2000.0, 3200.0, 5000.0, 7800.0, 11500.0,
];

#[derive(Clone, Copy, Debug)]
pub struct AudioVizSnapshot {
    pub bands: [f32; VIZ_BANDS],
    pub energy: f32,
    pub active: bool,
}

impl Default for AudioVizSnapshot {
    fn default() -> Self {
        Self {
            bands: [0.0; VIZ_BANDS],
            energy: 0.0,
            active: false,
        }
    }
}

pub struct AudioVisualizer {
    enabled: Arc<AtomicBool>,
    snapshot: Arc<Mutex<AudioVizSnapshot>>,
}

impl AudioVisualizer {
    pub fn new(initial_enabled: bool) -> Self {
        let enabled = Arc::new(AtomicBool::new(initial_enabled));
        let snapshot = Arc::new(Mutex::new(AudioVizSnapshot::default()));

        let en_clone = enabled.clone();
        let snap_clone = snapshot.clone();
        std::thread::spawn(move || {
            worker_loop(en_clone, snap_clone);
        });

        Self { enabled, snapshot }
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
        if !on {
            if let Ok(mut s) = self.snapshot.lock() {
                *s = AudioVizSnapshot::default();
            }
        }
    }

    pub fn snapshot(&self) -> AudioVizSnapshot {
        if !self.enabled.load(Ordering::Relaxed) {
            return AudioVizSnapshot::default();
        }
        self.snapshot.lock().map(|g| *g).unwrap_or_default()
    }
}

fn worker_loop(enabled: Arc<AtomicBool>, snapshot: Arc<Mutex<AudioVizSnapshot>>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    loop {
        if !enabled.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(250));
            continue;
        }

        // Run a WASAPI loopback capture session; if the audio device switches or errors,
        // wait briefly and automatically re-open on the new default device.
        if run_capture_session(&enabled, &snapshot).is_err() {
            if let Ok(mut s) = snapshot.lock() {
                *s = AudioVizSnapshot::default();
            }
            std::thread::sleep(Duration::from_millis(800));
        }
    }

    #[allow(unreachable_code)]
    unsafe {
        CoUninitialize();
    }
}

fn run_capture_session(
    enabled: &Arc<AtomicBool>,
    snapshot: &Arc<Mutex<AudioVizSnapshot>>,
) -> windows::core::Result<()> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let audio_client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;

        let mix_ptr = audio_client.GetMixFormat()?;
        if mix_ptr.is_null() {
            return Ok(());
        }
        let wf: WAVEFORMATEX = std::ptr::read_unaligned(mix_ptr);
        let sample_rate = wf.nSamplesPerSec.max(8000) as f32;
        let channels = wf.nChannels.max(1) as usize;
        let sample_fmt = detect_sample_format(mix_ptr);

        // 40ms shared loopback buffer
        let hns_duration: i64 = 400_000;
        let init_res = audio_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            hns_duration,
            0,
            mix_ptr,
            None,
        );
        CoTaskMemFree(Some(mix_ptr as *const _));
        init_res?;

        let capture: IAudioCaptureClient = audio_client.GetService()?;
        audio_client.Start()?;

        // Precompute Goertzel coefficients for the 12 frequency bands
        let mut coeffs = [0.0_f32; VIZ_BANDS];
        for i in 0..VIZ_BANDS {
            let omega = TAU * (BAND_FREQS[i].min(sample_rate * 0.45)) / sample_rate;
            coeffs[i] = 2.0 * omega.cos();
        }

        let mut mono_buf: Vec<f32> = Vec::with_capacity(1024);
        let mut smooth = [0.0_f32; VIZ_BANDS];
        let mut smooth_energy = 0.0_f32;

        while enabled.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(24));
            mono_buf.clear();

            loop {
                let pkt_len = match capture.GetNextPacketSize() {
                    Ok(n) => n,
                    Err(_) => {
                        let _ = audio_client.Stop();
                        return Err(windows::core::Error::from_win32());
                    }
                };
                if pkt_len == 0 {
                    break;
                }

                let mut data_ptr = std::ptr::null_mut();
                let mut num_frames = 0u32;
                let mut flags = 0u32;
                if capture
                    .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                    .is_err()
                {
                    let _ = audio_client.Stop();
                    return Err(windows::core::Error::from_win32());
                }

                let is_silent = (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;
                if !is_silent && !data_ptr.is_null() && num_frames > 0 && mono_buf.len() < 512 {
                    let take = (num_frames as usize).min(512 - mono_buf.len());
                    let bps = sample_fmt.bytes_per_sample();
                    if bps > 0 {
                        let byte_len = take.saturating_mul(channels).saturating_mul(bps);
                        let raw = std::slice::from_raw_parts(data_ptr as *const u8, byte_len);
                        decode_mono_samples(raw, take, channels, sample_fmt, &mut mono_buf);
                    }
                }

                let _ = capture.ReleaseBuffer(num_frames);
            }

            if mono_buf.len() >= 64 {
                let n = mono_buf.len() as f32;
                // Apply Hann window once in O(N) instead of recomputing cos() inside all 12 bands
                let inv_n = TAU / n;
                for (k, sample) in mono_buf.iter_mut().enumerate() {
                    let w = 0.5 * (1.0 - (inv_n * k as f32).cos());
                    *sample *= w;
                }
                let mut raw_energy = 0.0_f32;
                for i in 0..VIZ_BANDS {
                    let c = coeffs[i];
                    let mut s1 = 0.0_f32;
                    let mut s2 = 0.0_f32;
                    for &windowed in &mono_buf {
                        let s0 = windowed + c * s1 - s2;
                        s2 = s1;
                        s1 = s0;
                    }
                    let power = (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0);
                    let mag = (power.sqrt() / (n * 0.22)).powf(0.68);
                    // Gentle high-frequency tilt compensation so highs dance nicely too
                    let tilt = 1.0 + (i as f32) * 0.14;
                    let val = (mag * tilt * 1.65).clamp(0.0, 1.0);
                    if val > smooth[i] {
                        smooth[i] += (val - smooth[i]) * 0.62;
                    } else {
                        smooth[i] += (val - smooth[i]) * 0.24;
                    }
                    raw_energy += smooth[i];
                }
                let avg_e = (raw_energy / VIZ_BANDS as f32).clamp(0.0, 1.0);
                smooth_energy += (avg_e - smooth_energy) * 0.35;
            } else {
                // Smooth decay to zero during silence
                for b in &mut smooth {
                    *b *= 0.78;
                    if *b < 0.01 {
                        *b = 0.0;
                    }
                }
                smooth_energy *= 0.80;
                if smooth_energy < 0.01 {
                    smooth_energy = 0.0;
                }
            }

            if let Ok(mut s) = snapshot.lock() {
                s.bands = smooth;
                s.energy = smooth_energy;
                s.active = smooth_energy > 0.025;
            }
        }

        let _ = audio_client.Stop();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_distinguishes_32bit_pcm_from_32bit_float() {
        assert_eq!(
            classify_sample_format(WAVE_FORMAT_IEEE_FLOAT, 32, None),
            SampleFormat::Float32
        );
        assert_eq!(
            classify_sample_format(WAVE_FORMAT_PCM, 32, None),
            SampleFormat::Pcm32
        );
        assert_eq!(
            classify_sample_format(WAVE_FORMAT_EXTENSIBLE, 32, Some(KSDATAFORMAT_SUBTYPE_PCM)),
            SampleFormat::Pcm32
        );
        assert_eq!(
            classify_sample_format(
                WAVE_FORMAT_EXTENSIBLE,
                32,
                Some(KSDATAFORMAT_SUBTYPE_IEEE_FLOAT)
            ),
            SampleFormat::Float32
        );
        assert_eq!(
            classify_sample_format(WAVE_FORMAT_PCM, 24, None),
            SampleFormat::Pcm24
        );
    }

    #[test]
    fn decode_mono_samples_supports_pcm32_pcm24_pcm16_and_sanitizes_nan() {
        // 32-bit signed PCM: half-scale positive on 2 channels
        let mut raw_pcm32 = Vec::new();
        raw_pcm32.extend_from_slice(&(i32::MAX / 2).to_le_bytes());
        raw_pcm32.extend_from_slice(&(i32::MAX / 2).to_le_bytes());
        let mut out = Vec::new();
        decode_mono_samples(&raw_pcm32, 1, 2, SampleFormat::Pcm32, &mut out);
        assert_eq!(out.len(), 1);
        assert!((out[0] - 0.5).abs() < 1e-4);

        // 24-bit signed PCM: -0.5 on mono (-4_194_304 = 0xC00000 -> [0x00, 0x00, 0xC0])
        out.clear();
        let raw_pcm24 = [0x00u8, 0x00, 0xC0];
        decode_mono_samples(&raw_pcm24, 1, 1, SampleFormat::Pcm24, &mut out);
        assert_eq!(out.len(), 1);
        assert!((out[0] + 0.5).abs() < 1e-4);

        // Float32 with NaN should be sanitized to 0.0
        out.clear();
        let raw_nan = f32::NAN.to_le_bytes();
        decode_mono_samples(&raw_nan, 1, 1, SampleFormat::Float32, &mut out);
        assert_eq!(out, vec![0.0]);
    }
}
