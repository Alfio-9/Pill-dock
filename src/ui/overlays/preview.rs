use crate::system::windows_tracker::get_window_title;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Factory, ID2D1HwndRenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmSetWindowAttribute,
    DwmUnregisterThumbnail, DwmUpdateThumbnailProperties, DWMWA_BORDER_COLOR,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetWindowLongPtrW, IsIconic, LoadCursorW,
    RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CREATESTRUCTW, GWLP_USERDATA, HWND_TOPMOST, IDC_HAND, SWP_NOACTIVATE, SW_HIDE, SW_RESTORE,
    SW_SHOWNOACTIVATE, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_PAINT, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const CARD_W: i32 = 216;
const CARD_H: i32 = 152;
const HEADER_H: i32 = 30;
const CARD_GAP: i32 = 10;
const OUTER_PAD: i32 = 10;
const CLOSE_BTN_SIZE: f32 = 20.0;

struct PreviewCard {
    target_hwnd: HWND,
    title: String,
    thumb_id: isize,
    rect: RECT,
    close_rect: D2D_RECT_F,
}

pub struct PreviewWindow {
    pub hwnd: HWND,
    d2d_factory: ID2D1Factory,
    text_format: IDWriteTextFormat,
    render_target: Option<ID2D1HwndRenderTarget>,
    cards: Vec<PreviewCard>,
    visible: bool,
    width: i32,
    height: i32,
    pos_x: i32,
    pos_y: i32,
    hovered_card: Option<usize>,
    hovered_close: Option<usize>,
    tracking_mouse: bool,
    current_key: String,
}

impl PreviewWindow {
    pub fn new(
        hinstance: HINSTANCE,
        d2d_factory: ID2D1Factory,
        dwrite_factory: &IDWriteFactory,
    ) -> windows::core::Result<Box<Self>> {
        let text_format = unsafe {
            dwrite_factory.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.0,
                w!("it-IT"),
            )?
        };
        unsafe {
            let _ = text_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = text_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = text_format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        }

