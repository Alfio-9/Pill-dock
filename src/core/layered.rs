use std::f32::consts::PI;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_PIXEL_FORMAT, D2D_POINT_2F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DCRenderTarget, ID2D1Factory, ID2D1PathGeometry, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP,
    HDC, HGDIOBJ,
};
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

/// Creates a SINGLE shared Direct2D DC render target reused by all layered windows
/// (dock, tooltip, music card, launcher) to avoid allocating multiple Direct2D devices.
pub fn create_shared_dc_rt(d2d_factory: &ID2D1Factory) -> windows::core::Result<ID2D1DCRenderTarget> {
    let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    unsafe {
        let rt = d2d_factory.CreateDCRenderTarget(&rt_props)?;
        rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        Ok(rt)
    }
}

/// Asks Windows to trim transient Shell/WinRT/COM pages from the process working set.
pub fn trim_working_set() {
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Builds a smooth closed organic Ferrofluid contour around a rounded rectangle/pill.
pub unsafe fn build_fluid_pill_geometry(
    factory: &ID2D1Factory,
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    corner_r: f32,
    scale: f32,
    energy: f32,
    phase: f32,
) -> Option<ID2D1PathGeometry> {
    let cx = ox + w * 0.5;
    let cy = oy + h * 0.5;
    let hw = (w * 0.5 * scale).max(4.0);
    let hh = (h * 0.5 * scale).max(4.0);
    let r = (corner_r * scale).min(hw).min(hh);

    let n = 36usize;
    let mut pts = Vec::with_capacity(n);
    let amp = energy.clamp(0.0, 1.2) * 7.0;

    for i in 0..n {
        let angle = (i as f32 / n as f32) * 2.0 * PI;
        let ca = angle.cos();
        let sa = angle.sin();

        let tx = if ca.abs() > 1e-5 { hw / ca.abs() } else { f32::MAX };
        let ty = if sa.abs() > 1e-5 { hh / sa.abs() } else { f32::MAX };
        let t = tx.min(ty);
        let mut x = ca * t;
        let mut y = sa * t;
        let ix = hw - r;
        let iy = hh - r;
        if x.abs() > ix && y.abs() > iy {
            let rcx = x.signum() * ix;
            let rcy = y.signum() * iy;
            let b = -(ca * rcx + sa * rcy);
            let c = rcx * rcx + rcy * rcy - r * r;
            let tc = -b + (b * b - c).max(0.0).sqrt();
            x = ca * tc;
            y = sa * tc;
        }

        let wave = (angle * 5.0 + phase).sin() * 0.55
            + (angle * 8.0 - phase * 1.3).sin() * 0.30
            + (angle * 3.0 + phase * 0.8).cos() * 0.15;
        let radial = wave * amp;
        pts.push(D2D_POINT_2F {
            x: cx + x + ca * radial,
            y: cy + y + sa * radial,
        });
    }

    let geo = factory.CreatePathGeometry().ok()?;
    let sink = geo.Open().ok()?;
    sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
    let tension = 1.0 / 6.0;
    for i in 0..n {
        let p0 = pts[(i + n - 1) % n];
        let p1 = pts[i];
        let p2 = pts[(i + 1) % n];
        let p3 = pts[(i + 2) % n];
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: D2D_POINT_2F {
                x: p1.x + (p2.x - p0.x) * tension,
                y: p1.y + (p2.y - p0.y) * tension,
            },
            point2: D2D_POINT_2F {
                x: p2.x - (p3.x - p1.x) * tension,
                y: p2.y - (p3.y - p1.y) * tension,
            },
            point3: p2,
        });
    }
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    let _ = sink.Close();
    Some(geo)
}

/// Lightweight offscreen 32-bit premultiplied BGRA DIB surface (no per-window Direct2D device!).
pub struct LayeredSurface {
    hdc: HDC,
    hbmp: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut u8,
    pub width: i32,
    pub height: i32,
}

impl LayeredSurface {
    pub fn new(width: i32, height: i32) -> windows::core::Result<Self> {
        let w = width.max(1);
        let h = height.max(1);
        unsafe {
            let hdc = CreateCompatibleDC(None);
            if hdc.is_invalid() {
                return Err(windows::core::Error::from_win32());
            }
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
            let hbmp = match CreateDIBSection(hdc, &bi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) {
                Ok(bmp) => bmp,
                Err(e) => {
                    let _ = DeleteDC(hdc);
                    return Err(e);
                }
            };
            let old_obj = SelectObject(hdc, HGDIOBJ(hbmp.0));

            Ok(Self {
                hdc,
                hbmp,
                old_obj,
                bits: bits_ptr as *mut u8,
                width: w,
                height: h,
            })
        }
    }

    pub fn clear_transparent(&mut self) {
        if !self.bits.is_null() {
            let byte_len = (self.width as usize)
                .saturating_mul(self.height as usize)
                .saturating_mul(4);
            unsafe {
                std::ptr::write_bytes(self.bits, 0, byte_len);
            }
        }
    }

    /// Fast O(W*H) memcpy from a pre-rendered static backdrop surface of identical size.
    pub fn copy_from(&mut self, src: &LayeredSurface) -> bool {
        if self.width != src.width
            || self.height != src.height
            || self.bits.is_null()
            || src.bits.is_null()
        {
            return false;
        }
        let byte_len = (self.width as usize)
            .saturating_mul(self.height as usize)
            .saturating_mul(4);
        unsafe {
            std::ptr::copy_nonoverlapping(src.bits, self.bits, byte_len);
        }
        true
    }

    pub fn bind(&self, rt: &ID2D1DCRenderTarget) -> windows::core::Result<()> {
        let rc = RECT {
            left: 0,
            top: 0,
            right: self.width,
            bottom: self.height,
        };
        unsafe { rt.BindDC(self.hdc, &rc) }
    }

    pub fn present(&self, hwnd: HWND, x: i32, y: i32) {
        let pt_dst = POINT { x, y };
        let size = SIZE {
            cx: self.width,
            cy: self.height,
        };
        let pt_src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            let _ = UpdateLayeredWindow(
                hwnd,
                None,
                Some(&pt_dst),
                Some(&size),
                self.hdc,
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.hdc.is_invalid() {
                let _ = SelectObject(self.hdc, self.old_obj);
                let _ = DeleteDC(self.hdc);
            }
            if !self.hbmp.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.hbmp.0));
            }
        }
    }
}
