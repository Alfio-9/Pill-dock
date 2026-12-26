use crate::core::config::{AccentColor, BackgroundStyle};
use crate::core::layered::{trim_working_set, LayeredSurface};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DCRenderTarget, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, LoadCursorW, RegisterClassW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW,
    GWLP_USERDATA, HWND_TOPMOST, IDC_HAND, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOW, WA_INACTIVE,
    WM_ACTIVATE, WM_LBUTTONUP, WM_NCCREATE, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

const TIMER_W: i32 = 312;
const TIMER_H: i32 = 258;
const SHADOW_PAD: i32 = 14;

#[derive(Clone, Debug, PartialEq)]
pub struct TimerSnapshot {
    pub active: bool,
    pub running: bool,
    pub remaining_secs: u32,
    pub total_secs: u32,
}

impl TimerSnapshot {
    pub fn label(&self) -> String {
        let m = self.remaining_secs / 60;
        let s = self.remaining_secs % 60;
        format!("{:02}:{:02}", m, s)
    }

    pub fn progress(&self) -> f32 {
        if self.total_secs == 0 {
            0.0
        } else {
            (self.remaining_secs as f32 / self.total_secs as f32).clamp(0.0, 1.0)
        }
    }
}

pub struct TimerPopupWindow {
    pub hwnd: HWND,
    rt: ID2D1DCRenderTarget,
    title_fmt: IDWriteTextFormat,
    big_fmt: IDWriteTextFormat,
    btn_fmt: IDWriteTextFormat,
    surface: Option<LayeredSurface>,

    visible: bool,
    accent: AccentColor,
    bg_style: BackgroundStyle,
    bg_style_end: Option<BackgroundStyle>,
    bg_opacity: f32,
    pos_x: i32,
    pos_y: i32,

    presets: [u32; 3],
    sound_enabled: bool,
    total_secs: u32,
    remaining_secs: u32,
    running: bool,
    last_tick: Option<Instant>,
}

impl TimerPopupWindow {
    pub fn new(
        hinstance: HINSTANCE,
        rt: ID2D1DCRenderTarget,
        dwrite: &IDWriteFactory,
    ) -> windows::core::Result<Box<Self>> {
        let make_fmt = |size: f32, weight, align| unsafe {
            let f = dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("it-IT"),
            )?;
            let _ = f.SetTextAlignment(align);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            Ok::<_, windows::core::Error>(f)
        };

        let title_fmt =
            make_fmt(17.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let big_fmt = make_fmt(46.0, DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let btn_fmt =
            make_fmt(13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;

        let mut tp = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            rt,
            title_fmt,
            big_fmt,
            btn_fmt,
            surface: None,
            visible: false,
            accent: AccentColor::Ice,
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            bg_opacity: 0.90,
            pos_x: 0,
            pos_y: 0,
            presets: [5, 15, 25],
            sound_enabled: true,
            total_secs: 25 * 60,
            remaining_secs: 25 * 60,
            running: false,
            last_tick: None,
        });

        unsafe {
            let class_name = w!("PillDockTimerPopupClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(timer_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *tp as *mut TimerPopupWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class_name,
                w!("Timer PillDock"),
                WS_POPUP,
                0,
                0,
                TIMER_W + SHADOW_PAD * 2,
                TIMER_H + SHADOW_PAD * 2,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            tp.hwnd = hwnd;
        }

        Ok(tp)
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn snapshot(&self) -> TimerSnapshot {
        let active = self.running || (self.remaining_secs > 0 && self.remaining_secs < self.total_secs);
        TimerSnapshot {
            active,
            running: self.running,
            remaining_secs: self.remaining_secs,
            total_secs: self.total_secs,
        }
    }

    /// Advances the countdown clock. Returns `true` on the exact tick the timer reaches 00:00.
    pub fn tick(&mut self, presets: [u32; 3], sound_enabled: bool) -> bool {
        self.presets = presets;
        self.sound_enabled = sound_enabled;
        if !self.running {
            return false;
        }
        let now = Instant::now();
        let prev = self.last_tick.unwrap_or(now);
        let elapsed = now.duration_since(prev);
        if elapsed < Duration::from_secs(1) {
            return false;
        }
        let secs = elapsed.as_secs() as u32;
        self.last_tick = Some(prev + Duration::from_secs(secs as u64));
        if self.remaining_secs > secs {
            self.remaining_secs -= secs;
            if self.visible {
                self.render();
            }
            false
        } else {
            self.remaining_secs = 0;
            self.running = false;
            self.last_tick = None;
            if self.sound_enabled {
                #[link(name = "user32")]
                extern "system" {
                    fn MessageBeep(u_type: u32) -> i32;
                }
                unsafe {
                    let _ = MessageBeep(0);
                }
            }
            if self.visible {
                self.render();
            }
            true
        }
    }

    pub fn toggle(
        &mut self,
        anchor_cx: i32,
        anchor_bottom_y: i32,
        accent: AccentColor,
        bg_style: BackgroundStyle,
        bg_style_end: Option<BackgroundStyle>,
        bg_opacity: f32,
        presets: [u32; 3],
        sound_enabled: bool,
        monitor_rect: RECT,
    ) {
        if self.visible {
            self.hide();
            return;
        }
        self.accent = accent;
        self.bg_style = bg_style;
        self.bg_style_end = bg_style_end;
        self.bg_opacity = bg_opacity;
        self.presets = presets;
        self.sound_enabled = sound_enabled;

        let win_w = TIMER_W + SHADOW_PAD * 2;
        let x = (anchor_cx - win_w / 2).clamp(
            monitor_rect.left + 8 - SHADOW_PAD,
            monitor_rect.right - 8 - win_w + SHADOW_PAD,
        );
        self.pos_x = x;
        self.pos_y = anchor_bottom_y + 8 - SHADOW_PAD;

        self.render();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE,
            );
            let _ = SetForegroundWindow(self.hwnd);
        }
        self.visible = true;
    }

