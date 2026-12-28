use crate::core::config::{AccentColor, BackgroundStyle, RadialAction, RadialSliceConfig};
use crate::core::icons::IconCache;
use crate::core::layered::{trim_working_set, LayeredSurface};
use crate::ui::chrome::{draw_surface, SurfaceSpec};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_ROUNDED_RECT, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, KillTimer, LoadCursorW, PostMessageW,
    RegisterClassW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CREATESTRUCTW, GWLP_USERDATA, HWND_TOPMOST, IDC_HAND, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOW,
    WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

pub const WM_OPEN_RADIAL: u32 = WM_APP + 40;
pub const WM_RADIAL_CMD: u32 = WM_APP + 41;

const TIMER_RADIAL: usize = 1;
const WIN_SIZE: i32 = 296;
const OUTER_R: f32 = 122.0;
const INNER_R: f32 = 42.0;
const SLICE_COUNT: usize = 6;

pub struct RadialMenuWindow {
    pub hwnd: HWND,
    owner_hwnd: HWND,
    d2d_factory: ID2D1Factory,
    rt: ID2D1DCRenderTarget,
    label_fmt: IDWriteTextFormat,
    hub_fmt: IDWriteTextFormat,
    surface: Option<LayeredSurface>,

    visible: bool,
    pos_x: i32,
    pos_y: i32,
    hovered_slice: Option<usize>,
    slices: [RadialSliceConfig; SLICE_COUNT],
    icon_cache: IconCache,
    bitmap_cache: HashMap<String, ID2D1Bitmap>,
    accent: AccentColor,
    bg_style: BackgroundStyle,
    bg_style_end: Option<BackgroundStyle>,
    bg_opacity: f32,
    monitor_rect: RECT,
    cursor_local: Option<(f32, f32)>,

    pop_scale: f32,
    pop_vel: f32,
    anim_running: bool,
}

impl RadialMenuWindow {
    pub fn new(
        hinstance: HINSTANCE,
        owner_hwnd: HWND,
        d2d_factory: ID2D1Factory,
        rt: ID2D1DCRenderTarget,
        dwrite: &IDWriteFactory,
    ) -> windows::core::Result<Box<Self>> {
        let make_fmt = |size: f32| unsafe {
            let f = dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("it-IT"),
            )?;
            let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            Ok::<_, windows::core::Error>(f)
        };

        let label_fmt = make_fmt(11.0)?;
        let hub_fmt = make_fmt(11.5)?;

