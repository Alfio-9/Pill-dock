use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    WAVEFORMATEX,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};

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
        let wf: WAVEFORMATEX = *mix_ptr;
        let sample_rate = wf.nSamplesPerSec.max(8000) as f32;
        let channels = wf.nChannels.max(1) as usize;
        let bits = wf.wBitsPerSample;
        let is_float = bits == 32;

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
                    if is_float {
                        let slice =
                            std::slice::from_raw_parts(data_ptr as *const f32, take * channels);
                        for f in 0..take {
                            let mut sum = 0.0_f32;
                            for c in 0..channels {
                                sum += slice[f * channels + c];
                            }
                            mono_buf.push(sum / channels as f32);
                        }
                    } else if bits == 16 {
                        let slice =
                            std::slice::from_raw_parts(data_ptr as *const i16, take * channels);
                        for f in 0..take {
                            let mut sum = 0.0_f32;
                            for c in 0..channels {
                                sum += (slice[f * channels + c] as f32) / 32768.0;
                            }
                            mono_buf.push(sum / channels as f32);
                        }
                    }
                }

                let _ = capture.ReleaseBuffer(num_frames);
            }

            if mono_buf.len() >= 64 {
                let n = mono_buf.len() as f32;
                let mut raw_energy = 0.0_f32;
                for i in 0..VIZ_BANDS {
                    let c = coeffs[i];
                    let mut s1 = 0.0_f32;
                    let mut s2 = 0.0_f32;
                    for (k, &sample) in mono_buf.iter().enumerate() {
                        // Hann window to avoid spectral leakage
                        let w = 0.5 * (1.0 - (TAU * k as f32 / n).cos());
                        let s0 = sample * w + c * s1 - s2;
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
