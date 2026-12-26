//! Unified Direct2D Surface Material engine for PillDock.
//! Provides Classic, Frosted, and Liquid Glass (OS26 / Lucent-inspired) rendering with:
//! - Cached 240x135 wallpaper frosted-refraction backdrop (~129 KB total RAM, O(1) per frame)
//! - Adaptive luminance contrast protection (sharp text on both bright and dark wallpapers)
//! - Diagonal specular rim light, inner depth bevel, meniscus highlight, and optional cursor specular sheen.

use crate::core::config::{BackgroundStyle, SurfaceMode, SurfaceStyleCfg};
use crate::system::wallpaper_accent::get_current_wallpaper_path;
use std::cell::RefCell;
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::time::{Instant, SystemTime};
use windows::core::PCWSTR;
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1PathGeometry,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_PROPERTIES, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS_NONE,
    D2D1_LAYER_PARAMETERS, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

const BACKDROP_W: u32 = 240;
const BACKDROP_H: u32 = 135;

// Lock-free global surface configuration synced by DockApp on startup & settings change.
static SURFACE_MODE_ATOMIC: AtomicU8 = AtomicU8::new(0);
static SURFACE_REFRACTION_BITS: AtomicU32 = AtomicU32::new(0x3f2e_147b); // 0.68_f32
static SURFACE_CURSOR_SPECULAR: AtomicBool = AtomicBool::new(true);