        let mut win = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            owner_hwnd,
            d2d_factory,
            rt,
            label_fmt,
            hub_fmt,
            surface: None,
            visible: false,
            pos_x: 0,
            pos_y: 0,
            hovered_slice: None,
            slices: [
                RadialSliceConfig::builtin(RadialAction::PlayPause),
                RadialSliceConfig::builtin(RadialAction::ControlCenter),
                RadialSliceConfig::builtin(RadialAction::Screenshot),
                RadialSliceConfig::builtin(RadialAction::Settings),
                RadialSliceConfig::builtin(RadialAction::Explorer),
                RadialSliceConfig::builtin(RadialAction::LockPc),
            ],
            icon_cache: IconCache::new(),
            bitmap_cache: HashMap::new(),
            accent: AccentColor::Ice,
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            bg_opacity: 0.90,
            monitor_rect: RECT::default(),
            cursor_local: None,
            pop_scale: 1.0,
            pop_vel: 0.0,
            anim_running: false,
        });

        unsafe {
            let class_name = w!("PillDockRadialMenuClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(radial_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *win as *mut RadialMenuWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class_name,
                w!("PillDock Radial"),
                WS_POPUP,
                0,
                0,
                WIN_SIZE,
                WIN_SIZE,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            win.hwnd = hwnd;
        }

        Ok(win)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_at(
        &mut self,
        cx: i32,
        cy: i32,
        slices: [RadialSliceConfig; SLICE_COUNT],
        accent: AccentColor,
        bg_style: BackgroundStyle,
        bg_style_end: Option<BackgroundStyle>,
        bg_opacity: f32,
        monitor_rect: RECT,
    ) {
        self.slices = slices;
        self.bitmap_cache.clear();
        self.accent = accent;
        self.bg_style = bg_style;
        self.bg_style_end = bg_style_end;
        self.bg_opacity = bg_opacity;
        self.monitor_rect = monitor_rect;
        self.hovered_slice = None;
        self.cursor_local = None;

        self.pos_x = (cx - WIN_SIZE / 2).clamp(monitor_rect.left + 8, monitor_rect.right - WIN_SIZE - 8);
        self.pos_y = (cy - WIN_SIZE / 2).clamp(monitor_rect.top + 8, monitor_rect.bottom - WIN_SIZE - 8);

        self.pop_scale = 0.56;
        self.pop_vel = 0.14;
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
        self.ensure_timer();
    }

    pub fn hide(&mut self) {
        self.stop_timer();
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.hovered_slice = None;
            self.surface = None;
            self.bitmap_cache.clear();
            self.bitmap_cache.shrink_to_fit();
            self.icon_cache.clear();
            trim_working_set();
        }
    }

    fn ensure_timer(&mut self) {
        if !self.anim_running {
            self.anim_running = true;
            unsafe {
                SetTimer(self.hwnd, TIMER_RADIAL, 16, None);
            }
        }
    }

    fn stop_timer(&mut self) {
        if self.anim_running {
            self.anim_running = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_RADIAL);
            }
        }
    }

    fn tick(&mut self) {
        let diff = 1.0 - self.pop_scale;
        if diff.abs() > 0.004 || self.pop_vel.abs() > 0.003 {
            self.pop_vel = (self.pop_vel + diff * 0.28) * 0.64;
            self.pop_scale = (self.pop_scale + self.pop_vel).clamp(0.4, 1.08);
            self.render();
        } else {
            self.pop_scale = 1.0;
            self.pop_vel = 0.0;
            self.stop_timer();
            self.render();
        }
    }

    fn hit_slice(&self, x: i32, y: i32) -> Option<usize> {
        let cx = WIN_SIZE as f32 * 0.5;
        let cy = WIN_SIZE as f32 * 0.5;
        let dx = x as f32 - cx;
        let dy = y as f32 - cy;
        let dist = (dx * dx + dy * dy).sqrt();
        if dist < INNER_R - 4.0 || dist > OUTER_R + 12.0 {
            return None;
        }
        // Shift angle so slice 0 is centered at 12 o'clock (-PI/2)
        let mut a = dy.atan2(dx) + PI * 0.5 + PI / SLICE_COUNT as f32;
        while a < 0.0 {
            a += TAU;
        }
        while a >= TAU {
            a -= TAU;
        }
        let idx = ((a / TAU) * SLICE_COUNT as f32).floor() as usize;
        Some(idx.min(SLICE_COUNT - 1))
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        self.cursor_local = Some((x as f32, y as f32));
        let hit = self.hit_slice(x, y);
        if hit != self.hovered_slice {
            self.hovered_slice = hit;
            self.render();
        }
    }

    fn on_left_up(&mut self, x: i32, y: i32) {
        let hit = self.hit_slice(x, y);
        self.hide();
        if let Some(idx) = hit {
            unsafe {
                let _ = PostMessageW(self.owner_hwnd, WM_RADIAL_CMD, WPARAM(idx), LPARAM(0));
            }
        }
    }

    fn render(&mut self) {
        if self.surface.is_none() {
            self.surface = LayeredSurface::new(WIN_SIZE, WIN_SIZE).ok();
        }
        let Some(surf) = self.surface.as_mut() else {
            return;
        };
        surf.clear_transparent();
        if surf.bind(&self.rt).is_err() {
            return;
        }

        let cx = WIN_SIZE as f32 * 0.5;
        let cy = WIN_SIZE as f32 * 0.5;
        let s = self.pop_scale;
        let outer_r = OUTER_R * s;
        let inner_r = INNER_R * s;

        let (ar, ag, ab) = self.accent.rgb();
        let (_c0, c1, c2, _b_top, _b_bot, _, _) =
            self.bg_style.resolved_gradient(self.bg_style_end, self.bg_opacity);
        let circle_rect = D2D_RECT_F {
            left: cx - outer_r,
            top: cy - outer_r,
            right: cx + outer_r,
            bottom: cy + outer_r,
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

            // 1 & 2. Main Glass Ring base circle (supports all 12 styles, 2-color gradients,
            //        Frosted and Liquid Glass refraction natively via shared chrome engine)
            draw_surface(
                rt,
                Some(&self.d2d_factory),
                &SurfaceSpec {
                    rect: circle_rect,
                    radius: outer_r,
                    screen_rect: RECT {
                        left: self.pos_x + circle_rect.left.round() as i32,
                        top: self.pos_y + circle_rect.top.round() as i32,
                        right: self.pos_x + circle_rect.right.round() as i32,
                        bottom: self.pos_y + circle_rect.bottom.round() as i32,
                    },
                    monitor_rect: self.monitor_rect,
                    bg_style: self.bg_style,
                    bg_style_end: self.bg_style_end,
                    opacity: self.bg_opacity,
                    accent_rgb: (ar, ag, ab),
                    cursor_local: self.cursor_local,
                    flush_top: false,
                    draw_shadow: true,
                },
                None,
            );

            // 3. Hovered Wedge Highlight (crisp annular sector!)
            if let Some(idx) = self.hovered_slice {
                let step = TAU / SLICE_COUNT as f32;
                let a0 = -PI * 0.5 + (idx as f32 - 0.5) * step + 0.025;
                let a1 = -PI * 0.5 + (idx as f32 + 0.5) * step - 0.025;
                if let Ok(geo) = self.d2d_factory.CreatePathGeometry() {
                    if let Ok(sink) = geo.Open() {
                        let p_out0 = D2D_POINT_2F {
                            x: cx + outer_r * a0.cos(),
                            y: cy + outer_r * a0.sin(),
                        };
                        let p_out1 = D2D_POINT_2F {
                            x: cx + outer_r * a1.cos(),
                            y: cy + outer_r * a1.sin(),
                        };
                        let p_in1 = D2D_POINT_2F {
                            x: cx + inner_r * a1.cos(),
                            y: cy + inner_r * a1.sin(),
                        };
                        let p_in0 = D2D_POINT_2F {
                            x: cx + inner_r * a0.cos(),
                            y: cy + inner_r * a0.sin(),
                        };
                        sink.BeginFigure(p_out0, D2D1_FIGURE_BEGIN_FILLED);
                        sink.AddArc(&D2D1_ARC_SEGMENT {
                            point: p_out1,
                            size: D2D_SIZE_F {
                                width: outer_r,
                                height: outer_r,
                            },
                            rotationAngle: 0.0,
                            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                            arcSize: D2D1_ARC_SIZE_SMALL,
                        });
                        sink.AddLine(p_in1);
                        sink.AddArc(&D2D1_ARC_SEGMENT {
                            point: p_in0,
                            size: D2D_SIZE_F {
                                width: inner_r,
                                height: inner_r,
                            },
                            rotationAngle: 0.0,
                            sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
                            arcSize: D2D1_ARC_SIZE_SMALL,
                        });
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        let _ = sink.Close();

                        if let Ok(hb) = rt.CreateSolidColorBrush(
                            &D2D1_COLOR_F {
                                r: ar,
                                g: ag,
                                b: ab,
                                a: 0.30,
                            },
                            None,
                        ) {
                            rt.FillGeometry(&geo, &hb, None);
                        }
                        if let Ok(sb) = rt.CreateSolidColorBrush(
                            &D2D1_COLOR_F {
                                r: ar,
                                g: ag,
                                b: ab,
                                a: 0.85,
                            },
                            None,
                        ) {
                            rt.DrawGeometry(&geo, &sb, 1.5, None);
                        }
                    }
                }
            }

            // 4. Subtle radial divider spokes (outer rim already drawn by draw_surface)
            if let Ok(div_b) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.11,
                },
                None,
            ) {
                let step = TAU / SLICE_COUNT as f32;
                for i in 0..SLICE_COUNT {
                    let a = -PI * 0.5 + (i as f32 - 0.5) * step;
                    rt.DrawLine(
                        D2D_POINT_2F {
                            x: cx + (inner_r + 2.0) * a.cos(),
                            y: cy + (inner_r + 2.0) * a.sin(),
                        },
                        D2D_POINT_2F {
                            x: cx + (outer_r - 2.0) * a.cos(),
                            y: cy + (outer_r - 2.0) * a.sin(),
                        },
                        &div_b,
                        1.0,
                        None,
                    );
                }
            }

            // 5. Slice Icons + compact labels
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
                    r: 0.78,
                    g: 0.82,
                    b: 0.88,
                    a: 0.86,
                },
                None,
            );
            let mid_r = (inner_r + outer_r) * 0.52;
            let step = TAU / SLICE_COUNT as f32;

            for i in 0..SLICE_COUNT {
                let slice_cfg = self.slices[i].clone();
                let a = -PI * 0.5 + (i as f32) * step;
                let ix = cx + mid_r * a.cos();
                let iy = cy + mid_r * a.sin() - 6.0 * s;
                let active = self.hovered_slice == Some(i);
                let brush_opt = if active { &white_b } else { &muted_b };

                let mut drew_custom_icon = false;
                if let Some(path) = &slice_cfg.custom_path {
                    let bmp_opt = if let Some(b) = self.bitmap_cache.get(path) {
                        Some(b.clone())
                    } else if let Some(icon) = self.icon_cache.get_or_load(path, path, None) {
                        let props = D2D1_BITMAP_PROPERTIES {
                            pixelFormat: D2D1_PIXEL_FORMAT {
                                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                            },
                            dpiX: 96.0,
                            dpiY: 96.0,
                        };
                        rt.CreateBitmap(
                            D2D_SIZE_U {
                                width: icon.width,
                                height: icon.height,
                            },
                            Some(icon.bgra.as_ptr() as *const std::ffi::c_void),
                            icon.width * 4,
                            &props,
                        )
                        .ok()
                        .map(|b| {
                            self.bitmap_cache.insert(path.clone(), b.clone());
                            b
                        })
                    } else {
                        None
                    };
                    if let Some(bmp) = bmp_opt {
                        let sz = 22.0 * s;
                        let dst = D2D_RECT_F {
                            left: ix - sz * 0.5,
                            top: iy - sz * 0.5,
                            right: ix + sz * 0.5,
                            bottom: iy + sz * 0.5,
                        };
                        rt.DrawBitmap(
                            &bmp,
                            Some(&dst),
                            if active { 1.0 } else { 0.88 },
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                        drew_custom_icon = true;
                    }
                }

                if let Ok(b) = brush_opt {
                    if !drew_custom_icon {
                        draw_slice_icon(&self.d2d_factory, rt, b, slice_cfg.action, ix, iy, s);
                    }
                    let short = slice_cfg.short_label();
                    let lw: Vec<u16> = OsStr::new(&short).encode_wide().collect();
                    rt.DrawText(
                        &lw,
                        &self.label_fmt,
                        &D2D_RECT_F {
                            left: ix - 34.0,
                            top: iy + 11.0 * s,
                            right: ix + 34.0,
                            bottom: iy + 26.0 * s,
                        },
                        b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            // 6. Center Hub (shows hovered action or `×` cancel, harmonized with chosen bg style)
            let hub_r = (c1[0] * 0.45 + c2[0] * 0.35).clamp(0.03, 0.22);
            let hub_g = (c1[1] * 0.45 + c2[1] * 0.35).clamp(0.03, 0.24);
            let hub_b = (c1[2] * 0.45 + c2[2] * 0.35).clamp(0.04, 0.28);
            if let Ok(hub_bg) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: hub_r,
                    g: hub_g,
                    b: hub_b,
                    a: (self.bg_opacity + 0.06).clamp(0.84, 0.96),
                },
                None,
            ) {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: inner_r,
                        radiusY: inner_r,
                    },
                    &hub_bg,
                );
            }
            if let Ok(hub_rim) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: if self.hovered_slice.is_some() { ar } else { 1.0 },
                    g: if self.hovered_slice.is_some() { ag } else { 1.0 },
                    b: if self.hovered_slice.is_some() { ab } else { 1.0 },
                    a: if self.hovered_slice.is_some() { 0.85 } else { 0.20 },
                },
                None,
            ) {
                rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: inner_r,
                        radiusY: inner_r,
                    },
                    &hub_rim,
                    1.3,
                    None,
                );
            }

            if let Some(idx) = self.hovered_slice {
                if let Ok(wb) = &white_b {
                    let lbl = self.slices[idx].display_label();
                    let lw: Vec<u16> = OsStr::new(&lbl).encode_wide().collect();
                    rt.DrawText(
                        &lw,
                        &self.hub_fmt,
                        &D2D_RECT_F {
                            left: cx - inner_r + 4.0,
                            top: cy - 14.0,
                            right: cx + inner_r - 4.0,
                            bottom: cy + 14.0,
                        },
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            } else if let Ok(mb) = &muted_b {
                let d = 5.5 * s;
                rt.DrawLine(
                    D2D_POINT_2F { x: cx - d, y: cy - d },
                    D2D_POINT_2F { x: cx + d, y: cy + d },
                    mb,
                    1.6,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: cx + d, y: cy - d },
                    D2D_POINT_2F { x: cx - d, y: cy + d },
                    mb,
                    1.6,
                    None,
                );
            }

            let _ = rt.EndDraw(None, None);
        }

        surf.present(self.hwnd, self.pos_x, self.pos_y);
    }
}