        let mut preview = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            d2d_factory,
            text_format,
            render_target: None,
            cards: Vec::new(),
            visible: false,
            width: CARD_W + OUTER_PAD * 2,
            height: CARD_H + OUTER_PAD * 2,
            pos_x: 0,
            pos_y: 0,
            hovered_card: None,
            hovered_close: None,
            tracking_mouse: false,
            current_key: String::new(),
        });

        unsafe {
            let class_name = w!("PillDockPreviewClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(preview_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *preview as *mut PreviewWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                class_name,
                w!(""),
                WS_POPUP,
                0,
                0,
                preview.width,
                preview.height,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            preview.hwnd = hwnd;

            // Native Windows 11 rounded corners + subtle border matching our obsidian pill
            let corner_pref = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner_pref as *const _ as *const std::ffi::c_void,
                std::mem::size_of_val(&corner_pref) as u32,
            );
            let border_color = COLORREF(0x00383430); // subtle dark gray-white rim (0x00BBGGRR)
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &border_color as *const _ as *const std::ffi::c_void,
                std::mem::size_of_val(&border_color) as u32,
            );
        }

        Ok(preview)
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn is_cursor_inside(&self) -> bool {
        if !self.visible {
            return false;
        }
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_err() {
            return false;
        }
        // Include a small bridge below the preview card so moving from dock -> preview never drops
        pt.x >= self.pos_x - 8
            && pt.x <= self.pos_x + self.width + 8
            && pt.y >= self.pos_y - 8
            && pt.y <= self.pos_y + self.height + 24
    }

    pub fn show(
        &mut self,
        key: &str,
        hwnds: &[HWND],
        anchor_x: i32,
        anchor_top_y: i32,
        monitor_rect: RECT,
    ) {
        if hwnds.is_empty() {
            self.hide();
            return;
        }

        // If already showing the exact same app with same windows, just keep it open
        let same_set = self.visible
            && self.current_key == key
            && self.cards.len() == hwnds.len().min(4)
            && self
                .cards
                .iter()
                .zip(hwnds.iter().take(4))
                .all(|(c, &h)| c.target_hwnd == h);
        if same_set {
            return;
        }

        self.unregister_all();
        self.current_key = key.to_string();

        let count = hwnds.len().min(4) as i32;
        let new_w = OUTER_PAD * 2 + count * CARD_W + (count - 1).max(0) * CARD_GAP;
        let new_h = OUTER_PAD * 2 + CARD_H;

        let mut x = anchor_x - new_w / 2;
        let min_x = monitor_rect.left + 12;
        let max_x = monitor_rect.right - new_w - 12;
        x = x.clamp(min_x, max_x.max(min_x));
        let y = (anchor_top_y - new_h - 10).max(monitor_rect.top + 48);

        self.width = new_w;
        self.height = new_h;
        self.pos_x = x;
        self.pos_y = y;
        self.hovered_card = None;
        self.hovered_close = None;

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                new_w,
                new_h,
                SWP_NOACTIVATE,
            );
            if let Some(rt) = &self.render_target {
                let _ = rt.Resize(&D2D_SIZE_U {
                    width: new_w.max(1) as u32,
                    height: new_h.max(1) as u32,
                });
            }
            if !self.visible {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                self.visible = true;
            }
        }

        // Register live DWM thumbnails for each window
        for (i, &target) in hwnds.iter().take(4).enumerate() {
            let left = OUTER_PAD + (i as i32) * (CARD_W + CARD_GAP);
            let top = OUTER_PAD;
            let card_rect = RECT {
                left,
                top,
                right: left + CARD_W,
                bottom: top + CARD_H,
            };
            let close_x = (card_rect.right - 6) as f32 - CLOSE_BTN_SIZE;
            let close_y = (card_rect.top + 5) as f32;
            let close_rect = D2D_RECT_F {
                left: close_x,
                top: close_y,
                right: close_x + CLOSE_BTN_SIZE,
                bottom: close_y + CLOSE_BTN_SIZE,
            };

            let thumb_id = unsafe {
                if let Ok(id) = DwmRegisterThumbnail(self.hwnd, target) {
                    // Compute aspect-ratio-preserving destination rect inside thumbnail area
                    let avail_l = card_rect.left + 6;
                    let avail_t = card_rect.top + HEADER_H + 2;
                    let avail_r = card_rect.right - 6;
                    let avail_b = card_rect.bottom - 6;
                    let avail_w = (avail_r - avail_l).max(1) as f32;
                    let avail_h = (avail_b - avail_t).max(1) as f32;

                    let src_size = DwmQueryThumbnailSourceSize(id).unwrap_or(SIZE {
                        cx: 16,
                        cy: 9,
                    });
                    let sw = src_size.cx.max(1) as f32;
                    let sh = src_size.cy.max(1) as f32;
                    let scale = (avail_w / sw).min(avail_h / sh);
                    let dw = (sw * scale).round() as i32;
                    let dh = (sh * scale).round() as i32;
                    let dx = avail_l + ((avail_w as i32 - dw) / 2);
                    let dy = avail_t + ((avail_h as i32 - dh) / 2);

                    let props = DWM_THUMBNAIL_PROPERTIES {
                        dwFlags: DWM_TNP_RECTDESTINATION
                            | DWM_TNP_VISIBLE
                            | DWM_TNP_OPACITY
                            | DWM_TNP_SOURCECLIENTAREAONLY,
                        rcDestination: RECT {
                            left: dx,
                            top: dy,
                            right: dx + dw,
                            bottom: dy + dh,
                        },
                        opacity: 255,
                        fVisible: true.into(),
                        fSourceClientAreaOnly: false.into(),
                        ..Default::default()
                    };
                    let _ = DwmUpdateThumbnailProperties(id, &props);
                    id
                } else {
                    0
                }
            };

            self.cards.push(PreviewCard {
                target_hwnd: target,
                title: get_window_title(target),
                thumb_id,
                rect: card_rect,
                close_rect,
            });
        }

        self.invalidate();
    }

    pub fn hide(&mut self) {
        if self.visible {
            self.unregister_all();
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.current_key.clear();
            self.hovered_card = None;
            self.hovered_close = None;
            self.render_target = None;
            crate::core::layered::trim_working_set();
        }
    }

    fn unregister_all(&mut self) {
        unsafe {
            for card in self.cards.drain(..) {
                if card.thumb_id != 0 {
                    let _ = DwmUnregisterThumbnail(card.thumb_id);
                }
            }
        }
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        if !self.tracking_mouse {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
            self.tracking_mouse = true;
        }

        let fx = x as f32;
        let fy = y as f32;
        let mut new_card = None;
        let mut new_close = None;

        for (i, card) in self.cards.iter().enumerate() {
            if x >= card.rect.left
                && x <= card.rect.right
                && y >= card.rect.top
                && y <= card.rect.bottom
            {
                new_card = Some(i);
                if fx >= card.close_rect.left
                    && fx <= card.close_rect.right
                    && fy >= card.close_rect.top
                    && fy <= card.close_rect.bottom
                {
                    new_close = Some(i);
                }
                break;
            }
        }

        if new_card != self.hovered_card || new_close != self.hovered_close {
            self.hovered_card = new_card;
            self.hovered_close = new_close;
            self.invalidate();
        }
    }

    fn on_mouse_leave(&mut self) {
        self.tracking_mouse = false;
        if self.hovered_card.is_some() || self.hovered_close.is_some() {
            self.hovered_card = None;
            self.hovered_close = None;
            self.invalidate();
        }
    }

    fn on_left_click(&mut self, x: i32, y: i32) {
        let fx = x as f32;
        let fy = y as f32;
        for card in &self.cards {
            if x >= card.rect.left
                && x <= card.rect.right
                && y >= card.rect.top
                && y <= card.rect.bottom
            {
                let target = card.target_hwnd;
                let clicked_close = fx >= card.close_rect.left - 4.0
                    && fx <= card.close_rect.right + 4.0
                    && fy >= card.close_rect.top - 4.0
                    && fy <= card.close_rect.bottom + 4.0;

                if clicked_close {
                    crate::system::windows_tracker::close_window_gracefully(target);
                    self.hide();
                } else {
                    unsafe {
                        if IsIconic(target).as_bool() {
                            let _ = ShowWindow(target, SW_RESTORE);
                        }
                        let _ = SetForegroundWindow(target);
                    }
                    self.hide();
                }
                return;
            }
        }
    }

    fn ensure_rt(&mut self) -> Option<ID2D1HwndRenderTarget> {
        if self.render_target.is_none() {
            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd: self.hwnd,
                pixelSize: D2D_SIZE_U {
                    width: self.width.max(1) as u32,
                    height: self.height.max(1) as u32,
                },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            if let Ok(rt) = unsafe {
                self.d2d_factory
                    .CreateHwndRenderTarget(&rt_props, &hwnd_props)
            } {
                unsafe { rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
                self.render_target = Some(rt);
            }
        }
        self.render_target.clone()
    }

    fn render(&mut self) {
        let Some(rt) = self.ensure_rt() else {
            return;
        };

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.062,
                g: 0.067,
                b: 0.080,
                a: 1.0,
            }));

            let card_bg = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.095,
                    g: 0.102,
                    b: 0.120,
                    a: 1.0,
                },
                None,
            );
            let card_hover_bg = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.135,
                    g: 0.145,
                    b: 0.170,
                    a: 1.0,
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
            let text_brush = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.92,
                    g: 0.94,
                    b: 0.97,
                    a: 1.0,
                },
                None,
            );
            let close_hover_brush = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.85,
                    g: 0.24,
                    b: 0.26,
                    a: 0.95,
                },
                None,
            );
            let close_idle_brush = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.10,
                },
                None,
            );
            let x_icon_brush = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.92,
                    g: 0.94,
                    b: 0.97,
                    a: 0.95,
                },
                None,
            );

            for (i, card) in self.cards.iter().enumerate() {
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: card.rect.left as f32,
                        top: card.rect.top as f32,
                        right: card.rect.right as f32,
                        bottom: card.rect.bottom as f32,
                    },
                    radiusX: 8.0,
                    radiusY: 8.0,
                };

                let bg_opt = if self.hovered_card == Some(i) {
                    card_hover_bg.as_ref().ok()
                } else {
                    card_bg.as_ref().ok()
                };
                if let Some(b) = bg_opt {
                    rt.FillRoundedRectangle(&rr, b);
                }
                if let Ok(b) = &card_border {
                    rt.DrawRoundedRectangle(&rr, b, 1.0, None);
                }

                // Title text
                if let Ok(b) = &text_brush {
                    let wide: Vec<u16> = OsStr::new(&card.title).encode_wide().collect();
                    let title_rect = D2D_RECT_F {
                        left: (card.rect.left + 8) as f32,
                        top: (card.rect.top + 2) as f32,
                        right: card.close_rect.left - 6.0,
                        bottom: (card.rect.top + HEADER_H) as f32,
                    };
                    rt.DrawText(
                        &wide,
                        &self.text_format,
                        &title_rect,
                        b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                // Close button circle
                let cx = (card.close_rect.left + card.close_rect.right) * 0.5;
                let cy = (card.close_rect.top + card.close_rect.bottom) * 0.5;
                let circle = D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: CLOSE_BTN_SIZE * 0.5,
                    radiusY: CLOSE_BTN_SIZE * 0.5,
                };
                let btn_bg = if self.hovered_close == Some(i) {
                    close_hover_brush.as_ref().ok()
                } else {
                    close_idle_brush.as_ref().ok()
                };
                if let Some(b) = btn_bg {
                    rt.FillEllipse(&circle, b);
                }

                // Crisp '×' glyph
                if let Ok(b) = &x_icon_brush {
                    let d = 3.8;
                    rt.DrawLine(
                        D2D_POINT_2F { x: cx - d, y: cy - d },
                        D2D_POINT_2F { x: cx + d, y: cy + d },
                        b,
                        1.4,
                        None,
                    );
                    rt.DrawLine(
                        D2D_POINT_2F { x: cx + d, y: cy - d },
                        D2D_POINT_2F { x: cx - d, y: cy + d },
                        b,
                        1.4,
                        None,
                    );
                }
            }

            if rt.EndDraw(None, None).is_err() {
                self.render_target = None;
            }
        }
    }
}

impl Drop for PreviewWindow {
    fn drop(&mut self) {
        self.unregister_all();
    }
}

unsafe extern "system" fn preview_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PreviewWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let preview = &mut *ptr;

    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            preview.render();
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            preview.on_mouse_move(x, y);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            preview.on_mouse_leave();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            preview.on_left_click(x, y);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
