use crate::core::config::{AccentColor, BackgroundStyle, StickyNoteConfig};
use crate::core::layered::{trim_working_set, LayeredSurface};
use crate::system::windows_tracker::is_game_active;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DCRenderTarget, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, VK_BACK, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetWindowLongPtrW, KillTimer, LoadCursorW,
    PostMessageW, RegisterClassW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, CREATESTRUCTW, GWLP_USERDATA, HWND_BOTTOM, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, WA_INACTIVE, WM_ACTIVATE,
    WM_APP, WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_TIMER,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_POPUP,
};

pub const WM_NOTE_CHANGED: u32 = WM_APP + 35;
pub const WM_TOGGLE_NOTE: u32 = WM_APP + 36;

const SHADOW_PAD: i32 = 12;
const HEADER_H: f32 = 36.0;
const TIMER_CARET: usize = 1;

pub struct StickyNoteWindow {
    pub hwnd: HWND,
    owner_hwnd: HWND,
    rt: ID2D1DCRenderTarget,
    dwrite: IDWriteFactory,
    header_fmt: IDWriteTextFormat,
    btn_fmt: IDWriteTextFormat,
    body_fmt: IDWriteTextFormat,
    body_font_size: f32,
    surface: Option<LayeredSurface>,

    pub config: StickyNoteConfig,
    accent: AccentColor,
    bg_style: BackgroundStyle,
    bg_style_end: Option<BackgroundStyle>,
    visible: bool,
    focused: bool,
    caret_on: bool,
    dragging: bool,
    drag_off_x: i32,
    drag_off_y: i32,
}

