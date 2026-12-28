use crate::core::config::{accent_rgb_key, AccentColor};
use crate::core::layered::{trim_working_set, LayeredSurface};
use crate::system::windows_tracker::{is_fullscreen_active, is_taskbar_window};
use windows::core::w;
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DCRenderTarget, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClassNameW, GetForegroundWindow, GetWindow,
    GetWindowLongPtrW, GetWindowRect, IsIconic, IsWindowVisible, IsZoomed, RegisterClassW,
    SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE, GW_HWNDPREV, HWND_TOP, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WS_THICKFRAME,
};

const GLOW_PAD: i32 = 6;
/// Strip thickness around top/bottom edges (covers `GLOW_PAD` + rounded corner radius cleanly).
const HORIZ_STRIP_H: i32 = GLOW_PAD + 14;
/// Strip thickness around left/right straight edges (covers `GLOW_PAD` + stroke/glow width).
const VERT_STRIP_W: i32 = GLOW_PAD + 10;

/// 4 non-overlapping thin layered strips (Top, Bottom, Left, Right) that trace the active
/// floating window perimeter while consuming ~0.4 MB instead of an 8–33 MB full-window DIB.
pub struct WindowBorder {
    pub hwnds: [HWND; 4],
    rt: ID2D1DCRenderTarget,
    surfaces: [Option<LayeredSurface>; 4],
    strip_offsets: [(i32, i32); 4],
    visible: bool,
    last_target: HWND,
    last_rect: RECT,
    last_accent: AccentColor,
    last_accent_rgb_key: u32,
    last_thickness: f32,
    last_glow: f32,
    last_aurora: bool,
    aurora_phase: f32,
}

impl WindowBorder {
    pub fn new(hinstance: HINSTANCE, rt: ID2D1DCRenderTarget) -> windows::core::Result<Self> {
        unsafe {
            let class_name = w!("PillDockWindowBorderClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(border_wnd_proc),
                hInstance: hinstance,
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let mut hwnds = [HWND(std::ptr::null_mut()); 4];
            for slot in &mut hwnds {
                *slot = CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    class_name,
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    16,
                    16,
                    None,
                    None,
                    hinstance,
                    None,
                )?;
            }

            Ok(Self {
                hwnds,
                rt,
                surfaces: [None, None, None, None],
                strip_offsets: [(0, 0); 4],
                visible: false,
                last_target: HWND(std::ptr::null_mut()),
                last_rect: RECT::default(),
                last_accent: AccentColor::Ice,
                last_accent_rgb_key: accent_rgb_key(AccentColor::Ice),
                last_thickness: 1.9,
                last_glow: 0.65,
                last_aurora: false,
                aurora_phase: 0.0,
            })
        }
    }

    fn strip_layout(win_w: i32, win_h: i32) -> [(i32, i32, i32, i32); 4] {
        let top_h = HORIZ_STRIP_H.min((win_h / 2).max(1));
        let side_w = VERT_STRIP_W.min((win_w / 2).max(1));
        let side_h = (win_h - top_h * 2).max(1);
        [
            (0, 0, win_w, top_h),                       // Top (includes top-left & top-right corners)
            (0, win_h - top_h, win_w, top_h),           // Bottom (includes bottom-left & bottom-right corners)
            (0, top_h, side_w, side_h),                 // Left middle segment
            (win_w - side_w, top_h, side_w, side_h),    // Right middle segment
        ]
    }

