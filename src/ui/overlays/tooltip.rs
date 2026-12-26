use crate::core::layered::LayeredSurface;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DCRenderTarget, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, RegisterClassW, SetWindowPos, ShowWindow, HWND_TOPMOST,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const PAD: i32 = 6;

pub struct TooltipWindow {
    pub hwnd: HWND,
    rt: ID2D1DCRenderTarget,
    dwrite_factory: IDWriteFactory,
    text_format: IDWriteTextFormat,
    surface: Option<LayeredSurface>,
    current_text: String,
    visible: bool,
    width: i32,
    height: i32,
    pos_x: i32,
    pos_y: i32,
}

impl TooltipWindow {
    pub fn new(
        hinstance: HINSTANCE,
        rt: ID2D1DCRenderTarget,
        dwrite_factory: IDWriteFactory,
    ) -> windows::core::Result<Self> {
        unsafe {
            let class_name = w!("PillDockTooltipClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(tooltip_wnd_proc),
                hInstance: hinstance,
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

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
                100,
                40,
                None,
                None,
                hinstance,
                None,
            )?;

            let text_format = dwrite_factory.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.0,
                w!("it-IT"),
            )?;
            let _ = text_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = text_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);

            Ok(Self {
                hwnd,
                rt,
                dwrite_factory,
                text_format,
                surface: None,
                current_text: String::new(),
                visible: false,
                width: 100,
                height: 40,
                pos_x: 0,
                pos_y: 0,
            })
        }
    }

    pub fn show(&mut self, text: &str, anchor_x: i32, anchor_top_y: i32) {
        if text.is_empty() {
            self.hide();
            return;
        }

        let wide: Vec<u16> = OsStr::new(text).encode_wide().collect();
        let measured_w = unsafe {
            if let Ok(layout) = self
                .dwrite_factory
                .CreateTextLayout(&wide, &self.text_format, 320.0, 28.0)
            {
                let mut metrics = Default::default();
                if layout.GetMetrics(&mut metrics).is_ok() {
                    metrics.widthIncludingTrailingWhitespace.ceil() as i32
                } else {
                    (text.len() as i32) * 7
                }
            } else {
                (text.len() as i32) * 7
            }
        };

        let pill_w = (measured_w + 24).clamp(54, 280);
        let pill_h = 28;
        let win_w = pill_w + PAD * 2;
        let win_h = pill_h + PAD * 2;
        let x = anchor_x - win_w / 2;
        let y = anchor_top_y - pill_h - 8 - PAD;

        self.width = win_w;
        self.height = win_h;
        self.pos_x = x;
        self.pos_y = y;
        self.current_text = text.to_string();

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
    }

    pub fn hide(&mut self) {
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.current_text.clear();
            self.surface = None;
        }
    }

    fn render(&mut self) {
        let needs_new = match &self.surface {
            Some(s) => s.width != self.width || s.height != self.height,
            None => true,
        };
        if needs_new {
            self.surface = LayeredSurface::new(self.width, self.height).ok();
        }
        let Some(surf) = self.surface.as_mut() else {
            return;
        };

        surf.clear_transparent();
        if surf.bind(&self.rt).is_err() {
            return;
        }

        let pad = PAD as f32;
        let pw = (self.width - PAD * 2) as f32;
        let ph = (self.height - PAD * 2) as f32;

        unsafe {
            let rt = &self.rt;
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            // Soft outer shadow
            if let Ok(sh_brush) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.35,
                },
                None,
            ) {
                let sh = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: pad - 1.5,
                        top: pad + 1.5,
                        right: pad + pw + 1.5,
                        bottom: pad + ph + 3.0,
                    },
                    radiusX: (ph + 3.0) * 0.5,
                    radiusY: (ph + 3.0) * 0.5,
                };
                rt.FillRoundedRectangle(&sh, &sh_brush);
            }

            let pill = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: pad + 0.5,
                    top: pad + 0.5,
                    right: pad + pw - 0.5,
                    bottom: pad + ph - 0.5,
                },
                radiusX: ph * 0.5,
                radiusY: ph * 0.5,
            };

            if let Ok(b) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.075,
                    g: 0.082,
                    b: 0.098,
                    a: 0.92,
                },
                None,
            ) {
                rt.FillRoundedRectangle(&pill, &b);
            }
            if let Ok(b) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.16,
                },
                None,
            ) {
                rt.DrawRoundedRectangle(&pill, &b, 1.0, None);
            }
            if let Ok(b) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.94,
                    g: 0.95,
                    b: 0.97,
                    a: 1.0,
                },
                None,
            ) {
                let wide: Vec<u16> = OsStr::new(&self.current_text).encode_wide().collect();
                let layout_rect = D2D_RECT_F {
                    left: pad + 8.0,
                    top: pad,
                    right: pad + pw - 8.0,
                    bottom: pad + ph - 1.0,
                };
                rt.DrawText(
                    &wide,
                    &self.text_format,
                    &layout_rect,
                    &b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            let _ = rt.EndDraw(None, None);
        }

        surf.present(self.hwnd, self.pos_x, self.pos_y);
    }
}

unsafe extern "system" fn tooltip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