unsafe fn draw_slice_icon(
    factory: &ID2D1Factory,
    rt: &ID2D1DCRenderTarget,
    b: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
    action: RadialAction,
    cx: f32,
    cy: f32,
    s: f32,
) {
    match action {
        RadialAction::PlayPause => {
            if let Ok(geo) = factory.CreatePathGeometry() {
                if let Ok(sink) = geo.Open() {
                    sink.BeginFigure(
                        D2D_POINT_2F { x: cx - 7.0 * s, y: cy - 6.0 * s },
                        D2D1_FIGURE_BEGIN_FILLED,
                    );
                    sink.AddLine(D2D_POINT_2F { x: cx + 1.0 * s, y: cy });
                    sink.AddLine(D2D_POINT_2F { x: cx - 7.0 * s, y: cy + 6.0 * s });
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    rt.FillGeometry(&geo, b, None);
                }
            }
            rt.DrawLine(
                D2D_POINT_2F { x: cx + 4.0 * s, y: cy - 5.5 * s },
                D2D_POINT_2F { x: cx + 4.0 * s, y: cy + 5.5 * s },
                b,
                2.0,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: cx + 8.0 * s, y: cy - 5.5 * s },
                D2D_POINT_2F { x: cx + 8.0 * s, y: cy + 5.5 * s },
                b,
                2.0,
                None,
            );
        }
        RadialAction::NextTrack => {
            if let Ok(geo) = factory.CreatePathGeometry() {
                if let Ok(sink) = geo.Open() {
                    sink.BeginFigure(
                        D2D_POINT_2F { x: cx - 6.5 * s, y: cy - 5.5 * s },
                        D2D1_FIGURE_BEGIN_FILLED,
                    );
                    sink.AddLine(D2D_POINT_2F { x: cx + 2.5 * s, y: cy });
                    sink.AddLine(D2D_POINT_2F { x: cx - 6.5 * s, y: cy + 5.5 * s });
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    rt.FillGeometry(&geo, b, None);
                }
            }
            rt.DrawLine(
                D2D_POINT_2F { x: cx + 5.5 * s, y: cy - 5.5 * s },
                D2D_POINT_2F { x: cx + 5.5 * s, y: cy + 5.5 * s },
                b,
                2.0,
                None,
            );
        }
        RadialAction::PrevTrack => {
            if let Ok(geo) = factory.CreatePathGeometry() {
                if let Ok(sink) = geo.Open() {
                    sink.BeginFigure(
                        D2D_POINT_2F { x: cx + 6.5 * s, y: cy - 5.5 * s },
                        D2D1_FIGURE_BEGIN_FILLED,
                    );
                    sink.AddLine(D2D_POINT_2F { x: cx - 2.5 * s, y: cy });
                    sink.AddLine(D2D_POINT_2F { x: cx + 6.5 * s, y: cy + 5.5 * s });
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    rt.FillGeometry(&geo, b, None);
                }
            }
            rt.DrawLine(
                D2D_POINT_2F { x: cx - 5.5 * s, y: cy - 5.5 * s },
                D2D_POINT_2F { x: cx - 5.5 * s, y: cy + 5.5 * s },
                b,
                2.0,
                None,
            );
        }
        RadialAction::MuteAudio => {
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 7.5 * s,
                        top: cy - 3.5 * s,
                        right: cx - 1.5 * s,
                        bottom: cy + 3.5 * s,
                    },
                    radiusX: 1.0,
                    radiusY: 1.0,
                },
                b,
                1.6,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: cx + 1.5 * s, y: cy - 4.0 * s },
                D2D_POINT_2F { x: cx + 8.0 * s, y: cy + 4.0 * s },
                b,
                1.8,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: cx + 8.0 * s, y: cy - 4.0 * s },
                D2D_POINT_2F { x: cx + 1.5 * s, y: cy + 4.0 * s },
                b,
                1.8,
                None,
            );
        }
        RadialAction::ControlCenter => {
            rt.DrawLine(
                D2D_POINT_2F { x: cx - 8.5 * s, y: cy - 3.5 * s },
                D2D_POINT_2F { x: cx + 8.5 * s, y: cy - 3.5 * s },
                b,
                1.6,
                None,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx + 3.0 * s, y: cy - 3.5 * s },
                    radiusX: 2.8 * s,
                    radiusY: 2.8 * s,
                },
                b,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: cx - 8.5 * s, y: cy + 3.5 * s },
                D2D_POINT_2F { x: cx + 8.5 * s, y: cy + 3.5 * s },
                b,
                1.6,
                None,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx - 3.0 * s, y: cy + 3.5 * s },
                    radiusX: 2.8 * s,
                    radiusY: 2.8 * s,
                },
                b,
            );
        }
        RadialAction::Screenshot => {
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 8.5 * s,
                        top: cy - 6.5 * s,
                        right: cx + 8.5 * s,
                        bottom: cy + 6.5 * s,
                    },
                    radiusX: 2.5 * s,
                    radiusY: 2.5 * s,
                },
                b,
                1.6,
                None,
            );
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 3.0 * s,
                    radiusY: 3.0 * s,
                },
                b,
                1.5,
                None,
            );
        }
        RadialAction::Settings => {
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 6.5 * s,
                    radiusY: 6.5 * s,
                },
                b,
                1.8,
                None,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 2.4 * s,
                    radiusY: 2.4 * s,
                },
                b,
            );
        }
        RadialAction::Explorer => {
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 8.5 * s,
                        top: cy - 5.0 * s,
                        right: cx + 8.5 * s,
                        bottom: cy + 6.5 * s,
                    },
                    radiusX: 2.2 * s,
                    radiusY: 2.2 * s,
                },
                b,
                1.6,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: cx - 8.0 * s, y: cy - 5.0 * s },
                D2D_POINT_2F { x: cx - 2.0 * s, y: cy - 7.5 * s },
                b,
                1.6,
                None,
            );
        }
        RadialAction::Launcher => {
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx - 2.0 * s, y: cy - 2.0 * s },
                    radiusX: 5.2 * s,
                    radiusY: 5.2 * s,
                },
                b,
                1.7,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: cx + 2.0 * s, y: cy + 2.0 * s },
                D2D_POINT_2F { x: cx + 7.5 * s, y: cy + 7.5 * s },
                b,
                1.9,
                None,
            );
        }
        RadialAction::LockPc => {
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 6.5 * s,
                        top: cy - 1.0 * s,
                        right: cx + 6.5 * s,
                        bottom: cy + 7.0 * s,
                    },
                    radiusX: 2.2 * s,
                    radiusY: 2.2 * s,
                },
                b,
                1.6,
                None,
            );
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy - 3.5 * s },
                    radiusX: 4.0 * s,
                    radiusY: 3.5 * s,
                },
                b,
                1.6,
                None,
            );
        }
        RadialAction::ShowDesktop => {
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 8.5 * s,
                        top: cy - 6.0 * s,
                        right: cx + 8.5 * s,
                        bottom: cy + 5.0 * s,
                    },
                    radiusX: 2.0 * s,
                    radiusY: 2.0 * s,
                },
                b,
                1.6,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: cx - 4.0 * s, y: cy + 7.5 * s },
                D2D_POINT_2F { x: cx + 4.0 * s, y: cy + 7.5 * s },
                b,
                1.6,
                None,
            );
        }
        RadialAction::TaskManager => {
            rt.DrawLine(
                D2D_POINT_2F { x: cx - 8.5 * s, y: cy + 2.0 * s },
                D2D_POINT_2F { x: cx - 4.0 * s, y: cy + 2.0 * s },
                b,
                1.7,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: cx - 4.0 * s, y: cy + 2.0 * s },
                D2D_POINT_2F { x: cx - 1.0 * s, y: cy - 6.0 * s },
                b,
                1.7,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: cx - 1.0 * s, y: cy - 6.0 * s },
                D2D_POINT_2F { x: cx + 3.0 * s, y: cy + 5.5 * s },
                b,
                1.7,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: cx + 3.0 * s, y: cy + 5.5 * s },
                D2D_POINT_2F { x: cx + 8.5 * s, y: cy - 1.0 * s },
                b,
                1.7,
                None,
            );
        }
    }
}

unsafe extern "system" fn radial_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RadialMenuWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let win = &mut *ptr;

    match msg {
        WM_TIMER => {
            if wparam.0 == TIMER_RADIAL {
                win.tick();
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                win.hide();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            win.on_mouse_move(x, y);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            win.on_left_up(x, y);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            win.hide();
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 == 0x1B {
                // Escape
                win.hide();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
