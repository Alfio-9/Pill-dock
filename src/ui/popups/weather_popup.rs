use crate::core::config::{AccentColor, BackgroundStyle};
use crate::ui::popups::control_center::{
    TOP_CMD_REFRESH_WEATHER, TOP_CMD_SET_WEATHER_CITY, WM_TOP_ISLAND_CMD,
};
use crate::core::layered::{trim_working_set, LayeredSurface};
use crate::system::sys_monitor::{WeatherData, WeatherKind};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DCRenderTarget, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, LoadCursorW, PostMessageW, RegisterClassW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW,
    GWLP_USERDATA, HWND_TOPMOST, IDC_HAND, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOW, WA_INACTIVE,
    WM_ACTIVATE, WM_CHAR, WM_KEYDOWN, WM_LBUTTONUP, WM_NCCREATE, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const WEATHER_W: i32 = 332;
const WEATHER_H: i32 = 368;
const SHADOW_PAD: i32 = 14;

pub struct WeatherPopupWindow {
    pub hwnd: HWND,
    owner_hwnd: HWND,
    rt: ID2D1DCRenderTarget,
    city_fmt: IDWriteTextFormat,
    cond_fmt: IDWriteTextFormat,
    temp_fmt: IDWriteTextFormat,
    stat_fmt: IDWriteTextFormat,
    stat_val_fmt: IDWriteTextFormat,
    small_center_fmt: IDWriteTextFormat,
    hour_temp_fmt: IDWriteTextFormat,
    day_fmt: IDWriteTextFormat,
    day_temp_fmt: IDWriteTextFormat,
    surface: Option<LayeredSurface>,

    visible: bool,
    data: Option<WeatherData>,
    editing_city: bool,
    city_input: String,
    pending_city: Option<String>,
    status_msg: Option<String>,
    accent: AccentColor,
    bg_style: BackgroundStyle,
    bg_style_end: Option<BackgroundStyle>,
    bg_opacity: f32,
    pos_x: i32,
    pos_y: i32,
}