    pub fn hide(&mut self) {
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.surface = None;
            trim_working_set();
        }
    }

    fn preset_rect(idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32 + 18.0;
        let oy = SHADOW_PAD as f32 + 146.0;
        let total = TIMER_W as f32 - 36.0;
        let gap = 6.0;
        let w = (total - gap * 4.0) / 5.0;
        let x = ox + (idx as f32) * (w + gap);
        D2D_RECT_F {
            left: x,
            top: oy,
            right: x + w,
            bottom: oy + 34.0,
        }
    }

    fn start_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + 18.0,
            top: oy + 198.0,
            right: ox + TIMER_W as f32 - 112.0,
            bottom: oy + 238.0,
        }
    }

    fn reset_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + TIMER_W as f32 - 104.0,
            top: oy + 198.0,
            right: ox + TIMER_W as f32 - 18.0,
            bottom: oy + 238.0,
        }
    }

    fn in_rect(r: D2D_RECT_F, fx: f32, fy: f32) -> bool {
        fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom
    }

    fn on_left_up(&mut self, x: i32, y: i32) {
        let fx = x as f32;
        let fy = y as f32;

        // 5 pills: `-1m`, preset0, preset1, preset2, `+1m`
        for idx in 0..5 {
            if Self::in_rect(Self::preset_rect(idx), fx, fy) {
                match idx {
                    0 => {
                        let base = if self.remaining_secs > 60 {
                            self.remaining_secs - 60
                        } else {
                            60
                        };
                        self.remaining_secs = base;
                        self.total_secs = self.total_secs.max(base);
                        if !self.running {
                            self.total_secs = base;
                        }
                    }
                    1..=3 => {
                        let mins = self.presets[idx - 1].clamp(1, 180);
                        self.total_secs = mins * 60;
                        self.remaining_secs = self.total_secs;
                        self.running = false;
                        self.last_tick = None;
                    }
                    _ => {
                        let base = (self.remaining_secs + 60).min(180 * 60);
                        self.remaining_secs = base;
                        self.total_secs = self.total_secs.max(base);
                        if !self.running {
                            self.total_secs = base;
                        }
                    }
                }
                self.render();
                return;
            }
        }

        if Self::in_rect(Self::start_btn_rect(), fx, fy) {
            if self.running {
                self.running = false;
                self.last_tick = None;
            } else {
                if self.remaining_secs == 0 {
                    self.remaining_secs = self.total_secs.max(60);
                }
                self.running = true;
                self.last_tick = Some(Instant::now());
            }
            self.render();
            return;
        }

        if Self::in_rect(Self::reset_btn_rect(), fx, fy) {
            self.running = false;
            self.last_tick = None;
            self.remaining_secs = self.total_secs;
            self.render();
        }
    }

    fn render(&mut self) {
        let win_w = TIMER_W + SHADOW_PAD * 2;
        let win_h = TIMER_H + SHADOW_PAD * 2;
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
        let pw = TIMER_W as f32;
        let ph = TIMER_H as f32;
        let radius = 20.0;

        let (ar, ag, ab) = self.accent.rgb();
        let accent_is_light = (0.299 * ar + 0.587 * ag + 0.114 * ab) > 0.62;
        let (c_top, c_mid, c_bot, b_top, b_bot, _, is_horiz) = self
            .bg_style
            .resolved_gradient(self.bg_style_end, self.bg_opacity.max(0.86));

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
            for (spread, y_off, alpha) in [(6.0, 5.0, 0.16), (2.5, 2.5, 0.26)] {
                if let Ok(sh) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: alpha,
                    },
                    None,
                ) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: ox - spread,
                                top: oy - spread + y_off,
                                right: ox + pw + spread,
                                bottom: oy + ph + spread + y_off,
                            },
                            radiusX: radius + spread * 0.4,
                            radiusY: radius + spread * 0.4,
                        },
                        &sh,
                    );
                }
            }

            let panel_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: ox + 0.5,
                    top: oy + 0.5,
                    right: ox + pw - 0.5,
                    bottom: oy + ph - 0.5,
                },
                radiusX: radius,
                radiusY: radius,
            };

            // 2. Background gradient
            let bg_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: c_top[0],
                        g: c_top[1],
                        b: c_top[2],
                        a: (c_top[3] + 0.08).min(0.97),
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: D2D1_COLOR_F {
                        r: c_mid[0],
                        g: c_mid[1],
                        b: c_mid[2],
                        a: (c_mid[3] + 0.08).min(0.97),
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: c_bot[0],
                        g: c_bot[1],
                        b: c_bot[2],
                        a: (c_bot[3] + 0.08).min(0.98),
                    },
                },
            ];
            if let Ok(sc) =
                rt.CreateGradientStopCollection(&bg_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            {
                let gp = if is_horiz {
                    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: ox, y: oy },
                        endPoint: D2D_POINT_2F { x: ox + pw, y: oy },
                    }
                } else {
                    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: 0.0, y: oy },
                        endPoint: D2D_POINT_2F { x: 0.0, y: oy + ph },
                    }
                };
                if let Ok(bg) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                    rt.FillRoundedRectangle(&panel_rr, &bg);
                }
            }

            // 3. Border
            let b_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: b_top[0],
                        g: b_top[1],
                        b: b_top[2],
                        a: b_top[3],
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: b_bot[0],
                        g: b_bot[1],
                        b: b_bot[2],
                        a: b_bot[3],
                    },
                },
            ];
            if let Ok(sc) =
                rt.CreateGradientStopCollection(&b_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            {
                let gp = if is_horiz {
                    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: ox, y: oy },
                        endPoint: D2D_POINT_2F { x: ox + pw, y: oy },
                    }
                } else {
                    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: 0.0, y: oy },
                        endPoint: D2D_POINT_2F { x: 0.0, y: oy + ph },
                    }
                };
                if let Ok(bb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                    rt.DrawRoundedRectangle(&panel_rr, &bb, 1.1, None);
                }
            }

            let white_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.96,
                    g: 0.97,
                    b: 1.0,
                    a: 0.96,
                },
                None,
            );
            let dark_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.06,
                    g: 0.07,
                    b: 0.09,
                    a: 0.98,
                },
                None,
            );
            let track_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.12,
                },
                None,
            );
            let accent_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: ar,
                    g: ag,
                    b: ab,
                    a: 0.96,
                },
                None,
            );

            // 4. Title
            if let Ok(wb) = &white_b {
                let tw: Vec<u16> = OsStr::new("Timer").encode_wide().collect();
                rt.DrawText(
                    &tw,
                    &self.title_fmt,
                    &D2D_RECT_F {
                        left: ox + 20.0,
                        top: oy + 14.0,
                        right: ox + pw - 20.0,
                        bottom: oy + 40.0,
                    },
                    wb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            // 5. Big countdown `MM:SS`
            let m = self.remaining_secs / 60;
            let s = self.remaining_secs % 60;
            let time_s = format!("{:02}:{:02}", m, s);
            if let Ok(wb) = &white_b {
                let tw: Vec<u16> = OsStr::new(&time_s).encode_wide().collect();
                rt.DrawText(
                    &tw,
                    &self.big_fmt,
                    &D2D_RECT_F {
                        left: ox + 18.0,
                        top: oy + 48.0,
                        right: ox + pw - 18.0,
                        bottom: oy + 114.0,
                    },
                    wb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            // 6. Progress bar
            let bar_l = ox + 20.0;
            let bar_r = ox + pw - 20.0;
            let bar_y = oy + 124.0;
            if let Ok(tb) = &track_b {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: bar_l,
                            top: bar_y,
                            right: bar_r,
                            bottom: bar_y + 6.0,
                        },
                        radiusX: 3.0,
                        radiusY: 3.0,
                    },
                    tb,
                );
            }
            let frac = if self.total_secs > 0 {
                (self.remaining_secs as f32 / self.total_secs as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            if frac > 0.01 {
                if let Ok(ab) = &accent_b {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: bar_l,
                                top: bar_y,
                                right: bar_l + (bar_r - bar_l) * frac,
                                bottom: bar_y + 6.0,
                            },
                            radiusX: 3.0,
                            radiusY: 3.0,
                        },
                        ab,
                    );
                }
            }

            // 7. Preset pills (`-1`, p0, p1, p2, `+1`)
            let labels = [
                "-1m".to_string(),
                format!("{}m", self.presets[0]),
                format!("{}m", self.presets[1]),
                format!("{}m", self.presets[2]),
                "+1m".to_string(),
            ];
            for (idx, lbl) in labels.iter().enumerate() {
                let r = Self::preset_rect(idx);
                let is_sel = (1..=3).contains(&idx) && self.total_secs == self.presets[idx - 1] * 60;
                if is_sel {
                    if let Ok(ab) = &accent_b {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: r,
                                radiusX: 12.0,
                                radiusY: 12.0,
                            },
                            ab,
                        );
                    }
                } else if let Ok(tb) = &track_b {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: r,
                            radiusX: 12.0,
                            radiusY: 12.0,
                        },
                        tb,
                    );
                }
                let text_b = if is_sel && accent_is_light {
                    &dark_b
                } else {
                    &white_b
                };
                if let Ok(tb) = text_b {
                    let lw: Vec<u16> = OsStr::new(lbl).encode_wide().collect();
                    rt.DrawText(
                        &lw,
                        &self.btn_fmt,
                        &r,
                        tb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            // 8. Start/Pause + Reset buttons
            let sr = Self::start_btn_rect();
            if let Ok(ab) = &accent_b {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: sr,
                        radiusX: 14.0,
                        radiusY: 14.0,
                    },
                    ab,
                );
            }
            let start_lbl = if self.running { "Pausa" } else { "Avvia" };
            let start_tb = if accent_is_light { &dark_b } else { &white_b };
            if let Ok(tb) = start_tb {
                let lw: Vec<u16> = OsStr::new(start_lbl).encode_wide().collect();
                rt.DrawText(
                    &lw,
                    &self.btn_fmt,
                    &sr,
                    tb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            let rr = Self::reset_btn_rect();
            if let Ok(tb) = &track_b {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rr,
                        radiusX: 14.0,
                        radiusY: 14.0,
                    },
                    tb,
                );
            }
            if let Ok(wb) = &white_b {
                let lw: Vec<u16> = OsStr::new("Reset").encode_wide().collect();
                rt.DrawText(
                    &lw,
                    &self.btn_fmt,
                    &rr,
                    wb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            let _ = rt.EndDraw(None, None);
        }

        surf.present(self.hwnd, self.pos_x, self.pos_y);
    }
}

unsafe extern "system" fn timer_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TimerPopupWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let tp = &mut *ptr;

    match msg {
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                tp.hide();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            tp.on_left_up(x, y);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