    /// Updates the glowing border to hug the active floating foreground window.
    /// Automatically hides and frees its 4 strip DIBs on maximized, fullscreen, or shell windows.
    pub fn update(
        &mut self,
        enabled: bool,
        accent: AccentColor,
        thickness: f32,
        glow: f32,
        aurora: bool,
        ignore_hwnds: &[HWND],
        monitor_rect: RECT,
    ) {
        if !enabled {
            self.hide();
            return;
        }

        if is_fullscreen_active(ignore_hwnds, monitor_rect) {
            self.hide();
            return;
        }

        let fg = unsafe { GetForegroundWindow() };
        if fg.0.is_null()
            || self.hwnds.contains(&fg)
            || ignore_hwnds.contains(&fg)
            || unsafe {
                !is_taskbar_window(fg) || IsIconic(fg).as_bool() || IsZoomed(fg).as_bool()
            }
        {
            self.hide();
            return;
        }

        // Skip topmost flyout/popup overlays (e.g. Windhawk panels, Quick Settings, volume flyouts)
        unsafe {
            let ex_style = GetWindowLongPtrW(fg, GWL_EXSTYLE) as u32;
            let style = GetWindowLongPtrW(fg, GWL_STYLE) as u32;
            let is_topmost = (ex_style & WS_EX_TOPMOST.0) != 0;
            let is_resizable = (style & WS_THICKFRAME.0) != 0;
            if is_topmost && !is_resizable {
                self.hide();
                return;
            }
        }

        let cls = get_class_name(fg);
        let cls_lower = cls.to_lowercase();
        if cls_lower.contains("macisland")
            || cls_lower.contains("windhawk")
            || cls_lower.contains("popup")
            || cls_lower.contains("controlcenter")
            || matches!(
                cls.as_str(),
                "Progman"
                    | "WorkerW"
                    | "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "Windows.UI.Core.CoreWindow"
                    | "NotifyIconOverflowWindow"
                    | "TopLevelWindowForOverflowXamlIsland"
            )
        {
            self.hide();
            return;
        }

        let mut rc = RECT::default();
        unsafe {
            let hr = DwmGetWindowAttribute(
                fg,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut rc as *mut _ as *mut std::ffi::c_void,
                std::mem::size_of::<RECT>() as u32,
            );
            if hr.is_err() && GetWindowRect(fg, &mut rc).is_err() {
                self.hide();
                return;
            }
        }

        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        let mon_w = monitor_rect.right - monitor_rect.left;
        let mon_h = monitor_rect.bottom - monitor_rect.top;
        if w < 120 || h < 80 || (w >= mon_w && h >= mon_h) {
            self.hide();
            return;
        }

        let thickness = thickness.clamp(1.0, 4.0);
        let glow = glow.clamp(0.0, 1.0);
        if aurora {
            self.aurora_phase = (self.aurora_phase + 0.14) % std::f32::consts::TAU;
        }

        let prev_w = self.last_rect.right - self.last_rect.left;
        let prev_h = self.last_rect.bottom - self.last_rect.top;
        let accent_key = accent_rgb_key(accent);
        let size_or_color_changed = w != prev_w
            || h != prev_h
            || accent_key != self.last_accent_rgb_key
            || (thickness - self.last_thickness).abs() > 0.05
            || (glow - self.last_glow).abs() > 0.02
            || aurora != self.last_aurora
            || aurora
            || self.surfaces[0].is_none();
        let moved = rc.left != self.last_rect.left || rc.top != self.last_rect.top;
        let target_changed = fg != self.last_target;

        self.last_target = fg;
        self.last_rect = rc;
        self.last_accent = accent;
        self.last_accent_rgb_key = accent_key;
        self.last_thickness = thickness;
        self.last_glow = glow;
        self.last_aurora = aurora;

        let wx = rc.left - GLOW_PAD;
        let wy = rc.top - GLOW_PAD;

        if size_or_color_changed {
            self.render(w, h, accent, thickness, glow, aurora, wx, wy);
        } else if moved || !self.visible {
            self.present_strips(wx, wy);
        }

        // Place all 4 strips cleanly right above `fg` in Z-order
        if !self.visible || target_changed || size_or_color_changed || moved {
            unsafe {
                if !self.visible {
                    for &h in &self.hwnds {
                        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                    }
                    self.visible = true;
                }
                let insert_after = GetWindow(fg, GW_HWNDPREV).unwrap_or(HWND_TOP);
                for &h in &self.hwnds {
                    if insert_after != h {
                        let _ = SetWindowPos(
                            h,
                            insert_after,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                        );
                    }
                }
            }
        }
    }

    /// Ultra-fast path called directly from WinEventHook (`EVENT_OBJECT_LOCATIONCHANGE`)
    /// when the currently tracked foreground window moves or resizes — zero polling lag!
    pub fn on_target_moved(&mut self, hwnd: HWND, accent: AccentColor, monitor_rect: RECT) {
        if !self.visible || hwnd != self.last_target {
            return;
        }
        unsafe {
            if !IsWindowVisible(hwnd).as_bool()
                || IsIconic(hwnd).as_bool()
                || IsZoomed(hwnd).as_bool()
            {
                self.hide();
                return;
            }
        }
        let mut rc = RECT::default();
        unsafe {
            let hr = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut rc as *mut _ as *mut std::ffi::c_void,
                std::mem::size_of::<RECT>() as u32,
            );
            if hr.is_err() && GetWindowRect(hwnd, &mut rc).is_err() {
                return;
            }
        }
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        let mon_w = monitor_rect.right - monitor_rect.left;
        let mon_h = monitor_rect.bottom - monitor_rect.top;
        if w < 120 || h < 80 || (w >= mon_w && h >= mon_h) {
            self.hide();
            return;
        }

        let prev_w = self.last_rect.right - self.last_rect.left;
        let prev_h = self.last_rect.bottom - self.last_rect.top;
        let size_changed = w != prev_w || h != prev_h || self.surfaces[0].is_none();
        self.last_rect = rc;