pub fn set_global_surface_cfg(cfg: SurfaceStyleCfg) {
    let m = match cfg.mode {
        SurfaceMode::Classic => 0,
        SurfaceMode::Frosted => 1,
        SurfaceMode::LiquidGlass => 2,
    };
    SURFACE_MODE_ATOMIC.store(m, Ordering::Relaxed);
    SURFACE_REFRACTION_BITS.store(cfg.refraction.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    SURFACE_CURSOR_SPECULAR.store(cfg.cursor_specular, Ordering::Relaxed);
}

#[inline]
pub fn global_surface_cfg() -> SurfaceStyleCfg {
    let mode = match SURFACE_MODE_ATOMIC.load(Ordering::Relaxed) {
        1 => SurfaceMode::Frosted,
        2 => SurfaceMode::LiquidGlass,
        _ => SurfaceMode::Classic,
    };
    let refraction = f32::from_bits(SURFACE_REFRACTION_BITS.load(Ordering::Relaxed)).clamp(0.0, 1.0);
    let cursor_specular = SURFACE_CURSOR_SPECULAR.load(Ordering::Relaxed);
    SurfaceStyleCfg {
        mode,
        refraction,
        cursor_specular,
    }
}

/// Complete specification for drawing a PillDock panel, pill, or notch surface.
pub struct SurfaceSpec {
    pub rect: D2D_RECT_F,
    pub radius: f32,
    pub screen_rect: RECT,
    pub monitor_rect: RECT,
    pub bg_style: BackgroundStyle,
    pub bg_style_end: Option<BackgroundStyle>,
    pub opacity: f32,
    pub accent_rgb: (f32, f32, f32),
    pub cursor_local: Option<(f32, f32)>,
    pub flush_top: bool,
    pub draw_shadow: bool,
}

/// Thread-local cached blurred desktop wallpaper (129 KB total RAM, uploaded once to shared RT).
struct WallpaperBackdrop {
    last_check: Option<Instant>,
    last_path: String,
    last_mtime: Option<SystemTime>,
    pixels: Vec<u8>,
    bitmap: Option<ID2D1Bitmap>,
}

impl WallpaperBackdrop {
    fn new() -> Self {
        Self {
            last_check: None,
            last_path: String::new(),
            last_mtime: None,
            pixels: Vec::new(),
            bitmap: None,
        }
    }

    fn ensure_loaded(&mut self, rt: &ID2D1DCRenderTarget) {
        if let Some(t) = self.last_check {
            if t.elapsed().as_secs() < 5 && self.bitmap.is_some() {
                return;
            }
        }
        self.last_check = Some(Instant::now());

        let Some(path) = get_current_wallpaper_path() else {
            return;
        };
        let path_str = path.to_string_lossy().to_string();
        let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok();
        if self.bitmap.is_some() && path_str == self.last_path && mtime == self.last_mtime {
            return;
        }

        if let Some(mut bgra) = decode_wallpaper_small(&path, BACKDROP_W, BACKDROP_H) {
            box_blur_bgra(&mut bgra, BACKDROP_W as usize, BACKDROP_H as usize, 5);
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            if let Ok(bmp) = unsafe {
                rt.CreateBitmap(
                    D2D_SIZE_U {
                        width: BACKDROP_W,
                        height: BACKDROP_H,
                    },
                    Some(bgra.as_ptr() as *const std::ffi::c_void),
                    BACKDROP_W * 4,
                    &props,
                )
            } {
                self.pixels = bgra;
                self.bitmap = Some(bmp);
                self.last_path = path_str;
                self.last_mtime = mtime;
            }
        }
    }

    /// O(1) 5-point luminance estimate (0.0 = black, 1.0 = white) for the screen area behind a panel.
    fn sample_luminance(&self, screen_rect: RECT, monitor_rect: RECT) -> f32 {
        if self.pixels.len() < (BACKDROP_W * BACKDROP_H * 4) as usize {
            return 0.30;
        }
        let mw = (monitor_rect.right - monitor_rect.left).max(1) as f32;
        let mh = (monitor_rect.bottom - monitor_rect.top).max(1) as f32;
        let u0 = ((screen_rect.left - monitor_rect.left) as f32 / mw).clamp(0.0, 0.99);
        let u1 = ((screen_rect.right - monitor_rect.left) as f32 / mw).clamp(0.01, 1.0);
        let v0 = ((screen_rect.top - monitor_rect.top) as f32 / mh).clamp(0.0, 0.99);
        let v1 = ((screen_rect.bottom - monitor_rect.top) as f32 / mh).clamp(0.01, 1.0);
        let um = (u0 + u1) * 0.5;
        let vm = (v0 + v1) * 0.5;

        let samples = [(um, vm), (u0, v0), (u1, v0), (u0, v1), (u1, v1)];
        let mut acc = 0.0_f32;
        for (u, v) in samples {
            let px = ((u * (BACKDROP_W - 1) as f32).round() as usize).min(BACKDROP_W as usize - 1);
            let py = ((v * (BACKDROP_H - 1) as f32).round() as usize).min(BACKDROP_H as usize - 1);
            let idx = (py * BACKDROP_W as usize + px) * 4;
            let b = self.pixels[idx] as f32 / 255.0;
            let g = self.pixels[idx + 1] as f32 / 255.0;
            let r = self.pixels[idx + 2] as f32 / 255.0;
            acc += 0.299 * r + 0.587 * g + 0.114 * b;
        }
        acc / 5.0
    }
}

thread_local! {
    static BACKDROP: RefCell<WallpaperBackdrop> = RefCell::new(WallpaperBackdrop::new());
}

/// Invalidates the cached wallpaper backdrop (e.g. when the user refreshes wallpaper accent).
pub fn invalidate_wallpaper_backdrop() {
    BACKDROP.with(|cell| {
        let mut b = cell.borrow_mut();
        b.last_check = None;
        b.bitmap = None;
    });
}

/// Draws a unified PillDock surface (Classic / Frosted / LiquidGlass) using the global `SurfaceStyleCfg`.
/// Supports standard rounded rectangles, flush-top notches (`flush_top = true`), and custom fluid geometries.
pub unsafe fn draw_surface(
    rt: &ID2D1DCRenderTarget,
    factory: Option<&ID2D1Factory>,
    spec: &SurfaceSpec,
    custom_geo: Option<&ID2D1PathGeometry>,
) {
    let cfg = global_surface_cfg();
    let rect = spec.rect;
    let pw = (rect.right - rect.left).max(1.0);
    let ph = (rect.bottom - rect.top).max(1.0);
    let rad = spec.radius;

    let shape_rect = if spec.flush_top {
        D2D_RECT_F {
            left: rect.left,
            top: rect.top - rad,
            right: rect.right,
            bottom: rect.bottom,
        }
    } else {
        rect
    };
    let rr = D2D1_ROUNDED_RECT {
        rect: shape_rect,
        radiusX: rad,
        radiusY: rad,
    };

    // 1. Soft multi-layer outer shadow
    if spec.draw_shadow {
        let shadows: [(f32, f32, f32); 3] = match cfg.mode {
            SurfaceMode::LiquidGlass => [(6.5, 4.5, 0.12), (3.2, 2.4, 0.18), (1.2, 1.0, 0.22)],
            _ => [(5.5, 4.0, 0.14), (2.6, 2.0, 0.22), (1.0, 1.0, 0.26)],
        };
        for (spread, y_off, alpha) in shadows {
            if let Ok(sh) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: alpha,
                },
                None,
            ) {
                if let Some(geo) = custom_geo {
                    rt.FillGeometry(geo, &sh, None);
                } else {
                    let sh_rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: shape_rect.left - spread,
                            top: if spec.flush_top {
                                shape_rect.top
                            } else {
                                shape_rect.top - spread + y_off
                            },
                            right: shape_rect.right + spread,
                            bottom: shape_rect.bottom + spread * 0.55 + y_off,
                        },
                        radiusX: rad + spread * 0.45,
                        radiusY: rad + spread * 0.45,
                    };
                    rt.FillRoundedRectangle(&sh_rr, &sh);
                }
            }
        }
    }

    // 2. Liquid Glass optical wallpaper refraction layer (O(1) cached blurred slice)
    let mut bg_luma = 0.25_f32;
    if cfg.mode == SurfaceMode::LiquidGlass {
        BACKDROP.with(|cell| {
            let mut bd = cell.borrow_mut();
            bd.ensure_loaded(rt);
            bg_luma = bd.sample_luminance(spec.screen_rect, spec.monitor_rect);

            if let Some(bmp) = &bd.bitmap {
                let src = compute_refracted_src_rect(
                    spec.screen_rect,
                    spec.monitor_rect,
                    cfg.refraction,
                );
                let owned_fac = if factory.is_none() && custom_geo.is_none() {
                    rt.GetFactory().ok()
                } else {
                    None
                };
                let fac = factory.or(owned_fac.as_ref());
                let clip_geo = if let Some(cg) = custom_geo {
                    Some(cg.clone().into())
                } else {
                    fac.and_then(|f| f.CreateRoundedRectangleGeometry(&rr).ok())
                        .map(|g| g.into())
                };
                if let (Some(geo), Ok(layer)) = (clip_geo, rt.CreateLayer(None)) {
                    let lp = D2D1_LAYER_PARAMETERS {
                        contentBounds: rect,
                        geometricMask: std::mem::ManuallyDrop::new(Some(geo)),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: Matrix3x2::identity(),
                        opacity: (0.86 + 0.14 * cfg.refraction).clamp(0.75, 1.0),
                        opacityBrush: std::mem::ManuallyDrop::new(None),
                        layerOptions: D2D1_LAYER_OPTIONS_NONE,
                    };
                    rt.PushLayer(&lp, &layer);
                    rt.DrawBitmap(
                        bmp,
                        Some(&rect),
                        1.0,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        Some(&src),
                    );
                    rt.PopLayer();
                    let _ = std::mem::ManuallyDrop::into_inner(lp.geometricMask);
                }
            }
        });
    }

    // 3. Base gradient fill (adapted per SurfaceMode, Classic stays 100% faithful)
    let effective_opacity = match cfg.mode {
        SurfaceMode::Classic => spec.opacity,
        SurfaceMode::Frosted => spec.opacity.clamp(0.76, 0.90),
        SurfaceMode::LiquidGlass => {
            // Balance translucent glass refraction with guaranteed text legibility
            let luma_guard = ((bg_luma - 0.36).max(0.0) * 0.44).clamp(0.0, 0.26);
            (spec.opacity * (0.58 - 0.16 * cfg.refraction) + luma_guard).clamp(0.32, 0.78)
        }
    };
    let (c_top, c_mid, c_bot, b_top, b_bot, style_sheen, is_horiz) = spec
        .bg_style
        .resolved_gradient(spec.bg_style_end, effective_opacity);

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
                startPoint: D2D_POINT_2F {
                    x: rect.left,
                    y: rect.top,
                },
                endPoint: D2D_POINT_2F {
                    x: rect.right,
                    y: rect.top,
                },
            }
        } else {
            D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F {
                    x: rect.left,
                    y: rect.top,
                },
                endPoint: D2D_POINT_2F {
                    x: rect.left,
                    y: rect.bottom,
                },
            }
        };
        if let Ok(bg) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
            fill_shape(rt, custom_geo, &rr, &bg);
        }
    }

    // 4. Mode-specific optical layers
    match cfg.mode {
        SurfaceMode::Classic => {
            if style_sheen {
                draw_top_meniscus(rt, custom_geo, &rr, rect, 0.14);
            }
            draw_vertical_border(rt, custom_geo, &rr, rect, b_top, b_bot, 1.0);
        }
        SurfaceMode::Frosted => {
            // Subtle satin diffusion + clean crisp inner/outer rim
            draw_top_meniscus(rt, custom_geo, &rr, rect, 0.10);
            draw_vertical_border(
                rt,
                custom_geo,
                &rr,
                rect,
                [0.92, 0.95, 1.0, 0.24],
                [0.75, 0.80, 0.88, 0.12],
                1.0,
            );
        }
        SurfaceMode::LiquidGlass => {
            let r = cfg.refraction;
            let (ar, ag, ab) = spec.accent_rgb;

            // 4a. Subtle dynamic accent tint wash (cohesive with wallpaper/theme accent)
            if r > 0.05 {
                let tint_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F {
                            r: ar,
                            g: ag,
                            b: ab,
                            a: 0.09 * r,
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.65,
                        color: D2D1_COLOR_F {
                            r: ar,
                            g: ag,
                            b: ab,
                            a: 0.02 * r,
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 0.04 * r,
                        },
                    },
                ];
                if let Ok(sc) = rt.CreateGradientStopCollection(
                    &tint_stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) {
                    let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F {
                            x: rect.left,
                            y: rect.top,
                        },
                        endPoint: D2D_POINT_2F {
                            x: rect.right,
                            y: rect.bottom,
                        },
                    };
                    if let Ok(tb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                        fill_shape(rt, custom_geo, &rr, &tb);
                    }
                }
            }

            // 4b. Top meniscus light catch
            draw_top_meniscus(rt, custom_geo, &rr, rect, 0.22 * r);

            // 4c. Optional cursor-reactive specular reflection (zero extra timers)
            if cfg.cursor_specular && r > 0.05 {
                if let Some((cx, cy)) = spec.cursor_local {
                    let rx = (pw * 0.42).clamp(72.0, 165.0);
                    let ry = (ph * 0.95).clamp(44.0, 120.0);
                    let spec_stops = [
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: D2D1_COLOR_F {
                                r: 0.85 + 0.15 * ar,
                                g: 0.88 + 0.12 * ag,
                                b: 0.92 + 0.08 * ab,
                                a: 0.17 * r,
                            },
                        },
                        D2D1_GRADIENT_STOP {
                            position: 0.55,
                            color: D2D1_COLOR_F {
                                r: 1.0,
                                g: 1.0,
                                b: 1.0,
                                a: 0.04 * r,
                            },
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: D2D1_COLOR_F {
                                r: 1.0,
                                g: 1.0,
                                b: 1.0,
                                a: 0.0,
                            },
                        },
                    ];
                    if let Ok(sc) = rt.CreateGradientStopCollection(
                        &spec_stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    ) {
                        let rp = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                            center: D2D_POINT_2F { x: cx, y: cy },
                            gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                            radiusX: rx,
                            radiusY: ry,
                        };
                        if let Ok(rb) = rt.CreateRadialGradientBrush(&rp, None, &sc) {
                            fill_shape(rt, custom_geo, &rr, &rb);
                        }
                    }
                }
            }

            // 4d. Inner depth bevel (inset 1.25px for physical glass thickness)
            if custom_geo.is_none() && pw > 16.0 && ph > 16.0 {
                let inner_rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: shape_rect.left + 1.25,
                        top: shape_rect.top + 1.25,
                        right: shape_rect.right - 1.25,
                        bottom: shape_rect.bottom - 1.25,
                    },
                    radiusX: (rad - 1.25).max(1.0),
                    radiusY: (rad - 1.25).max(1.0),
                };
                let bevel_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 0.14 * r,
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.5,
                        color: D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 0.0,
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: D2D1_COLOR_F {
                            r: 0.0,
                            g: 0.0,
                            b: 0.0,
                            a: 0.18 * r,
                        },
                    },
                ];
                if let Ok(sc) = rt.CreateGradientStopCollection(
                    &bevel_stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) {
                    let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F {
                            x: rect.left,
                            y: rect.top,
                        },
                        endPoint: D2D_POINT_2F {
                            x: rect.right,
                            y: rect.bottom,
                        },
                    };
                    if let Ok(bb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                        rt.DrawRoundedRectangle(&inner_rr, &bb, 1.0, None);
                    }
                }
            }

            // 4e. Realistic diagonal Specular Rim Light (top-left bright catch -> mid subtle -> bottom-right secondary)
            let rim_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: (0.24 + 0.40 * r).min(0.68),
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 0.34,
                    color: D2D1_COLOR_F {
                        r: 0.92,
                        g: 0.95,
                        b: 1.0,
                        a: 0.11 + 0.06 * r,
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 0.72,
                    color: D2D1_COLOR_F {
                        r: 0.85,
                        g: 0.90,
                        b: 0.98,
                        a: 0.08 + 0.05 * r,
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: 0.72 + 0.28 * ar,
                        g: 0.76 + 0.24 * ag,
                        b: 0.84 + 0.16 * ab,
                        a: (0.14 + 0.22 * r).min(0.40),
                    },
                },
            ];
            if let Ok(sc) = rt.CreateGradientStopCollection(
                &rim_stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F {
                        x: rect.left,
                        y: rect.top,
                    },
                    endPoint: D2D_POINT_2F {
                        x: rect.right,
                        y: rect.bottom,
                    },
                };
                if let Ok(rb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                    if let Some(geo) = custom_geo {
                        rt.DrawGeometry(geo, &rb, 1.15, None);
                    } else {
                        rt.DrawRoundedRectangle(&rr, &rb, 1.15, None);
                    }
                }
            }
        }
    }
}

