use crate::core::config::AccentColor;
use crate::core::layered::{build_fluid_pill_geometry, trim_working_set, LayeredSurface};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::time::Instant;
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP,
    D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DCRenderTarget, ID2D1Factory, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, KillTimer, RegisterClassW,
    SetWindowLongPtrW, SetWindowPos, SetTimer, ShowWindow, CREATESTRUCTW, GWLP_USERDATA,
    HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, WM_NCCREATE,
    WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

const TIMER_OSD_ANIM: usize = 1;
const IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS: u32 = 0x0023_0498;

const PILL_W: i32 = 228;
const PILL_H: i32 = 44;
const SHADOW_PAD: i32 = 18;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OsdKind {
    Volume,
    Brightness,
}

#[repr(C)]
struct DisplayBrightness {
    display_policy: u8,
    ac_brightness: u8,
    dc_brightness: u8,
}

pub struct OsdWindow {
    pub hwnd: HWND,
    d2d_factory: ID2D1Factory,
    rt: ID2D1DCRenderTarget,
    text_format: IDWriteTextFormat,
    surface: Option<LayeredSurface>,

    audio_ep: Option<IAudioEndpointVolume>,
    last_vol: Option<(i32, bool)>,
    last_bright: Option<i32>,

    kind: OsdKind,
    accent: AccentColor,
    target_level: f32,  // 0.0..1.0
    display_level: f32, // smoothly animated 0.0..1.0
    muted: bool,
    visible: bool,
    last_change: Instant,
    anim_running: bool,
    pos_x: i32,
    pos_y: i32,
    fluid_energy: f32,
    pop_scale: f32,
    pop_vel: f32,
    phase: f32,
}

impl OsdWindow {
    pub fn new(
        hinstance: HINSTANCE,
        d2d_factory: ID2D1Factory,
        rt: ID2D1DCRenderTarget,
        dwrite: &IDWriteFactory,
    ) -> windows::core::Result<Box<Self>> {
        let text_format = unsafe {
            let f = dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.5,
                w!("it-IT"),
            )?;
            let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            f
        };