        let wx = rc.left - GLOW_PAD;
        let wy = rc.top - GLOW_PAD;
        if size_changed {
            self.render(
                w,
                h,
                accent,
                self.last_thickness,
                self.last_glow,
                self.last_aurora,
                wx,
                wy,
            );
        } else {
            self.present_strips(wx, wy);
        }
    }

    pub fn hide(&mut self) {
        if self.visible {
            unsafe {
                for &h in &self.hwnds {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
            self.visible = false;
            self.last_target = HWND(std::ptr::null_mut());
            self.last_rect = RECT::default();
            self.surfaces = [None, None, None, None];
            trim_working_set();
        }
    }

    fn present_strips(&self, wx: i32, wy: i32) {
        for i in 0..4 {
            if let Some(surf) = &self.surfaces[i] {
                let (ox, oy) = self.strip_offsets[i];
                surf.present(self.hwnds[i], wx + ox, wy + oy);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render(
        &mut self,
        w: i32,
        h: i32,
        accent: AccentColor,
        thickness: f32,
        glow: f32,
        aurora: bool,
        wx: i32,
        wy: i32,
    ) {
        let win_w = w + GLOW_PAD * 2;
        let win_h = h + GLOW_PAD * 2;
        let strips = Self::strip_layout(win_w, win_h);

        let pad = GLOW_PAD as f32;
        let fw = w as f32;
        let fh = h as f32;
        let (r, g, b) = accent.rgb();
        let corner = 9.5;
        let phase = self.aurora_phase;
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: pad,
                top: pad,
                right: pad + fw,
                bottom: pad + fh,
            },
            radiusX: corner,
            radiusY: corner,
        };

        for (i, &(ox, oy, sw, sh)) in strips.iter().enumerate() {
            self.strip_offsets[i] = (ox, oy);
            let needs_new = match &self.surfaces[i] {
                Some(s) => s.width != sw || s.height != sh,
                None => true,
            };
            if needs_new {
                self.surfaces[i] = LayeredSurface::new(sw, sh).ok();
            }
            let Some(surf) = self.surfaces[i].as_mut() else {
                continue;
            };
            surf.clear_transparent();
            if surf.bind(&self.rt).is_err() {
                continue;
            }

            unsafe {
                let rt = &self.rt;
                rt.BeginDraw();
                rt.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));
                // Translate global border coordinate space into this thin strip's local DIB
                rt.SetTransform(&Matrix3x2::translation(-(ox as f32), -(oy as f32)));

                // 1. Soft outer ambient halo
                if glow > 0.02 {
                    let (gr, gg, gb) = if aurora {
                        (
                            0.55 + 0.35 * phase.sin(),
                            0.45 + 0.35 * (phase + 2.1).sin(),
                            0.92,
                        )
                    } else {
                        (r, g, b)
                    };
                    if let Ok(glow_b) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: gr,
                            g: gg,
                            b: gb,
                            a: 0.34 * glow,
                        },
                        None,
                    ) {
                        rt.DrawRoundedRectangle(&rr, &glow_b, thickness + 3.8 * glow, None);
                    }
                }

                // 2. Crisp accent OR animated aurora gradient border
                if aurora {
                    let cx = pad + fw * 0.5;
                    let cy = pad + fh * 0.5;
                    let dx = fw * 0.5 * phase.cos();
                    let dy = fh * 0.5 * phase.sin();
                    let stops = [
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: D2D1_COLOR_F {
                                r: 0.25,
                                g: 0.85,
                                b: 1.0,
                                a: 0.96,
                            },
                        },
                        D2D1_GRADIENT_STOP {
                            position: 0.5,
                            color: D2D1_COLOR_F {
                                r: 0.72,
                                g: 0.42,
                                b: 1.0,
                                a: 0.96,
                            },
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: D2D1_COLOR_F {
                                r: 1.0,
                                g: 0.42,
                                b: 0.68,
                                a: 0.94,
                            },
                        },
                    ];
                    if let Ok(sc) = rt.CreateGradientStopCollection(
                        &stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    ) {
                        let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: D2D_POINT_2F {
                                x: cx - dx,
                                y: cy - dy,
                            },
                            endPoint: D2D_POINT_2F {
                                x: cx + dx,
                                y: cy + dy,
                            },
                        };
                        if let Ok(border_b) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                            rt.DrawRoundedRectangle(&rr, &border_b, thickness, None);
                        }
                    }
                } else {
                    let stops = [
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: D2D1_COLOR_F {
                                r: (r * 0.75 + 0.25).min(1.0),
                                g: (g * 0.75 + 0.25).min(1.0),
                                b: (b * 0.75 + 0.25).min(1.0),
                                a: 0.92,
                            },
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: D2D1_COLOR_F {
                                r,
                                g,
                                b,
                                a: 0.62,
                            },
                        },
                    ];
                    if let Ok(sc) = rt.CreateGradientStopCollection(
                        &stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    ) {
                        let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: D2D_POINT_2F { x: 0.0, y: pad },
                            endPoint: D2D_POINT_2F {
                                x: 0.0,
                                y: pad + fh,
                            },
                        };
                        if let Ok(border_b) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                            rt.DrawRoundedRectangle(&rr, &border_b, thickness, None);
                        }
                    }
                }

                rt.SetTransform(&Matrix3x2::identity());
                let _ = rt.EndDraw(None, None);
            }

            surf.present(self.hwnds[i], wx + ox, wy + oy);
        }
    }
}

fn get_class_name(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 128];
        let len = GetClassNameW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

unsafe extern "system" fn border_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