unsafe fn fill_shape<B: windows::core::Param<windows::Win32::Graphics::Direct2D::ID2D1Brush>>(
    rt: &ID2D1DCRenderTarget,
    custom_geo: Option<&ID2D1PathGeometry>,
    rr: &D2D1_ROUNDED_RECT,
    brush: B,
) {
    if let Some(geo) = custom_geo {
        rt.FillGeometry(geo, brush, None);
    } else {
        rt.FillRoundedRectangle(rr, brush);
    }
}

unsafe fn draw_top_meniscus(
    rt: &ID2D1DCRenderTarget,
    custom_geo: Option<&ID2D1PathGeometry>,
    rr: &D2D1_ROUNDED_RECT,
    rect: D2D_RECT_F,
    peak_alpha: f32,
) {
    if peak_alpha <= 0.005 {
        return;
    }
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: peak_alpha,
            },
        },
        D2D1_GRADIENT_STOP {
            position: 0.36,
            color: D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: peak_alpha * 0.16,
            },
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 0.0,
            },
        },
    ];
    if let Ok(sc) =
        rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
    {
        let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F {
                x: rect.left,
                y: rect.top,
            },
            endPoint: D2D_POINT_2F {
                x: rect.left,
                y: rect.bottom,
            },
        };
        if let Ok(br) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
            fill_shape(rt, custom_geo, rr, &br);
        }
    }
}