impl StickyNoteWindow {
    pub fn new(
        hinstance: HINSTANCE,
        owner_hwnd: HWND,
        rt: ID2D1DCRenderTarget,
        dwrite: IDWriteFactory,
        cfg: StickyNoteConfig,
    ) -> windows::core::Result<Box<Self>> {
        let make_fmt = |size: f32, weight, align, palign, wrap| unsafe {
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
            let _ = f.SetParagraphAlignment(palign);
            let _ = f.SetWordWrapping(wrap);
            Ok::<_, windows::core::Error>(f)
        };

        let header_fmt = make_fmt(
            13.5,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            DWRITE_WORD_WRAPPING_NO_WRAP,
        )?;
        let btn_fmt = make_fmt(
            12.5,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            DWRITE_WORD_WRAPPING_NO_WRAP,
        )?;
        let font_sz = cfg.font_size.clamp(12.0, 20.0);
        let body_fmt = make_fmt(
            font_sz,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
            DWRITE_WORD_WRAPPING_WRAP,
        )?;

        let w = cfg.width.clamp(210, 440);
        let h = cfg.height.clamp(150, 440);

        let mut note = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            owner_hwnd,
            rt,
            dwrite,
            header_fmt,
            btn_fmt,
            body_fmt,
            body_font_size: font_sz,
            surface: None,
            config: cfg,
            accent: AccentColor::Ice,
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            visible: false,
            focused: false,
            caret_on: false,
            dragging: false,
            drag_off_x: 0,
            drag_off_y: 0,
        });

        unsafe {
            let class_name = w!("PillDockStickyNoteClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(note_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *note as *mut StickyNoteWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                class_name,
                w!("Note PillDock"),
                WS_POPUP,
                0,
                0,
                w + SHADOW_PAD * 2,
                h + SHADOW_PAD * 2,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            note.hwnd = hwnd;
        }

        Ok(note)
    }

    pub fn sync(
        &mut self,
        cfg: &StickyNoteConfig,
        accent: AccentColor,
        bg_style: BackgroundStyle,
        bg_style_end: Option<BackgroundStyle>,
        hide_on_fullscreen: bool,
        ignore_hwnds: &[HWND],
        monitor_rect: RECT,
    ) {
        let should_show =
            cfg.enabled && !(hide_on_fullscreen && is_game_active(ignore_hwnds, monitor_rect));
        if !should_show {
            self.hide();
            return;
        }

        let mut changed = !self.visible
            || accent != self.accent
            || bg_style != self.bg_style
            || bg_style_end != self.bg_style_end
            || cfg.width != self.config.width
            || cfg.height != self.config.height
            || (cfg.opacity - self.config.opacity).abs() > 0.005
            || (cfg.font_size - self.config.font_size).abs() > 0.05
            || cfg.locked != self.config.locked
            || cfg.always_on_top != self.config.always_on_top;

        let z_changed = cfg.always_on_top != self.config.always_on_top || !self.visible;

        // Preserve live typed text while editing
        let keep_text = self.config.text.clone();
        self.config.enabled = cfg.enabled;
        self.config.width = cfg.width.clamp(210, 440);
        self.config.height = cfg.height.clamp(150, 440);
        self.config.opacity = cfg.opacity.clamp(0.55, 0.96);
        self.config.font_size = cfg.font_size.clamp(12.0, 20.0);
        self.config.locked = cfg.locked;
        self.config.always_on_top = cfg.always_on_top;
        if !self.dragging {
            if cfg.x < 0 {
                let def_x = monitor_rect.right - self.config.width - 28;
                if self.config.x != def_x {
                    self.config.x = def_x;
                    changed = true;
                }
            } else if cfg.x != self.config.x {
                self.config.x = cfg.x;
                changed = true;
            }
            if cfg.y != self.config.y {
                self.config.y = cfg.y.clamp(monitor_rect.top + 12, monitor_rect.bottom - 80);
                changed = true;
            }
        }
        if !self.focused && cfg.text != keep_text {
            self.config.text = cfg.text.clone();
            changed = true;
        }

        self.accent = accent;
        self.bg_style = bg_style;
        self.bg_style_end = bg_style_end;

        if (self.config.font_size - self.body_font_size).abs() > 0.05 {
            self.body_font_size = self.config.font_size;
            let res = unsafe {
                self.dwrite.CreateTextFormat(
                    w!("Segoe UI Variable Text"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    self.body_font_size,
                    w!("it-IT"),
                )
            };
            if let Ok(f) = res {
                unsafe {
                    let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                    let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
                    let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
                }
                self.body_fmt = f;
            }
        }

        if changed {
            self.render();
        }
        if z_changed {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                let z = if self.config.always_on_top {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                let _ = SetWindowPos(
                    self.hwnd,
                    z,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
                if !self.config.always_on_top {
                    let _ = SetWindowPos(
                        self.hwnd,
                        HWND_BOTTOM,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                    );
                }
            }
            self.visible = true;
        }
    }

    pub fn hide(&mut self) {
        if self.visible {
            self.stop_focus();
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.surface = None;
            trim_working_set();
        }
    }

    fn stop_focus(&mut self) {
        if self.focused {
            self.focused = false;
            self.caret_on = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_CARET);
            }
        }
    }

    fn notify_owner(&self) {
        unsafe {
            let _ = PostMessageW(self.owner_hwnd, WM_NOTE_CHANGED, WPARAM(0), LPARAM(0));
        }
    }

    fn lock_btn_rect(&self) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = self.config.width as f32;
        D2D_RECT_F {
            left: ox + pw - 86.0,
            top: oy + 7.0,
            right: ox + pw - 62.0,
            bottom: oy + 29.0,
        }
    }

    fn pin_btn_rect(&self) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = self.config.width as f32;
        D2D_RECT_F {
            left: ox + pw - 58.0,
            top: oy + 7.0,
            right: ox + pw - 34.0,
            bottom: oy + 29.0,
        }
    }

    fn clear_btn_rect(&self) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = self.config.width as f32;
        D2D_RECT_F {
            left: ox + pw - 30.0,
            top: oy + 7.0,
            right: ox + pw - 8.0,
            bottom: oy + 29.0,
        }
    }

    fn in_rect(r: D2D_RECT_F, fx: f32, fy: f32) -> bool {
        fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom
    }

    fn on_left_down(&mut self, x: i32, y: i32) {
        let fx = x as f32;
        let fy = y as f32;
        let oy = SHADOW_PAD as f32;

        if Self::in_rect(self.lock_btn_rect(), fx, fy) {
            self.config.locked = !self.config.locked;
            self.notify_owner();
            self.render();
            return;
        }
        if Self::in_rect(self.pin_btn_rect(), fx, fy) {
            self.config.always_on_top = !self.config.always_on_top;
            unsafe {
                let z = if self.config.always_on_top {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                let _ = SetWindowPos(
                    self.hwnd,
                    z,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
            }
            self.notify_owner();
            self.render();
            return;
        }
        if Self::in_rect(self.clear_btn_rect(), fx, fy) {
            self.config.enabled = false;
            self.notify_owner();
            self.hide();
            return;
        }

        // Header drag
        if fy >= oy && fy <= oy + HEADER_H {
            if !self.config.locked {
                let mut pt = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                    SetCapture(self.hwnd);
                }
                self.dragging = true;
                self.drag_off_x = pt.x - (self.config.x - SHADOW_PAD);
                self.drag_off_y = pt.y - (self.config.y - SHADOW_PAD);
            }
            return;
        }

        // Body click -> start typing
        unsafe {
            let _ = SetForegroundWindow(self.hwnd);
        }
        if !self.focused {
            self.focused = true;
            self.caret_on = true;
            unsafe {
                SetTimer(self.hwnd, TIMER_CARET, 530, None);
            }
            // Clear placeholder hint on first edit
            if self.config.text == "• Note rapide\n• Clicca qui per scrivere..." {
                self.config.text.clear();
            }
            self.render();
        }
    }

    fn on_mouse_move(&mut self) {
        if !self.dragging {
            return;
        }
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        self.config.x = pt.x - self.drag_off_x + SHADOW_PAD;
        self.config.y = pt.y - self.drag_off_y + SHADOW_PAD;
        if let Some(surf) = &self.surface {
            surf.present(
                self.hwnd,
                self.config.x - SHADOW_PAD,
                self.config.y - SHADOW_PAD,
            );
        }
    }

    fn on_left_up(&mut self) {
        if self.dragging {
            self.dragging = false;
            unsafe {
                let _ = ReleaseCapture();
            }
            self.notify_owner();
        }
    }

    fn on_char(&mut self, ch_code: u32) {
        if !self.focused {
            return;
        }
        // Ignore control chars except Backspace(8), Tab(9), Enter(13)
        if ch_code == 8 {
            self.config.text.pop();
        } else if ch_code == 13 {
            self.config.text.push('\n');
        } else if ch_code >= 32 {
            if let Some(c) = char::from_u32(ch_code) {
                if self.config.text.chars().count() < 1200 {
                    self.config.text.push(c);
                }
            }
        } else {
            return;
        }
        self.caret_on = true;
        self.notify_owner();
        self.render();
    }

    fn on_key_down(&mut self, vk: u16) {
        if !self.focused {
            return;
        }
        if vk == VK_ESCAPE.0 {
            self.stop_focus();
            self.render();
        } else if vk == VK_BACK.0 || vk == VK_RETURN.0 {
            // Handled in WM_CHAR
        }
    }

    fn render(&mut self) {
        let w = self.config.width.clamp(210, 440);
        let h = self.config.height.clamp(150, 440);
        let win_w = w + SHADOW_PAD * 2;
        let win_h = h + SHADOW_PAD * 2;

        let lock_r = self.lock_btn_rect();
        let pin_r = self.pin_btn_rect();
        let clear_r = self.clear_btn_rect();

        let need_new = self
            .surface
            .as_ref()
            .map(|s| s.width != win_w || s.height != win_h)
            .unwrap_or(true);
        if need_new {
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
        let pw = w as f32;
        let ph = h as f32;
        let radius = 18.0;

        let (ar, ag, ab) = self.accent.rgb();
        let (c_top, c_mid, c_bot, b_top, b_bot, _, is_horiz) = self
            .bg_style
            .resolved_gradient(self.bg_style_end, self.config.opacity);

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
            for (spread, y_off, alpha) in [(5.0, 4.0, 0.14), (2.0, 2.0, 0.22)] {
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

            // 2. Themed glass background
            let bg_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: c_top[0],
                        g: c_top[1],
                        b: c_top[2],
                        a: c_top[3],
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: D2D1_COLOR_F {
                        r: c_mid[0],
                        g: c_mid[1],
                        b: c_mid[2],
                        a: c_mid[3],
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: c_bot[0],
                        g: c_bot[1],
                        b: c_bot[2],
                        a: c_bot[3],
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

            // 3. Border (highlights subtly with accent while typing!)
            if self.focused {
                if let Ok(ab) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: ar,
                        g: ag,
                        b: ab,
                        a: 0.72,
                    },
                    None,
                ) {
                    rt.DrawRoundedRectangle(&panel_rr, &ab, 1.35, None);
                }
            } else {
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
                if let Ok(sc) = rt.CreateGradientStopCollection(
                    &b_stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) {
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
                        rt.DrawRoundedRectangle(&panel_rr, &bb, 1.05, None);
                    }
                }
            }

            let white_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.95,
                    g: 0.97,
                    b: 1.0,
                    a: 0.94,
                },
                None,
            );
            let muted_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.68,
                    g: 0.72,
                    b: 0.80,
                    a: 0.80,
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
            let div_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.10,
                },
                None,
            );
            let pill_bg = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.10,
                },
                None,
            );

            // 4. Header ("Note" + Lock + Pin + Clear)
            if let Ok(wb) = &white_b {
                let hw: Vec<u16> = OsStr::new("Note").encode_wide().collect();
                rt.DrawText(
                    &hw,
                    &self.header_fmt,
                    &D2D_RECT_F {
                        left: ox + 14.0,
                        top: oy + 6.0,
                        right: ox + pw - 92.0,
                        bottom: oy + HEADER_H - 2.0,
                    },
                    wb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            for (r, glyph, active) in [
                (lock_r, if self.config.locked { "L" } else { "U" }, self.config.locked),
                (pin_r, "P", self.config.always_on_top),
                (clear_r, "×", false),
            ] {
                if active {
                    if let Ok(ab) = &accent_b {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: r,
                                radiusX: 7.0,
                                radiusY: 7.0,
                            },
                            ab,
                        );
                    }
                } else if let Ok(pb) = &pill_bg {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: r,
                            radiusX: 7.0,
                            radiusY: 7.0,
                        },
                        pb,
                    );
                }
                let lbl = match glyph {
                    "L" => "🔒",
                    "U" => "🔓",
                    "P" => "📌",
                    _ => "×",
                };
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

            if let Ok(db) = &div_b {
                rt.DrawLine(
                    D2D_POINT_2F {
                        x: ox + 12.0,
                        y: oy + HEADER_H,
                    },
                    D2D_POINT_2F {
                        x: ox + pw - 12.0,
                        y: oy + HEADER_H,
                    },
                    db,
                    1.0,
                    None,
                );
            }

            // 5. Note body text + blinking caret while focused
            let body_r = D2D_RECT_F {
                left: ox + 14.0,
                top: oy + HEADER_H + 10.0,
                right: ox + pw - 14.0,
                bottom: oy + ph - 12.0,
            };
            let display_str = if self.config.text.is_empty() && !self.focused {
                "Clicca per scrivere...".to_string()
            } else if self.focused && self.caret_on {
                format!("{}│", self.config.text)
            } else {
                self.config.text.clone()
            };
            let text_b = if self.config.text.is_empty() && !self.focused {
                &muted_b
            } else {
                &white_b
            };
            if let Ok(tb) = text_b {
                let bw: Vec<u16> = OsStr::new(&display_str).encode_wide().collect();
                rt.DrawText(
                    &bw,
                    &self.body_fmt,
                    &body_r,
                    tb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            let _ = rt.EndDraw(None, None);
        }

        surf.present(
            self.hwnd,
            self.config.x - SHADOW_PAD,
            self.config.y - SHADOW_PAD,
        );
    }
}

unsafe extern "system" fn note_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut StickyNoteWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let note = &mut *ptr;

    match msg {
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                note.stop_focus();
                note.render();
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            note.on_left_down(x, y);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            note.on_mouse_move();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            note.on_left_up();
            LRESULT(0)
        }
        WM_CHAR => {
            note.on_char(wparam.0 as u32);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            note.on_key_down(wparam.0 as u16);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_CARET && note.focused {
                note.caret_on = !note.caret_on;
                note.render();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