impl WeatherPopupWindow {
    pub fn new(
        hinstance: HINSTANCE,
        owner_hwnd: HWND,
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

        let city_fmt = make_fmt(17.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let cond_fmt = make_fmt(12.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let temp_fmt = make_fmt(42.0, DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let stat_fmt = make_fmt(11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let stat_val_fmt =
            make_fmt(12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_TRAILING)?;
        let small_center_fmt =
            make_fmt(11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let hour_temp_fmt =
            make_fmt(13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let day_fmt = make_fmt(13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let day_temp_fmt =
            make_fmt(12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_TRAILING)?;

        let mut wp = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            owner_hwnd,
            rt,
            city_fmt,
            cond_fmt,
            temp_fmt,
            stat_fmt,
            stat_val_fmt,
            small_center_fmt,
            hour_temp_fmt,
            day_fmt,
            day_temp_fmt,
            surface: None,
            visible: false,
            data: None,
            editing_city: false,
            city_input: String::new(),
            pending_city: None,
            status_msg: None,
            accent: AccentColor::Ice,
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            bg_opacity: 0.90,
            pos_x: 0,
            pos_y: 0,
        });

        unsafe {
            let class_name = w!("PillDockWeatherPopupClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(weather_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *wp as *mut WeatherPopupWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class_name,
                w!("Meteo PillDock"),
                WS_POPUP,
                0,
                0,
                WEATHER_W + SHADOW_PAD * 2,
                WEATHER_H + SHADOW_PAD * 2,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            wp.hwnd = hwnd;
        }

        Ok(wp)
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
        data: Option<WeatherData>,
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
        self.data = data;

        let win_w = WEATHER_W + SHADOW_PAD * 2;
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

    pub fn update_data(&mut self, data: Option<WeatherData>) {
        if self.data != data {
            self.data = data;
            self.status_msg = None;
            if self.visible {
                self.render();
            }
        }
    }

    pub fn take_pending_city(&mut self) -> Option<String> {
        self.pending_city.take()
    }

    pub fn hide(&mut self) {
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.editing_city = false;
            self.status_msg = None;
            self.surface = None;
            trim_working_set();
        }
    }

    fn refresh_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + WEATHER_W as f32 - 44.0,
            top: oy + 16.0,
            right: ox + WEATHER_W as f32 - 16.0,
            bottom: oy + 44.0,
        }
    }

    fn city_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + WEATHER_W as f32 - 104.0,
            top: oy + 16.0,
            right: ox + WEATHER_W as f32 - 50.0,
            bottom: oy + 44.0,
        }
    }

    fn commit_city_edit(&mut self) {
        let city = self.city_input.trim().to_string();
        self.editing_city = false;
        if !city.is_empty() {
            self.status_msg = Some(format!("Aggiornamento {}…", city));
            self.pending_city = Some(city);
            self.render();
            unsafe {
                let _ = PostMessageW(
                    self.owner_hwnd,
                    WM_TOP_ISLAND_CMD,
                    WPARAM(TOP_CMD_SET_WEATHER_CITY),
                    LPARAM(0),
                );
            }
        } else {
            self.render();
        }
    }

    fn on_left_up(&mut self, x: i32, y: i32) {
        let fx = x as f32;
        let fy = y as f32;
        let r = Self::refresh_btn_rect();
        let c = Self::city_btn_rect();
        if fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom {
            self.editing_city = false;
            self.status_msg = Some("Aggiornamento…".to_string());
            self.render();
            unsafe {
                let _ = PostMessageW(
                    self.owner_hwnd,
                    WM_TOP_ISLAND_CMD,
                    WPARAM(TOP_CMD_REFRESH_WEATHER),
                    LPARAM(0),
                );
            }
        } else if fx >= c.left && fx <= c.right && fy >= c.top && fy <= c.bottom {
            if self.editing_city {
                self.commit_city_edit();
            } else {
                self.editing_city = true;
                self.city_input.clear();
                self.render();
            }
        }
    }

    fn on_char(&mut self, ch: char) {
        if !self.editing_city {
            return;
        }
        if ch == '\r' || ch == '\n' {
            self.commit_city_edit();
        } else if ch == '\x08' {
            self.city_input.pop();
            self.render();
        } else if ch == '\x1b' {
            self.editing_city = false;
            self.render();
        } else if !ch.is_control() && self.city_input.chars().count() < 36 {
            self.city_input.push(ch);
            self.render();
        }
    }

    fn render(&mut self) {
        let win_w = WEATHER_W + SHADOW_PAD * 2;
        let win_h = WEATHER_H + SHADOW_PAD * 2;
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
        let pw = WEATHER_W as f32;
        let ph = WEATHER_H as f32;
        let radius = 20.0;

        let (ar, ag, ab) = self.accent.rgb();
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

            // 2. Background gradient matching Calendar & Top Island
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
                    r: 0.68,
                    g: 0.73,
                    b: 0.82,
                    a: 0.88,
                },
                None,
            );
            let card_bg = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.06,
                },
                None,
            );
            let card_border = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.10,
                },
                None,
            );
            let rain_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.45,
                    g: 0.78,
                    b: 1.0,
                    a: 0.92,
                },
                None,
            );
            let accent_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: ar,
                    g: ag,
                    b: ab,
                    a: 0.92,
                },
                None,
            );
            let track_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.14,
                },
                None,
            );

            // City (inline edit) + Refresh buttons
            let city_lbl = if self.editing_city { "OK" } else { "Città" };
            for (btn_r, lbl, is_accent) in [
                (Self::city_btn_rect(), city_lbl, self.editing_city),
                (Self::refresh_btn_rect(), "↻", false),
            ] {
                if is_accent {
                    if let Ok(ab) = &accent_b {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: btn_r,
                                radiusX: 11.0,
                                radiusY: 11.0,
                            },
                            ab,
                        );
                    }
                } else if let Ok(cb) = &card_bg {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: btn_r,
                            radiusX: 11.0,
                            radiusY: 11.0,
                        },
                        cb,
                    );
                }
                if let Ok(wb) = &white_b {
                    let rw: Vec<u16> = OsStr::new(lbl).encode_wide().collect();
                    rt.DrawText(
                        &rw,
                        &self.hour_temp_fmt,
                        &btn_r,
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            if self.editing_city {
                // Inline city input box right in the header
                let box_r = D2D_RECT_F {
                    left: ox + 16.0,
                    top: oy + 14.0,
                    right: ox + pw - 112.0,
                    bottom: oy + 44.0,
                };
                if let Ok(cb) = &card_bg {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: box_r, radiusX: 10.0, radiusY: 10.0 },
                        cb,
                    );
                }
                if let Ok(ab) = &accent_b {
                    rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: box_r, radiusX: 10.0, radiusY: 10.0 },
                        ab,
                        1.4,
                        None,
                    );
                }
                let disp = if self.city_input.is_empty() {
                    "Scrivi città + Invio…".to_string()
                } else {
                    format!("{}|", self.city_input)
                };
                let br = if self.city_input.is_empty() { &muted_b } else { &white_b };
                if let Ok(b) = br {
                    let dw: Vec<u16> = OsStr::new(&disp).encode_wide().collect();
                    rt.DrawText(
                        &dw,
                        &self.cond_fmt,
                        &D2D_RECT_F {
                            left: box_r.left + 10.0,
                            top: box_r.top,
                            right: box_r.right - 8.0,
                            bottom: box_r.bottom,
                        },
                        b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            if let Some(w) = &self.data {
                // 4. Header: City + Condition (hidden while inline editing city)
                if !self.editing_city {
                    if let Ok(wb) = &white_b {
                        let cw: Vec<u16> = OsStr::new(&w.city).encode_wide().collect();
                        rt.DrawText(
                            &cw,
                            &self.city_fmt,
                            &D2D_RECT_F {
                                left: ox + 18.0,
                                top: oy + 14.0,
                                right: ox + pw - 112.0,
                                bottom: oy + 36.0,
                            },
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    if let Ok(mb) = &muted_b {
                        let sub = self.status_msg.as_deref().unwrap_or(&w.condition);
                        let dw: Vec<u16> = OsStr::new(sub).encode_wide().collect();
                        rt.DrawText(
                            &dw,
                            &self.cond_fmt,
                            &D2D_RECT_F {
                                left: ox + 18.0,
                                top: oy + 36.0,
                                right: ox + pw - 112.0,
                                bottom: oy + 54.0,
                            },
                            mb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                // 5. Hero section: Large weather icon + Big Temp + Right-side stats card
                let hero_y = oy + 62.0;
                draw_weather_icon_scaled(rt, w.kind, ox + 42.0, hero_y + 34.0, 2.25);

                if let Ok(wb) = &white_b {
                    let tw: Vec<u16> = OsStr::new(&w.temp_str).encode_wide().collect();
                    rt.DrawText(
                        &tw,
                        &self.temp_fmt,
                        &D2D_RECT_F {
                            left: ox + 74.0,
                            top: hero_y + 4.0,
                            right: ox + 178.0,
                            bottom: hero_y + 64.0,
                        },
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                // Stats mini-card (Feels like / Humidity / Wind)
                let stat_rect = D2D_RECT_F {
                    left: ox + 174.0,
                    top: hero_y + 2.0,
                    right: ox + pw - 16.0,
                    bottom: hero_y + 68.0,
                };
                if let Ok(cb) = &card_bg {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: stat_rect,
                            radiusX: 12.0,
                            radiusY: 12.0,
                        },
                        cb,
                    );
                }
                if let Ok(cbor) = &card_border {
                    rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: stat_rect,
                            radiusX: 12.0,
                            radiusY: 12.0,
                        },
                        cbor,
                        0.8,
                        None,
                    );
                }
                let stats = [
                    ("Percepita", w.feels_like.as_str()),
                    ("Umidità", w.humidity.as_str()),
                    ("Vento", w.wind_kmh.as_str()),
                ];
                for (idx, (lbl, val)) in stats.iter().enumerate() {
                    let ry = stat_rect.top + 5.0 + (idx as f32) * 19.0;
                    if let Ok(mb) = &muted_b {
                        let lw: Vec<u16> = OsStr::new(lbl).encode_wide().collect();
                        rt.DrawText(
                            &lw,
                            &self.stat_fmt,
                            &D2D_RECT_F {
                                left: stat_rect.left + 10.0,
                                top: ry,
                                right: stat_rect.right - 52.0,
                                bottom: ry + 18.0,
                            },
                            mb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    if let Ok(wb) = &white_b {
                        let vw: Vec<u16> = OsStr::new(val).encode_wide().collect();
                        rt.DrawText(
                            &vw,
                            &self.stat_val_fmt,
                            &D2D_RECT_F {
                                left: stat_rect.left + 58.0,
                                top: ry,
                                right: stat_rect.right - 10.0,
                                bottom: ry + 18.0,
                            },
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                // 6. Hourly strip (4 glass mini-cards)
                let hour_top = oy + 142.0;
                let hour_h = 74.0;
                if !w.hourly.is_empty() {
                    let count = w.hourly.len().min(4);
                    let gap = 8.0;
                    let total_w = pw - 32.0;
                    let slot_w = (total_w - gap * ((count as f32) - 1.0)) / (count as f32);
                    for (i, slot) in w.hourly.iter().take(4).enumerate() {
                        let sx = ox + 16.0 + (i as f32) * (slot_w + gap);
                        let sr = D2D_RECT_F {
                            left: sx,
                            top: hour_top,
                            right: sx + slot_w,
                            bottom: hour_top + hour_h,
                        };
                        if let Ok(cb) = &card_bg {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: sr,
                                    radiusX: 12.0,
                                    radiusY: 12.0,
                                },
                                cb,
                            );
                        }
                        if let Ok(cbor) = &card_border {
                            rt.DrawRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: sr,
                                    radiusX: 12.0,
                                    radiusY: 12.0,
                                },
                                cbor,
                                0.8,
                                None,
                            );
                        }
                        if let Ok(mb) = &muted_b {
                            let tw: Vec<u16> = OsStr::new(&slot.time_label).encode_wide().collect();
                            rt.DrawText(
                                &tw,
                                &self.small_center_fmt,
                                &D2D_RECT_F {
                                    left: sx,
                                    top: hour_top + 6.0,
                                    right: sx + slot_w,
                                    bottom: hour_top + 22.0,
                                },
                                mb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        draw_weather_icon_scaled(
                            rt,
                            slot.kind,
                            sx + slot_w * 0.5,
                            hour_top + 37.0,
                            1.05,
                        );
                        if let Ok(wb) = &white_b {
                            let vw: Vec<u16> = OsStr::new(&slot.temp_str).encode_wide().collect();
                            rt.DrawText(
                                &vw,
                                &self.hour_temp_fmt,
                                &D2D_RECT_F {
                                    left: sx,
                                    top: hour_top + 50.0,
                                    right: sx + slot_w,
                                    bottom: hour_top + 70.0,
                                },
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }

                // 7. 3-Day Forecast Card
                let fc_top = oy + 228.0;
                let fc_rect = D2D_RECT_F {
                    left: ox + 16.0,
                    top: fc_top,
                    right: ox + pw - 16.0,
                    bottom: oy + ph - 16.0,
                };
                if let Ok(cb) = &card_bg {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: fc_rect,
                            radiusX: 14.0,
                            radiusY: 14.0,
                        },
                        cb,
                    );
                }
                if let Ok(cbor) = &card_border {
                    rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: fc_rect,
                            radiusX: 14.0,
                            radiusY: 14.0,
                        },
                        cbor,
                        0.8,
                        None,
                    );
                }

                if !w.forecast.is_empty() {
                    let g_min = w.forecast.iter().map(|d| d.min_c).min().unwrap_or(0);
                    let g_max = w
                        .forecast
                        .iter()
                        .map(|d| d.max_c)
                        .max()
                        .unwrap_or(20)
                        .max(g_min + 1);
                    let span = (g_max - g_min) as f32;
                    let row_h = (fc_rect.bottom - fc_rect.top - 12.0) / 3.0;

                    for (i, d) in w.forecast.iter().take(3).enumerate() {
                        let ry = fc_rect.top + 6.0 + (i as f32) * row_h;
                        let rcy = ry + row_h * 0.5;

                        if let Ok(wb) = &white_b {
                            let dw: Vec<u16> = OsStr::new(&d.day_label).encode_wide().collect();
                            rt.DrawText(
                                &dw,
                                &self.day_fmt,
                                &D2D_RECT_F {
                                    left: fc_rect.left + 12.0,
                                    top: ry,
                                    right: fc_rect.left + 84.0,
                                    bottom: ry + row_h,
                                },
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }

                        draw_weather_icon_scaled(rt, d.kind, fc_rect.left + 102.0, rcy, 1.0);

                        if d.rain_pct >= 15 {
                            if let Ok(rb) = &rain_b {
                                let rw: Vec<u16> =
                                    OsStr::new(&format!("{}%", d.rain_pct)).encode_wide().collect();
                                rt.DrawText(
                                    &rw,
                                    &self.small_center_fmt,
                                    &D2D_RECT_F {
                                        left: fc_rect.left + 116.0,
                                        top: ry,
                                        right: fc_rect.left + 150.0,
                                        bottom: ry + row_h,
                                    },
                                    rb,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                        }

                        // Min temp
                        if let Ok(mb) = &muted_b {
                            let min_w: Vec<u16> =
                                OsStr::new(&format!("{}°", d.min_c)).encode_wide().collect();
                            rt.DrawText(
                                &min_w,
                                &self.day_temp_fmt,
                                &D2D_RECT_F {
                                    left: fc_rect.left + 148.0,
                                    top: ry,
                                    right: fc_rect.left + 180.0,
                                    bottom: ry + row_h,
                                },
                                mb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }

                        // Temperature range bar
                        let bar_l = fc_rect.left + 188.0;
                        let bar_r = fc_rect.right - 46.0;
                        let bar_w = (bar_r - bar_l).max(20.0);
                        if let Ok(tb) = &track_b {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: bar_l,
                                        top: rcy - 3.0,
                                        right: bar_r,
                                        bottom: rcy + 3.0,
                                    },
                                    radiusX: 3.0,
                                    radiusY: 3.0,
                                },
                                tb,
                            );
                        }
                        let f0 = ((d.min_c - g_min) as f32 / span).clamp(0.0, 1.0);
                        let f1 = ((d.max_c - g_min) as f32 / span).clamp(f0 + 0.14, 1.0);
                        if let Ok(ab) = &accent_b {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: bar_l + bar_w * f0,
                                        top: rcy - 3.0,
                                        right: (bar_l + bar_w * f1).min(bar_r),
                                        bottom: rcy + 3.0,
                                    },
                                    radiusX: 3.0,
                                    radiusY: 3.0,
                                },
                                ab,
                            );
                        }

                        // Max temp
                        if let Ok(wb) = &white_b {
                            let max_w: Vec<u16> =
                                OsStr::new(&format!("{}°", d.max_c)).encode_wide().collect();
                            rt.DrawText(
                                &max_w,
                                &self.day_temp_fmt,
                                &D2D_RECT_F {
                                    left: bar_r + 4.0,
                                    top: ry,
                                    right: fc_rect.right - 12.0,
                                    bottom: ry + row_h,
                                },
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }
            } else if let Ok(mb) = &muted_b {
                let lw: Vec<u16> = OsStr::new("Caricamento meteo…").encode_wide().collect();
                rt.DrawText(
                    &lw,
                    &self.day_fmt,
                    &D2D_RECT_F {
                        left: ox + 20.0,
                        top: oy + ph * 0.45,
                        right: ox + pw - 20.0,
                        bottom: oy + ph * 0.55,
                    },
                    mb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            let _ = rt.EndDraw(None, None);
        }

        surf.present(self.hwnd, self.pos_x, self.pos_y);
    }
}

fn draw_weather_icon_scaled(
    rt: &ID2D1DCRenderTarget,
    kind: WeatherKind,
    cx: f32,
    cy: f32,
    s: f32,
) {
    unsafe {
        let sun_c = D2D1_COLOR_F {
            r: 1.0,
            g: 0.82,
            b: 0.28,
            a: 0.98,
        };
        let cloud_c = D2D1_COLOR_F {
            r: 0.88,
            g: 0.92,
            b: 0.98,
            a: 0.96,
        };
        let rain_c = D2D1_COLOR_F {
            r: 0.44,
            g: 0.78,
            b: 1.0,
            a: 0.96,
        };
        match kind {
            WeatherKind::Clear => {
                if let Ok(glow) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 0.78,
                        b: 0.22,
                        a: 0.22,
                    },
                    None,
                ) {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: cx, y: cy },
                            radiusX: 9.2 * s,
                            radiusY: 9.2 * s,
                        },
                        &glow,
                    );
                }
                if let Ok(sb) = rt.CreateSolidColorBrush(&sun_c, None) {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: cx, y: cy },
                            radiusX: 5.8 * s,
                            radiusY: 5.8 * s,
                        },
                        &sb,
                    );
                }
            }
            WeatherKind::PartlyCloudy => {
                if let Ok(sb) = rt.CreateSolidColorBrush(&sun_c, None) {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: cx - 2.6 * s,
                                y: cy - 2.4 * s,
                            },
                            radiusX: 4.5 * s,
                            radiusY: 4.5 * s,
                        },
                        &sb,
                    );
                }
                if let Ok(cb) = rt.CreateSolidColorBrush(&cloud_c, None) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cx - 5.5 * s,
                                top: cy - 0.5 * s,
                                right: cx + 7.2 * s,
                                bottom: cy + 5.6 * s,
                            },
                            radiusX: 3.1 * s,
                            radiusY: 3.1 * s,
                        },
                        &cb,
                    );
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: cx + 1.4 * s,
                                y: cy - 0.8 * s,
                            },
                            radiusX: 3.8 * s,
                            radiusY: 3.8 * s,
                        },
                        &cb,
                    );
                }
            }
            WeatherKind::Cloudy | WeatherKind::Fog => {
                if let Ok(cb) = rt.CreateSolidColorBrush(&cloud_c, None) {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: cx - 1.2 * s,
                                y: cy - 1.6 * s,
                            },
                            radiusX: 4.4 * s,
                            radiusY: 4.4 * s,
                        },
                        &cb,
                    );
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cx - 7.0 * s,
                                top: cy - 1.0 * s,
                                right: cx + 7.2 * s,
                                bottom: cy + 5.4 * s,
                            },
                            radiusX: 3.2 * s,
                            radiusY: 3.2 * s,
                        },
                        &cb,
                    );
                }
            }
            WeatherKind::Rain | WeatherKind::Storm | WeatherKind::Snow => {
                if let Ok(cb) = rt.CreateSolidColorBrush(&cloud_c, None) {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: cx - 1.2 * s,
                                y: cy - 3.4 * s,
                            },
                            radiusX: 3.8 * s,
                            radiusY: 3.8 * s,
                        },
                        &cb,
                    );
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cx - 6.8 * s,
                                top: cy - 3.6 * s,
                                right: cx + 7.0 * s,
                                bottom: cy + 2.0 * s,
                            },
                            radiusX: 2.8 * s,
                            radiusY: 2.8 * s,
                        },
                        &cb,
                    );
                }
                let drop_c = match kind {
                    WeatherKind::Snow => cloud_c,
                    WeatherKind::Storm => sun_c,
                    _ => rain_c,
                };
                if let Ok(db) = rt.CreateSolidColorBrush(&drop_c, None) {
                    for dx in [-3.4_f32, 0.2, 3.8] {
                        rt.DrawLine(
                            D2D_POINT_2F {
                                x: cx + dx * s,
                                y: cy + 3.4 * s,
                            },
                            D2D_POINT_2F {
                                x: cx + (dx - 1.0) * s,
                                y: cy + 7.0 * s,
                            },
                            &db,
                            (1.45 * s).min(2.6),
                            None,
                        );
                    }
                }
            }
        }
    }
}

unsafe extern "system" fn weather_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WeatherPopupWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let wp = &mut *ptr;

    match msg {
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                wp.hide();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            wp.on_left_up(x, y);
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam.0 as u32) {
                wp.on_char(ch);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u32 == 0x1B && wp.editing_city {
                wp.editing_city = false;
                wp.render();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
