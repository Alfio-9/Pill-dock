use crate::core::config::{AccentColor, BackgroundStyle};
use crate::core::layered::{trim_working_set, LayeredSurface};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, SYSTEMTIME, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DCRenderTarget, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, LoadCursorW, RegisterClassW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW,
    GWLP_USERDATA, HWND_TOPMOST, IDC_HAND, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOW, WA_INACTIVE,
    WM_ACTIVATE, WM_LBUTTONUP, WM_NCCREATE, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

const CAL_W: i32 = 316;
const CAL_H: i32 = 316;
const SHADOW_PAD: i32 = 14;

pub struct CalendarWindow {
    pub hwnd: HWND,
    rt: ID2D1DCRenderTarget,
    title_fmt: IDWriteTextFormat,
    dow_fmt: IDWriteTextFormat,
    day_fmt: IDWriteTextFormat,
    btn_fmt: IDWriteTextFormat,
    surface: Option<LayeredSurface>,

    visible: bool,
    view_year: i32,
    view_month: i32, // 1..=12
    accent: AccentColor,
    bg_style: BackgroundStyle,
    bg_style_end: Option<BackgroundStyle>,
    bg_opacity: f32,
    pos_x: i32,
    pos_y: i32,
}

impl CalendarWindow {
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
        let dow_fmt =
            make_fmt(12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let day_fmt =
            make_fmt(14.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let btn_fmt =
            make_fmt(13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;

        let st: SYSTEMTIME = unsafe { GetLocalTime() };
        let mut cal = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            rt,
            title_fmt,
            dow_fmt,
            day_fmt,
            btn_fmt,
            surface: None,
            visible: false,
            view_year: st.wYear as i32,
            view_month: st.wMonth as i32,
            accent: AccentColor::Ice,
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            bg_opacity: 0.90,
            pos_x: 0,
            pos_y: 0,
        });

        unsafe {
            let class_name = w!("PillDockCalendarClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(cal_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *cal as *mut CalendarWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class_name,
                w!("Calendario PillDock"),
                WS_POPUP,
                0,
                0,
                CAL_W + SHADOW_PAD * 2,
                CAL_H + SHADOW_PAD * 2,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            cal.hwnd = hwnd;
        }

        Ok(cal)
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn toggle(
        &mut self,
        anchor_cx: i32,
        anchor_bottom_y: i32,
        accent: AccentColor,
        bg_style: BackgroundStyle,
        bg_style_end: Option<BackgroundStyle>,
        bg_opacity: f32,
        monitor_rect: RECT,
    ) {
        if self.visible {
            self.hide();
            return;
        }
        let st: SYSTEMTIME = unsafe { GetLocalTime() };
        self.view_year = st.wYear as i32;
        self.view_month = st.wMonth as i32;
        self.accent = accent;
        self.bg_style = bg_style;
        self.bg_style_end = bg_style_end;
        self.bg_opacity = bg_opacity;

        let win_w = CAL_W + SHADOW_PAD * 2;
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

    fn prev_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + CAL_W as f32 - 118.0,
            top: oy + 16.0,
            right: ox + CAL_W as f32 - 90.0,
            bottom: oy + 42.0,
        }
    }

    fn today_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + CAL_W as f32 - 86.0,
            top: oy + 16.0,
            right: ox + CAL_W as f32 - 44.0,
            bottom: oy + 42.0,
        }
    }

    fn next_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + CAL_W as f32 - 40.0,
            top: oy + 16.0,
            right: ox + CAL_W as f32 - 12.0,
            bottom: oy + 42.0,
        }
    }

    fn in_rect(r: D2D_RECT_F, fx: f32, fy: f32) -> bool {
        fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom
    }

    fn on_left_up(&mut self, x: i32, y: i32) {
        let fx = x as f32;
        let fy = y as f32;
        if Self::in_rect(Self::prev_btn_rect(), fx, fy) {
            self.view_month -= 1;
            if self.view_month < 1 {
                self.view_month = 12;
                self.view_year -= 1;
            }
            self.render();
        } else if Self::in_rect(Self::next_btn_rect(), fx, fy) {
            self.view_month += 1;
            if self.view_month > 12 {
                self.view_month = 1;
                self.view_year += 1;
            }
            self.render();
        } else if Self::in_rect(Self::today_btn_rect(), fx, fy) {
            let st: SYSTEMTIME = unsafe { GetLocalTime() };
            self.view_year = st.wYear as i32;
            self.view_month = st.wMonth as i32;
            self.render();
        }
    }

    fn render(&mut self) {
        let win_w = CAL_W + SHADOW_PAD * 2;
        let win_h = CAL_H + SHADOW_PAD * 2;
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
        let pw = CAL_W as f32;
        let ph = CAL_H as f32;
        let radius = 20.0;

        let st: SYSTEMTIME = unsafe { GetLocalTime() };
        let today_y = st.wYear as i32;
        let today_m = st.wMonth as i32;
        let today_d = st.wDay as i32;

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

            // 2. Background gradient matching Top Island style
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
                    position: 0.55,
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
            let muted_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.65,
                    g: 0.70,
                    b: 0.78,
                    a: 0.85,
                },
                None,
            );
            let dim_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.55,
                    g: 0.60,
                    b: 0.68,
                    a: 0.40,
                },
                None,
            );
            let btn_bg = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.11,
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
            let dark_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.06,
                    g: 0.07,
                    b: 0.09,
                    a: 0.98,
                },
                None,
            );

            // 4. Month & Year Header + ‹ | Oggi | › buttons
            let month_name = match self.view_month {
                1 => "Gennaio",
                2 => "Febbraio",
                3 => "Marzo",
                4 => "Aprile",
                5 => "Maggio",
                6 => "Giugno",
                7 => "Luglio",
                8 => "Agosto",
                9 => "Settembre",
                10 => "Ottobre",
                11 => "Novembre",
                _ => "Dicembre",
            };
            let header_str = format!("{} {}", month_name, self.view_year);
            if let Ok(wb) = &white_b {
                let hw: Vec<u16> = OsStr::new(&header_str).encode_wide().collect();
                rt.DrawText(
                    &hw,
                    &self.title_fmt,
                    &D2D_RECT_F {
                        left: ox + 18.0,
                        top: oy + 14.0,
                        right: ox + pw - 122.0,
                        bottom: oy + 44.0,
                    },
                    wb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            for (r, lbl) in [
                (Self::prev_btn_rect(), "‹"),
                (Self::today_btn_rect(), "Oggi"),
                (Self::next_btn_rect(), "›"),
            ] {
                if let Ok(bb) = &btn_bg {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: r,
                            radiusX: 11.0,
                            radiusY: 11.0,
                        },
                        bb,
                    );
                }
                if let Ok(wb) = &white_b {
                    let lw: Vec<u16> = OsStr::new(lbl).encode_wide().collect();
                    rt.DrawText(
                        &lw,
                        &self.btn_fmt,
                        &r,
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            // 5. Weekday header (Mon..Sun)
            let grid_l = ox + 16.0;
            let cell_w = (pw - 32.0) / 7.0;
            let dow_top = oy + 54.0;
            for (i, d) in ["L", "M", "M", "G", "V", "S", "D"].iter().enumerate() {
                if let Ok(mb) = &muted_b {
                    let dw: Vec<u16> = OsStr::new(d).encode_wide().collect();
                    let x = grid_l + (i as f32) * cell_w;
                    rt.DrawText(
                        &dw,
                        &self.dow_fmt,
                        &D2D_RECT_F {
                            left: x,
                            top: dow_top,
                            right: x + cell_w,
                            bottom: dow_top + 22.0,
                        },
                        mb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            // 6. 6x7 Days Grid (Monday-first)
            let first_wd = weekday_monday_first(self.view_year, self.view_month, 1);
            let days_cur = days_in_month(self.view_year, self.view_month);
            let (prev_y, prev_m) = if self.view_month == 1 {
                (self.view_year - 1, 12)
            } else {
                (self.view_year, self.view_month - 1)
            };
            let days_prev = days_in_month(prev_y, prev_m);

            let grid_top = oy + 82.0;
            let cell_h = 36.0;

            for cell in 0..42 {
                let row = cell / 7;
                let col = cell % 7;
                let x = grid_l + (col as f32) * cell_w;
                let y = grid_top + (row as f32) * cell_h;

                let (day_num, in_month) = if cell < first_wd {
                    (days_prev - first_wd + cell + 1, false)
                } else if cell < first_wd + days_cur {
                    (cell - first_wd + 1, true)
                } else {
                    (cell - first_wd - days_cur + 1, false)
                };

                let is_today = in_month
                    && self.view_year == today_y
                    && self.view_month == today_m
                    && day_num == today_d;

                if is_today {
                    if let Ok(ab) = &accent_b {
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F {
                                    x: x + cell_w * 0.5,
                                    y: y + cell_h * 0.5,
                                },
                                radiusX: 15.0,
                                radiusY: 15.0,
                            },
                            ab,
                        );
                    }
                }

                let text_b = if is_today {
                    if accent_is_light { &dark_b } else { &white_b }
                } else if in_month {
                    &white_b
                } else {
                    &dim_b
                };

                if let Ok(tb) = text_b {
                    let s = format!("{}", day_num);
                    let sw: Vec<u16> = OsStr::new(&s).encode_wide().collect();
                    rt.DrawText(
                        &sw,
                        &self.day_fmt,
                        &D2D_RECT_F {
                            left: x,
                            top: y,
                            right: x + cell_w,
                            bottom: y + cell_h,
                        },
                        tb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            let _ = rt.EndDraw(None, None);
        }

        surf.present(self.hwnd, self.pos_x, self.pos_y);
    }
}

fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

fn days_in_month(y: i32, m: i32) -> i32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(y) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Returns 0 for Monday .. 6 for Sunday (Sakamoto's algorithm).
fn weekday_monday_first(y: i32, m: i32, d: i32) -> i32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    let sun0 = (y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + d) % 7;
    (sun0 + 6) % 7
}

unsafe extern "system" fn cal_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut CalendarWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cal = &mut *ptr;

    match msg {
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                cal.hide();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            cal.on_left_up(x, y);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