unsafe fn draw_vertical_border(
    rt: &ID2D1DCRenderTarget,
    custom_geo: Option<&ID2D1PathGeometry>,
    rr: &D2D1_ROUNDED_RECT,
    rect: D2D_RECT_F,
    top_c: [f32; 4],
    bot_c: [f32; 4],
    width: f32,
) {
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: D2D1_COLOR_F {
                r: top_c[0],
                g: top_c[1],
                b: top_c[2],
                a: top_c[3],
            },
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: D2D1_COLOR_F {
                r: bot_c[0],
                g: bot_c[1],
                b: bot_c[2],
                a: bot_c[3],
            },
        },
    ];
    if let Ok(sc) =
        rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
    {
        let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F {
                x: rect.left,
                y: rect.top,
            },
            endPoint: D2D_POINT_2F {
                x: rect.left,
                y: rect.bottom,
            },
        };
        if let Ok(br) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
            if let Some(geo) = custom_geo {
                rt.DrawGeometry(geo, &br, width, None);
            } else {
                rt.DrawRoundedRectangle(rr, &br, width, None);
            }
        }
    }
}

fn compute_refracted_src_rect(screen_rect: RECT, monitor_rect: RECT, refraction: f32) -> D2D_RECT_F {
    let mw = (monitor_rect.right - monitor_rect.left).max(1) as f32;
    let mh = (monitor_rect.bottom - monitor_rect.top).max(1) as f32;
    let bw = BACKDROP_W as f32;
    let bh = BACKDROP_H as f32;

    let mut l = ((screen_rect.left - monitor_rect.left) as f32 / mw) * bw;
    let mut t = ((screen_rect.top - monitor_rect.top) as f32 / mh) * bh;
    let mut r = ((screen_rect.right - monitor_rect.left) as f32 / mw) * bw;
    let mut b = ((screen_rect.bottom - monitor_rect.top) as f32 / mh) * bh;

    // Subtle lens magnification (insets source rectangle by up to 6% around center)
    let zoom = 1.0 + 0.06 * refraction.clamp(0.0, 1.0);
    let cx = (l + r) * 0.5;
    let cy = (t + b) * 0.5;
    let hw = ((r - l) * 0.5 / zoom).max(1.0);
    let hh = ((b - t) * 0.5 / zoom).max(1.0);
    l = (cx - hw).clamp(0.0, bw - 2.0);
    r = (cx + hw).clamp(l + 1.0, bw);
    t = (cy - hh).clamp(0.0, bh - 2.0);
    b = (cy + hh).clamp(t + 1.0, bh);

    D2D_RECT_F {
        left: l,
        top: t,
        right: r,
        bottom: b,
    }
}