        let mut osd = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            d2d_factory,
            rt,
            text_format,
            surface: None,
            audio_ep: acquire_audio_endpoint(),
            last_vol: None,
            last_bright: None,
            kind: OsdKind::Volume,
            accent: AccentColor::Ice,
            target_level: 0.0,
            display_level: 0.0,
            muted: false,
            visible: false,
            last_change: Instant::now(),
            anim_running: false,
            pos_x: 0,
            pos_y: 0,
            fluid_energy: 0.0,
            pop_scale: 1.0,
            pop_vel: 0.0,
            phase: 0.0,
        });

        // Seed initial values so OSD doesn't pop up on startup
        osd.last_vol = osd.read_volume();
        osd.last_bright = query_lcd_brightness();

        unsafe {
            let class_name = w!("PillDockOsdClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(osd_wnd_proc),
                hInstance: hinstance,
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *osd as *mut OsdWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT,
                class_name,
                w!(""),
                WS_POPUP,
                0,
                0,
                PILL_W + SHADOW_PAD * 2,
                PILL_H + SHADOW_PAD * 2,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            osd.hwnd = hwnd;
        }

        Ok(osd)
    }

    /// Lightweight check called from the main poll timer (zero heap allocations).
    pub fn poll(&mut self, enabled: bool, accent: AccentColor, monitor_rect: RECT) {
        self.accent = accent;
        if !enabled {
            if self.visible {
                self.hide();
            }
            return;
        }

        // 1. Check Volume / Mute change
        if let Some((vol, muted)) = self.read_volume() {
            if let Some((prev_vol, prev_muted)) = self.last_vol {
                if vol != prev_vol || muted != prev_muted {
                    self.last_vol = Some((vol, muted));
                    self.trigger(OsdKind::Volume, vol as f32 / 100.0, muted, monitor_rect);
                    return;
                }
            } else {
                self.last_vol = Some((vol, muted));
            }
        }

        // 2. Check Laptop LCD Brightness change
        if let Some(bright) = query_lcd_brightness() {
            if let Some(prev_b) = self.last_bright {
                if bright != prev_b {
                    self.last_bright = Some(bright);
                    self.trigger(OsdKind::Brightness, bright as f32 / 100.0, false, monitor_rect);
                }
            } else {
                self.last_bright = Some(bright);
            }
        }
    }

    pub fn is_muted(&self) -> bool {
        self.last_vol.map(|(_, m)| m).unwrap_or(false)
    }

    pub fn toggle_mute(&mut self, show_osd: bool, accent: AccentColor, monitor_rect: RECT) {
        self.accent = accent;
        if self.audio_ep.is_none() {
            self.audio_ep = acquire_audio_endpoint();
        }
        let Some(ep) = self.audio_ep.as_ref() else {
            return;
        };
        unsafe {
            let Ok(cur_mute) = ep.GetMute() else {
                self.audio_ep = None;
                return;
            };
            let new_mute = !cur_mute.as_bool();
            let _ = ep.SetMute(new_mute, std::ptr::null());
            let lvl = ep.GetMasterVolumeLevelScalar().unwrap_or(0.5);
            let pct = (lvl * 100.0).round().clamp(0.0, 100.0) as i32;
            self.last_vol = Some((pct, new_mute));
            if show_osd {
                self.trigger(OsdKind::Volume, lvl, new_mute, monitor_rect);
            }
        }
    }

    /// Adjusts master system volume by `delta_steps` (each step = 4%) and immediately shows the OSD.
    pub fn adjust_volume(
        &mut self,
        delta_steps: i32,
        show_osd: bool,
        accent: AccentColor,
        monitor_rect: RECT,
    ) {
        self.accent = accent;
        if delta_steps == 0 {
            return;
        }
        if self.audio_ep.is_none() {
            self.audio_ep = acquire_audio_endpoint();
        }
        let Some(ep) = self.audio_ep.as_ref() else {
            return;
        };
        unsafe {
            let Ok(cur) = ep.GetMasterVolumeLevelScalar() else {
                self.audio_ep = None;
                return;
            };
            let new_level = (cur + delta_steps as f32 * 0.04).clamp(0.0, 1.0);
            let _ = ep.SetMasterVolumeLevelScalar(new_level, std::ptr::null());
            let mut muted = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            if delta_steps > 0 && muted {
                let _ = ep.SetMute(false, std::ptr::null());
                muted = false;
            }
            let pct = (new_level * 100.0).round() as i32;
            self.last_vol = Some((pct, muted));
            if show_osd {
                self.trigger(OsdKind::Volume, new_level, muted, monitor_rect);
            }
        }
    }

    fn read_volume(&mut self) -> Option<(i32, bool)> {
        if self.audio_ep.is_none() {
            self.audio_ep = acquire_audio_endpoint();
        }
        let ep = self.audio_ep.as_ref()?;
        unsafe {
            match (ep.GetMasterVolumeLevelScalar(), ep.GetMute()) {
                (Ok(level), Ok(mute)) => {
                    let pct = (level * 100.0).round().clamp(0.0, 100.0) as i32;
                    Some((pct, mute.as_bool()))
                }
                _ => {
                    // Audio device changed (e.g. headphones plugged in) -> re-acquire next tick
                    self.audio_ep = None;
                    None
                }
            }
        }
    }

    fn trigger(&mut self, kind: OsdKind, level: f32, muted: bool, monitor_rect: RECT) {
        let was_hidden = !self.visible;
        let switched_kind = self.kind != kind || was_hidden;
        self.kind = kind;
        self.target_level = level.clamp(0.0, 1.0);
        if switched_kind {
            self.display_level = self.target_level;
        }
        self.muted = muted;
        self.last_change = Instant::now();

        if was_hidden {
            self.fluid_energy = 0.95;
            self.pop_scale = 0.78;
            self.pop_vel = 0.11;
        } else {
            self.fluid_energy = self.fluid_energy.max(0.32);
            self.pop_vel += 0.025;
        }

        let mon_w = monitor_rect.right - monitor_rect.left;
        let win_w = PILL_W + SHADOW_PAD * 2;
        self.pos_x = monitor_rect.left + (mon_w - win_w) / 2;
        // Float cleanly just below the top Windhawk pill (or upper center)
        self.pos_y = monitor_rect.top + 52 - SHADOW_PAD;

        self.render();
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
            if !self.visible {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                self.visible = true;
            }
        }
        self.ensure_anim_timer();
    }

    fn hide(&mut self) {
        self.stop_anim_timer();
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
        }
        self.surface = None;
        trim_working_set();
    }

    fn ensure_anim_timer(&mut self) {
        if !self.anim_running {
            self.anim_running = true;
            unsafe {
                SetTimer(self.hwnd, TIMER_OSD_ANIM, 16, None);
            }
        }
    }

    fn stop_anim_timer(&mut self) {
        if self.anim_running {
            self.anim_running = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_OSD_ANIM);
            }
        }
    }

    fn tick(&mut self) {
        if self.last_change.elapsed().as_millis() > 1600 {
            self.hide();
            return;
        }

        let mut redraw = false;
        let diff = self.target_level - self.display_level;
        if diff.abs() > 0.004 {
            self.display_level += diff * 0.28;
            redraw = true;
        } else if (self.display_level - self.target_level).abs() > 0.0 {
            self.display_level = self.target_level;
            redraw = true;
        }

        // Ferrofluid elastic spring & ripple decay
        if self.fluid_energy > 0.01 || (self.pop_scale - 1.0).abs() > 0.004 || self.pop_vel.abs() > 0.004 {
            self.phase += 0.25;
            self.fluid_energy *= 0.87;
            let force = (1.0 - self.pop_scale) * 0.30;
            self.pop_vel = (self.pop_vel + force) * 0.68;
            self.pop_scale += self.pop_vel;
            redraw = true;
        } else {
            self.fluid_energy = 0.0;
            self.pop_scale = 1.0;
            self.pop_vel = 0.0;
        }

        if redraw {
            self.render();
        }
    }

    fn render(&mut self) {
        let win_w = PILL_W + SHADOW_PAD * 2;
        let win_h = PILL_H + SHADOW_PAD * 2;
        if self.surface.is_none() {
            self.surface = LayeredSurface::new(win_w, win_h).ok();
        }
        let Some(surf) = self.surface.as_mut() else {
            return;
        };

        surf.clear_transparent();
        if surf.bind(&self.rt).is_err() {
            return;
        }

        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = PILL_W as f32;
        let ph = PILL_H as f32;
        let radius = ph * 0.5;
        let is_fluid = self.fluid_energy > 0.02 || (self.pop_scale - 1.0).abs() > 0.005;
        let fluid_geo = if is_fluid {
            unsafe {
                build_fluid_pill_geometry(
                    &self.d2d_factory,
                    ox,
                    oy,
                    pw,
                    ph,
                    radius,
                    self.pop_scale,
                    self.fluid_energy,
                    self.phase,
                )
            }
        } else {
            None
        };

        unsafe {
            let rt = &self.rt;
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            // 1. Soft shadow
            for (spread, y_off, alpha) in [(4.0, 3.0, 0.14), (2.0, 2.0, 0.24)] {
                if let Ok(sh) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: alpha,
                    },
                    None,
                ) {
                    let sh_h = ph + spread * 2.0;
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: ox - spread,
                                top: oy - spread + y_off,
                                right: ox + pw + spread,
                                bottom: oy + ph + spread + y_off,
                            },
                            radiusX: sh_h * 0.5,
                            radiusY: sh_h * 0.5,
                        },
                        &sh,
                    );
                }
            }

            let pill_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: ox + 0.5,
                    top: oy + 0.5,
                    right: ox + pw - 0.5,
                    bottom: oy + ph - 0.5,
                },
                radiusX: radius - 0.5,
                radiusY: radius - 0.5,
            };

            // 2. Dark obsidian smoked-glass gradient
            let bg_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: 0.095,
                        g: 0.102,
                        b: 0.118,
                        a: 0.92,
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: 0.042,
                        g: 0.045,
                        b: 0.056,
                        a: 0.96,
                    },
                },
            ];
            if let Ok(sc) =
                rt.CreateGradientStopCollection(&bg_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            {
                let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: 0.0, y: oy },
                    endPoint: D2D_POINT_2F { x: 0.0, y: oy + ph },
                };
                if let Ok(bg) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                    if let Some(fg) = &fluid_geo {
                        rt.FillGeometry(fg, &bg, None);
                    } else {
                        rt.FillRoundedRectangle(&pill_rr, &bg);
                    }
                }
            }

            // 3. Top-lit 1px specular border
            let border_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.24 + 0.16 * self.fluid_energy.min(1.0),
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.07,
                    },
                },
            ];
            if let Ok(sc) = rt.CreateGradientStopCollection(
                &border_stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: 0.0, y: oy },
                    endPoint: D2D_POINT_2F { x: 0.0, y: oy + ph },
                };
                if let Ok(bb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                    if let Some(fg) = &fluid_geo {
                        rt.DrawGeometry(fg, &bb, 1.25, None);
                    } else {
                        rt.DrawRoundedRectangle(&pill_rr, &bb, 1.1, None);
                    }
                }
            }

            // 4. Vector icon on left (Speaker or Sun)
            let icon_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.94,
                    g: 0.96,
                    b: 1.0,
                    a: if self.muted { 0.55 } else { 0.96 },
                },
                None,
            );
            if let Ok(ib) = &icon_b {
                let ix = ox + 24.0;
                let iy = oy + ph * 0.5;
                match self.kind {
                    OsdKind::Volume => {
                        // Speaker body
                        if let Ok(geo) = self.d2d_factory.CreatePathGeometry() {
                            if let Ok(sink) = geo.Open() {
                                sink.BeginFigure(
                                    D2D_POINT_2F {
                                        x: ix - 6.0,
                                        y: iy - 2.6,
                                    },
                                    D2D1_FIGURE_BEGIN_FILLED,
                                );
                                sink.AddLine(D2D_POINT_2F {
                                    x: ix - 2.5,
                                    y: iy - 2.6,
                                });
                                sink.AddLine(D2D_POINT_2F {
                                    x: ix + 1.8,
                                    y: iy - 6.2,
                                });
                                sink.AddLine(D2D_POINT_2F {
                                    x: ix + 1.8,
                                    y: iy + 6.2,
                                });
                                sink.AddLine(D2D_POINT_2F {
                                    x: ix - 2.5,
                                    y: iy + 2.6,
                                });
                                sink.AddLine(D2D_POINT_2F {
                                    x: ix - 6.0,
                                    y: iy + 2.6,
                                });
                                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                                let _ = sink.Close();
                                rt.FillGeometry(&geo, ib, None);
                            }
                        }
                        if self.muted {
                            // Mute X
                            rt.DrawLine(
                                D2D_POINT_2F {
                                    x: ix + 4.2,
                                    y: iy - 3.0,
                                },
                                D2D_POINT_2F {
                                    x: ix + 9.2,
                                    y: iy + 3.0,
                                },
                                ib,
                                1.5,
                                None,
                            );
                            rt.DrawLine(
                                D2D_POINT_2F {
                                    x: ix + 9.2,
                                    y: iy - 3.0,
                                },
                                D2D_POINT_2F {
                                    x: ix + 4.2,
                                    y: iy + 3.0,
                                },
                                ib,
                                1.5,
                                None,
                            );
                        } else {
                            // Sound waves
                            if self.display_level > 0.02 {
                                rt.DrawLine(
                                    D2D_POINT_2F {
                                        x: ix + 4.8,
                                        y: iy - 3.0,
                                    },
                                    D2D_POINT_2F {
                                        x: ix + 4.8,
                                        y: iy + 3.0,
                                    },
                                    ib,
                                    1.5,
                                    None,
                                );
                            }
                            if self.display_level > 0.45 {
                                rt.DrawLine(
                                    D2D_POINT_2F {
                                        x: ix + 8.0,
                                        y: iy - 5.2,
                                    },
                                    D2D_POINT_2F {
                                        x: ix + 8.0,
                                        y: iy + 5.2,
                                    },
                                    ib,
                                    1.5,
                                    None,
                                );
                            }
                        }
                    }
                    OsdKind::Brightness => {
                        // Sun circle + 8 rays
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F { x: ix, y: iy },
                                radiusX: 3.6,
                                radiusY: 3.6,
                            },
                            ib,
                        );
                        for k in 0..8 {
                            let ang = (k as f32) * std::f32::consts::FRAC_PI_4;
                            let (c, s) = (ang.cos(), ang.sin());
                            rt.DrawLine(
                                D2D_POINT_2F {
                                    x: ix + c * 5.6,
                                    y: iy + s * 5.6,
                                },
                                D2D_POINT_2F {
                                    x: ix + c * 8.0,
                                    y: iy + s * 8.0,
                                },
                                ib,
                                1.4,
                                None,
                            );
                        }
                    }
                }
            }

            // 5. Sleek animated progress bar
            let bar_l = ox + 46.0;
            let bar_r = ox + pw - 52.0;
            let bar_h = 5.5;
            let bar_t = oy + (ph - bar_h) * 0.5;
            let track_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: bar_l,
                    top: bar_t,
                    right: bar_r,
                    bottom: bar_t + bar_h,
                },
                radiusX: bar_h * 0.5,
                radiusY: bar_h * 0.5,
            };
            if let Ok(tr) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.14,
                },
                None,
            ) {
                rt.FillRoundedRectangle(&track_rr, &tr);
            }

            let fill_frac = if self.muted { 0.0 } else { self.display_level };
            let fill_w = (bar_r - bar_l) * fill_frac;
            if fill_w > 1.0 {
                let (ar, ag, ab) = self.accent.rgb();
                let fill_color = match self.kind {
                    OsdKind::Volume => D2D1_COLOR_F {
                        r: ar,
                        g: ag,
                        b: ab,
                        a: 0.96,
                    },
                    OsdKind::Brightness => D2D1_COLOR_F {
                        r: 1.0,
                        g: 0.86,
                        b: 0.45,
                        a: 0.96,
                    },
                };
                if let Ok(fb) = rt.CreateSolidColorBrush(&fill_color, None) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: bar_l,
                                top: bar_t,
                                right: bar_l + fill_w.max(bar_h),
                                bottom: bar_t + bar_h,
                            },
                            radiusX: bar_h * 0.5,
                            radiusY: bar_h * 0.5,
                        },
                        &fb,
                    );
                }
            }

            // 6. Percentage text on right
            if let Ok(tb) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.90,
                    g: 0.92,
                    b: 0.96,
                    a: 0.95,
                },
                None,
            ) {
                let label = if self.muted {
                    "Muto".to_string()
                } else {
                    format!("{}%", (self.target_level * 100.0).round() as i32)
                };
                let wide: Vec<u16> = OsStr::new(&label).encode_wide().collect();
                rt.DrawText(
                    &wide,
                    &self.text_format,
                    &D2D_RECT_F {
                        left: bar_r + 4.0,
                        top: oy,
                        right: ox + pw - 14.0,
                        bottom: oy + ph,
                    },
                    &tb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            let _ = rt.EndDraw(None, None);
        }

        surf.present(self.hwnd, self.pos_x, self.pos_y);
    }
}

fn acquire_audio_endpoint() -> Option<IAudioEndpointVolume> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
    }
}

fn query_lcd_brightness() -> Option<i32> {
    unsafe {
        let handle = CreateFileW(
            w!(r"\\.\LCD"),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
        .ok()?;
        let mut db = DisplayBrightness {
            display_policy: 0,
            ac_brightness: 0,
            dc_brightness: 0,
        };
        let mut returned: u32 = 0;
        let ok = DeviceIoControl(
            handle,
            IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS,
            None,
            0,
            Some(&mut db as *mut _ as *mut std::ffi::c_void),
            std::mem::size_of::<DisplayBrightness>() as u32,
            Some(&mut returned),
            None,
        );
        let _ = CloseHandle(handle);
        if ok.is_ok() && returned >= 3 {
            // Policy 1 = AC, 2 = DC; take active value
            let val = if db.display_policy == 2 {
                db.dc_brightness
            } else {
                db.ac_brightness
            };
            Some(val.min(100) as i32)
        } else {
            None
        }
    }
}

unsafe extern "system" fn osd_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OsdWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let osd = &mut *ptr;

    match msg {
        WM_TIMER => {
            if wparam.0 == TIMER_OSD_ANIM {
                osd.tick();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