fn decode_wallpaper_small(path: &std::path::Path, target_w: u32, target_h: u32) -> Option<Vec<u8>> {
    use std::os::windows::ffi::OsStrExt;
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);

    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                windows::Win32::Foundation::GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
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
        let mut buf = vec![0u8; (stride * target_h) as usize];
        converter.CopyPixels(std::ptr::null(), stride, &mut buf).ok()?;
        Some(buf)
    }
}

/// Fast separable O(W * H) 3-pass box blur (approximates Gaussian blur cleanly with zero per-pixel loops).
pub fn box_blur_bgra(buf: &mut [u8], w: usize, h: usize, radius: usize) {
    if w == 0 || h == 0 || radius == 0 || buf.len() < w * h * 4 {
        return;
    }
    let mut tmp = vec![0u8; w * h * 4];
    let diam = (radius * 2 + 1) as u32;

    for _pass in 0..3 {
        // Horizontal pass: buf -> tmp
        for y in 0..h {
            let row = y * w * 4;
            let mut sum = [0u32; 4];
            for dx in -(radius as isize)..=(radius as isize) {
                let sx = dx.clamp(0, (w - 1) as isize) as usize;
                let idx = row + sx * 4;
                for c in 0..4 {
                    sum[c] += buf[idx + c] as u32;
                }
            }
            for x in 0..w {
                let dst = row + x * 4;
                for c in 0..4 {
                    tmp[dst + c] = (sum[c] / diam) as u8;
                }
                let old_x = (x as isize - radius as isize).clamp(0, (w - 1) as isize) as usize;
                let new_x = (x as isize + radius as isize + 1).clamp(0, (w - 1) as isize) as usize;
                let old_idx = row + old_x * 4;
                let new_idx = row + new_x * 4;
                for c in 0..4 {
                    sum[c] = sum[c] + buf[new_idx + c] as u32 - buf[old_idx + c] as u32;
                }
            }
        }

        // Vertical pass: tmp -> buf
        for x in 0..w {
            let mut sum = [0u32; 4];
            for dy in -(radius as isize)..=(radius as isize) {
                let sy = dy.clamp(0, (h - 1) as isize) as usize;
                let idx = (sy * w + x) * 4;
                for c in 0..4 {
                    sum[c] += tmp[idx + c] as u32;
                }
            }
            for y in 0..h {
                let dst = (y * w + x) * 4;
                for c in 0..4 {
                    buf[dst + c] = (sum[c] / diam) as u8;
                }
                let old_y = (y as isize - radius as isize).clamp(0, (h - 1) as isize) as usize;
                let new_y = (y as isize + radius as isize + 1).clamp(0, (h - 1) as isize) as usize;
                let old_idx = (old_y * w + x) * 4;
                let new_idx = (new_y * w + x) * 4;
                for c in 0..4 {
                    sum[c] = sum[c] + tmp[new_idx + c] as u32 - tmp[old_idx + c] as u32;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_blur_preserves_uniform_color_and_softens_edge() {
        let mut uniform = vec![120u8; 16 * 16 * 4];
        box_blur_bgra(&mut uniform, 16, 16, 2);
        assert!(uniform.iter().all(|&v| v == 120));

        let mut split = vec![0u8; 16 * 16 * 4];
        for y in 0..16 {
            for x in 8..16 {
                let i = (y * 16 + x) * 4;
                split[i..i + 4].copy_from_slice(&[200, 200, 200, 255]);
            }
        }
        box_blur_bgra(&mut split, 16, 16, 2);
        let mid_val = split[(8 * 16 + 8) * 4];
        assert!(mid_val > 20 && mid_val < 190);
    }

    #[test]
    fn refracted_src_rect_stays_within_backdrop_bounds() {
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let scr = RECT { left: 700, top: 1010, right: 1220, bottom: 1068 };
        let r = compute_refracted_src_rect(scr, mon, 0.8);
        assert!(r.left >= 0.0 && r.right <= BACKDROP_W as f32 && r.right > r.left);
        assert!(r.top >= 0.0 && r.bottom <= BACKDROP_H as f32 && r.bottom > r.top);
    }
}
