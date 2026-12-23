use crate::config::{AccentColor, AltTabConfig, BackgroundStyle};
use crate::icons::IconCache;
use crate::layered::trim_working_set;
use crate::windows_tracker::{enumerate_running_windows, RunningWindow};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP,
    D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmSetWindowAttribute,
    DwmUnregisterThumbnail, DwmUpdateThumbnailProperties, DWMWA_BORDER_COLOR,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CreateWindowExW, DefWindowProcW, GetForegroundWindow, GetWindowLongPtrW,
    GetWindowThreadProcessId, IsIconic, LoadCursorW, PostMessageW, RegisterClassW,
    SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    SwitchToThisWindow, CREATESTRUCTW, GWL_EXSTYLE, GWLP_USERDATA, HWND_NOTOPMOST, HWND_TOPMOST,
    IDC_HAND, LWA_ALPHA, SC_CLOSE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_RESTORE,
    SW_SHOW, WM_APP, WM_CLOSE, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_PAINT,
    WM_SYSCHAR, WM_SYSCOMMAND, WM_SYSKEYUP, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

pub const WM_ALT_TAB_STEP: u32 = WM_APP + 60;
pub const WM_ALT_TAB_COMMIT: u32 = WM_APP + 61;
pub const WM_ALT_TAB_CANCEL: u32 = WM_APP + 62;
pub const WM_ALT_TAB_DIR: u32 = WM_APP + 63;

const HEADER_H: i32 = 30;
const FOOTER_H: i32 = 30;
const CARD_GAP: i32 = 12;
const OUTER_PAD: i32 = 16;
const CLOSE_BTN_SIZE: f32 = 18.0;
const MAX_CARDS: usize = 12;

static ALT_TAB_BUSY: AtomicBool = AtomicBool::new(false);
pub static ALT_TAB_OPEN: AtomicBool = AtomicBool::new(false);

struct AltTabBusyGuard;
impl AltTabBusyGuard {
    fn try_enter() -> Option<Self> {
        ALT_TAB_BUSY
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| Self)
    }
}
impl Drop for AltTabBusyGuard {
    fn drop(&mut self) {
        ALT_TAB_BUSY.store(false, Ordering::Release);
    }
}

struct SwitchCard {
    win: RunningWindow,
    is_minimized: bool,
    thumb_id: isize,
    rect: RECT,
    close_rect: D2D_RECT_F,
}

pub struct AltTabWindow {
    pub hwnd: HWND,
    d2d_factory: ID2D1Factory,
    title_fmt: IDWriteTextFormat,
    hint_fmt: IDWriteTextFormat,
    render_target: Option<ID2D1HwndRenderTarget>,
    icon_cache: IconCache,
    bitmap_cache: HashMap<String, ID2D1Bitmap>,

    cards: Vec<SwitchCard>,
    selected: usize,
    hovered_card: Option<usize>,
    hovered_close: Option<usize>,
    cols: usize,
    card_w: i32,
    card_h: i32,
    width: i32,
    height: i32,
    visible: bool,

    accent: AccentColor,
    bg_style: BackgroundStyle,
    bg_style_end: Option<BackgroundStyle>,
    bg_opacity: f32,
    live_previews: bool,
    show_close_btn: bool,
    monitor_rect: RECT,
}

impl AltTabWindow {
    pub fn new(
        hinstance: HINSTANCE,
        d2d_factory: ID2D1Factory,
        dwrite_factory: &IDWriteFactory,
    ) -> windows::core::Result<Box<Self>> {
        let title_fmt = unsafe {
            let f = dwrite_factory.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.0,
                w!("it-IT"),
            )?;
            let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            f
        };
        let hint_fmt = unsafe {
            let f = dwrite_factory.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                11.0,
                w!("it-IT"),
            )?;
            let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            f
        };

        let mut win = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            d2d_factory,
            title_fmt,
            hint_fmt,
            render_target: None,
            icon_cache: IconCache::new(),
            bitmap_cache: HashMap::new(),
            cards: Vec::new(),
            selected: 0,
            hovered_card: None,
            hovered_close: None,
            cols: 4,
            card_w: 236,
            card_h: 162,
            width: 520,
            height: 220,
            visible: false,
            accent: AccentColor::Ice,
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            bg_opacity: 0.88,
            live_previews: true,
            show_close_btn: true,
            monitor_rect: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
        });

        unsafe {
            let class_name = w!("PillDockAltTabClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(alt_tab_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *win as *mut AltTabWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class_name,
                w!(""),
                WS_POPUP,
                0,
                0,
                win.width,
                win.height,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            win.hwnd = hwnd;

            let corner_pref = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner_pref as *const _ as *const std::ffi::c_void,
                std::mem::size_of_val(&corner_pref) as u32,
            );
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 235, LWA_ALPHA);
        }

        Ok(win)
    }

    #[allow(dead_code)]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Opens the glass switcher (if closed) or steps selection forward/backward.
    pub fn step(
        &mut self,
        reverse: bool,
        cfg: &AltTabConfig,
        accent: AccentColor,
        ignore_hwnds: &[HWND],
        monitor_rect: RECT,
    ) {
        self.accent = accent;
        self.bg_style = cfg.bg_style;
        self.bg_style_end = cfg.bg_style_end;
        self.bg_opacity = cfg.bg_opacity.clamp(0.65, 0.96);
        self.live_previews = cfg.live_previews;
        self.show_close_btn = cfg.show_close_btn;
        self.monitor_rect = monitor_rect;

        if !self.visible {
            let mut running = enumerate_running_windows(ignore_hwnds);
            order_windows_for_alt_tab(&mut running);
            running.truncate(MAX_CARDS);
            if running.is_empty() {
                ALT_TAB_OPEN.store(false, Ordering::Release);
                return;
            }
            self.cols = cfg.max_columns.clamp(3, 5);
            self.card_w = cfg.card_width.clamp(190, 280);
            self.card_h = ((self.card_w as f32) * 0.68).round() as i32;
            self.selected = initial_selection(running.len(), reverse);
            self.rebuild_cards(running);
            self.show_window();
        } else if !self.cards.is_empty() {
            let n = self.cards.len();
            self.selected = if reverse {
                (self.selected + n - 1) % n
            } else {
                (self.selected + 1) % n
            };
            self.request_repaint();
        }
    }

    /// Safety watchdog called by the periodic timer: if the switcher is visible
    /// but Alt is no longer physically held (e.g. an elevated window swallowed
    /// the keyup), commit the selection so the overlay never gets stuck open.
    pub fn poll_alt_released(&mut self) {
        if !self.visible {
            return;
        }
        let alt_down = unsafe { (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 };
        if !alt_down {
            self.commit();
        }
    }

    /// Moves selection with arrow keys (`dx` in -1..=1, `dy` in -1..=1).
    pub fn move_selection(&mut self, dx: isize, dy: isize) {
        if !self.visible || self.cards.is_empty() {
            return;
        }
        let n = self.cards.len() as isize;
        let cols = self.cols.max(1) as isize;
        let next = (self.selected as isize + dx + dy * cols).rem_euclid(n) as usize;
        self.selected = next;
        self.request_repaint();
    }

    /// Activates the currently selected window and closes the switcher.
    pub fn commit(&mut self) {
        if !self.visible {
            return;
        }
        let target = self.cards.get(self.selected).map(|c| c.win.hwnd);
        // Activate target BEFORE hiding our foreground switcher window so
        // Windows grants foreground + Z-order transfer directly to `target`
        // instead of falling back to the previously active window.
        if let Some(hwnd) = target {
            activate_window(hwnd);
        }
        self.hide();
    }

    /// Closes the switcher without changing the active window.
    pub fn cancel(&mut self) {
        self.hide();
    }

    pub fn hide(&mut self) {
        ALT_TAB_OPEN.store(false, Ordering::Release);
        self.unregister_thumbnails();
        self.cards.clear();
        self.bitmap_cache.clear();
        self.hovered_card = None;
        self.hovered_close = None;
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.render_target = None;
            trim_working_set();
        }
    }

    fn rebuild_cards(&mut self, running: Vec<RunningWindow>) {
        self.unregister_thumbnails();
        self.cards.clear();

        let count = running.len();
        let cols = self.cols.min(count).max(1);
        let rows = count.div_ceil(cols);

        self.width = OUTER_PAD * 2 + cols as i32 * self.card_w + (cols as i32 - 1) * CARD_GAP;
        self.height =
            OUTER_PAD * 2 + rows as i32 * self.card_h + (rows as i32 - 1) * CARD_GAP + FOOTER_H;

        for (i, w) in running.into_iter().enumerate() {
            let col = (i % cols) as i32;
            let row = (i / cols) as i32;
            let x = OUTER_PAD + col * (self.card_w + CARD_GAP);
            let y = OUTER_PAD + row * (self.card_h + CARD_GAP);
            let rect = RECT {
                left: x,
                top: y,
                right: x + self.card_w,
                bottom: y + self.card_h,
            };
            let close_rect = D2D_RECT_F {
                left: rect.right as f32 - CLOSE_BTN_SIZE - 6.0,
                top: rect.top as f32 + (HEADER_H as f32 - CLOSE_BTN_SIZE) * 0.5,
                right: rect.right as f32 - 6.0,
                bottom: rect.top as f32 + (HEADER_H as f32 + CLOSE_BTN_SIZE) * 0.5,
            };
            let is_minimized = unsafe { IsIconic(w.hwnd).as_bool() };
            self.cards.push(SwitchCard {
                win: w,
                is_minimized,
                thumb_id: 0,
                rect,
                close_rect,
            });
        }
    }

    fn show_window(&mut self) {
        let mon_w = self.monitor_rect.right - self.monitor_rect.left;
        let mon_h = self.monitor_rect.bottom - self.monitor_rect.top;
        let x = self.monitor_rect.left + (mon_w - self.width) / 2;
        let y = self.monitor_rect.top + (mon_h - self.height) / 2;

        unsafe {
            // Update layered alpha and accent border color
            let alpha = (self.bg_opacity * 255.0).round().clamp(160.0, 250.0) as u8;
            let _ = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha, LWA_ALPHA);
            let (ar, ag, ab) = self.accent.rgb();
            let bgr = (((ab * 255.0) as u32) << 16)
                | (((ag * 255.0) as u32) << 8)
                | ((ar * 255.0) as u32);
            let border_color = COLORREF(bgr);
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_BORDER_COLOR,
                &border_color as *const _ as *const std::ffi::c_void,
                std::mem::size_of_val(&border_color) as u32,
            );

            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                self.width,
                self.height,
                SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            // Acquire foreground authority on the switcher window so:
            // 1. Releasing Alt does not activate the previous app's menu bar.
            // 2. commit() can transfer foreground + Z-order cleanly to target.
            let cur_tid = GetCurrentThreadId();
            let fg = GetForegroundWindow();
            let fg_tid = if !fg.0.is_null() {
                GetWindowThreadProcessId(fg, None)
            } else {
                0
            };
            let attached = fg_tid != 0
                && fg_tid != cur_tid
                && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
            let _ = SetForegroundWindow(self.hwnd);
            if attached {
                let _ = AttachThreadInput(cur_tid, fg_tid, false);
            }
        }
        self.visible = true;

        if let Some(rt) = &self.render_target {
            let _ = unsafe {
                rt.Resize(&D2D_SIZE_U {
                    width: self.width as u32,
                    height: self.height as u32,
                })
            };
        }

        if self.live_previews {
            self.register_thumbnails();
        }
        self.request_repaint();
    }

    fn register_thumbnails(&mut self) {
        unsafe {
            for card in &mut self.cards {
                if card.is_minimized {
                    continue;
                }
                if let Ok(tid) = DwmRegisterThumbnail(self.hwnd, card.win.hwnd) {
                    card.thumb_id = tid;
                    let pad = 6;
                    let avail_l = card.rect.left + pad;
                    let avail_t = card.rect.top + HEADER_H + 2;
                    let avail_r = card.rect.right - pad;
                    let avail_b = card.rect.bottom - pad;
                    let avail_w = (avail_r - avail_l).max(1);
                    let avail_h = (avail_b - avail_t).max(1);

                    let src_size = DwmQueryThumbnailSourceSize(tid).unwrap_or(SIZE {
                        cx: avail_w,
                        cy: avail_h,
                    });
                    let (dst_w, dst_h) = if src_size.cx > 0 && src_size.cy > 0 {
                        let sx = avail_w as f32 / src_size.cx as f32;
                        let sy = avail_h as f32 / src_size.cy as f32;
                        let scale = sx.min(sy);
                        (
                            ((src_size.cx as f32 * scale) as i32).max(1),
                            ((src_size.cy as f32 * scale) as i32).max(1),
                        )
                    } else {
                        (avail_w, avail_h)
                    };
                    let dx = avail_l + (avail_w - dst_w) / 2;
                    let dy = avail_t + (avail_h - dst_h) / 2;

                    let props = DWM_THUMBNAIL_PROPERTIES {
                        dwFlags: DWM_TNP_RECTDESTINATION
                            | DWM_TNP_VISIBLE
                            | DWM_TNP_OPACITY
                            | DWM_TNP_SOURCECLIENTAREAONLY,
                        rcDestination: RECT {
                            left: dx,
                            top: dy,
                            right: dx + dst_w,
                            bottom: dy + dst_h,
                        },
                        opacity: 255,
                        fVisible: true.into(),
                        fSourceClientAreaOnly: false.into(),
                        ..Default::default()
                    };
                    let _ = DwmUpdateThumbnailProperties(tid, &props);
                }
            }
        }
    }

    fn unregister_thumbnails(&mut self) {
        unsafe {
            for card in &mut self.cards {
                if card.thumb_id != 0 {
                    let _ = DwmUnregisterThumbnail(card.thumb_id);
                    card.thumb_id = 0;
                }
            }
        }
    }

    fn ensure_render_target(&mut self) -> Option<ID2D1HwndRenderTarget> {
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
                unsafe {
                    rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                }
                self.render_target = Some(rt);
            }
        }
        self.render_target.clone()
    }

    fn request_repaint(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn render(&mut self) {
        let Some(rt) = self.ensure_render_target() else {
            return;
        };

        let fw = self.width as f32;
        let fh = self.height as f32;
        let (ar, ag, ab) = self.accent.rgb();
        let (c0, c1, c2, b0, b1, sheen, is_horiz) =
            self.bg_style
                .resolved_gradient(self.bg_style_end, self.bg_opacity);

        // Pre-upload icons for cards
        for card in &self.cards {
            let key = card.win.exe_path.to_lowercase();
            if !self.bitmap_cache.contains_key(&key) {
                if let Some(icon) =
                    self.icon_cache
                        .get_or_load(&key, &card.win.exe_path, Some(card.win.hwnd))
                {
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
                                width: icon.width,
                                height: icon.height,
                            },
                            Some(icon.bgra.as_ptr() as *const std::ffi::c_void),
                            icon.width * 4,
                            &props,
                        )
                    } {
                        self.bitmap_cache.insert(key, bmp);
                    }
                }
            }
        }

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: c1[0],
                g: c1[1],
                b: c1[2],
                a: 1.0,
            }));

            // Liquid glass background gradient
            let bg_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: c0[0],
                        g: c0[1],
                        b: c0[2],
                        a: 1.0,
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: D2D1_COLOR_F {
                        r: c1[0],
                        g: c1[1],
                        b: c1[2],
                        a: 1.0,
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: c2[0],
                        g: c2[1],
                        b: c2[2],
                        a: 1.0,
                    },
                },
            ];
            if let Ok(sc) =
                rt.CreateGradientStopCollection(&bg_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            {
                let gp = if is_horiz {
                    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: 0.0, y: 0.0 },
                        endPoint: D2D_POINT_2F { x: fw, y: 0.0 },
                    }
                } else {
                    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: 0.0, y: 0.0 },
                        endPoint: D2D_POINT_2F { x: 0.0, y: fh },
                    }
                };
                if let Ok(bg_b) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                    rt.FillRectangle(
                        &D2D_RECT_F {
                            left: 0.0,
                            top: 0.0,
                            right: fw,
                            bottom: fh,
                        },
                        &bg_b,
                    );
                }
            }

            // Top glass sheen highlight
            if sheen {
                if let Ok(sheen_b) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.06,
                    },
                    None,
                ) {
                    rt.FillRectangle(
                        &D2D_RECT_F {
                            left: 0.0,
                            top: 0.0,
                            right: fw,
                            bottom: 2.0,
                        },
                        &sheen_b,
                    );
                }
            }

            let card_bg = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.06,
                },
                None,
            );
            let card_sel_bg = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: ar,
                    g: ag,
                    b: ab,
                    a: 0.16,
                },
                None,
            );
            let card_border = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: b0[0],
                    g: b0[1],
                    b: b0[2],
                    a: 0.16,
                },
                None,
            );
            let card_sel_border = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: ar,
                    g: ag,
                    b: ab,
                    a: 0.95,
                },
                None,
            );
            let text_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.96,
                    g: 0.97,
                    b: 0.99,
                    a: 0.96,
                },
                None,
            );
            let muted_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.78,
                    g: 0.82,
                    b: 0.88,
                    a: 0.74,
                },
                None,
            );
            let close_hover_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.92,
                    g: 0.28,
                    b: 0.34,
                    a: 0.90,
                },
                None,
            );
            let close_idle_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.12,
                },
                None,
            );

            for (i, card) in self.cards.iter().enumerate() {
                let is_sel = i == self.selected;
                let is_hov = self.hovered_card == Some(i);
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: card.rect.left as f32,
                        top: card.rect.top as f32,
                        right: card.rect.right as f32,
                        bottom: card.rect.bottom as f32,
                    },
                    radiusX: 11.0,
                    radiusY: 11.0,
                };

                if is_sel {
                    if let Ok(b) = &card_sel_bg {
                        rt.FillRoundedRectangle(&rr, b);
                    }
                    if let Ok(b) = &card_sel_border {
                        rt.DrawRoundedRectangle(&rr, b, 2.2, None);
                    }
                } else {
                    if let Ok(b) = &card_bg {
                        rt.FillRoundedRectangle(&rr, b);
                    }
                    if let Ok(b) = &card_border {
                        rt.DrawRoundedRectangle(&rr, b, if is_hov { 1.5 } else { 1.0 }, None);
                    }
                }

                // Header app icon (16x16)
                let key = card.win.exe_path.to_lowercase();
                let mut title_left = card.rect.left as f32 + 10.0;
                if let Some(bmp) = self.bitmap_cache.get(&key) {
                    let ix = card.rect.left as f32 + 8.0;
                    let iy = card.rect.top as f32 + (HEADER_H as f32 - 16.0) * 0.5;
                    rt.DrawBitmap(
                        bmp,
                        Some(&D2D_RECT_F {
                            left: ix,
                            top: iy,
                            right: ix + 16.0,
                            bottom: iy + 16.0,
                        }),
                        1.0,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                    title_left = ix + 22.0;

                    // If no DWM thumbnail (disabled or minimized), draw large centered icon
                    if card.thumb_id == 0 {
                        let cx = (card.rect.left + card.rect.right) as f32 * 0.5;
                        let cy = (card.rect.top + HEADER_H + card.rect.bottom) as f32 * 0.5
                            - if card.is_minimized { 8.0 } else { 0.0 };
                        let sz = 44.0;
                        rt.DrawBitmap(
                            bmp,
                            Some(&D2D_RECT_F {
                                left: cx - sz * 0.5,
                                top: cy - sz * 0.5,
                                right: cx + sz * 0.5,
                                bottom: cy + sz * 0.5,
                            }),
                            if card.is_minimized { 0.72 } else { 0.96 },
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                        if card.is_minimized {
                            if let Ok(mb) = &muted_b {
                                let lbl: Vec<u16> = OsStr::new("Minimizzata")
                                    .encode_wide()
                                    .collect();
                                rt.DrawText(
                                    &lbl,
                                    &self.hint_fmt,
                                    &D2D_RECT_F {
                                        left: card.rect.left as f32 + 8.0,
                                        top: cy + sz * 0.5 + 4.0,
                                        right: card.rect.right as f32 - 8.0,
                                        bottom: card.rect.bottom as f32 - 6.0,
                                    },
                                    mb,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                        }
                    }
                }

                // Header window title
                let title_right = if self.show_close_btn {
                    card.close_rect.left - 6.0
                } else {
                    card.rect.right as f32 - 10.0
                };
                if let Ok(tb) = &text_b {
                    let wide: Vec<u16> = OsStr::new(&card.win.title).encode_wide().collect();
                    rt.DrawText(
                        &wide,
                        &self.title_fmt,
                        &D2D_RECT_F {
                            left: title_left,
                            top: card.rect.top as f32,
                            right: title_right.max(title_left + 10.0),
                            bottom: card.rect.top as f32 + HEADER_H as f32,
                        },
                        tb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                // Optional close button `×`
                if self.show_close_btn {
                    let c_hov = self.hovered_close == Some(i);
                    let cx = (card.close_rect.left + card.close_rect.right) * 0.5;
                    let cy = (card.close_rect.top + card.close_rect.bottom) * 0.5;
                    let bg_ref = if c_hov { &close_hover_b } else { &close_idle_b };
                    if let Ok(b) = bg_ref {
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F { x: cx, y: cy },
                                radiusX: CLOSE_BTN_SIZE * 0.5,
                                radiusY: CLOSE_BTN_SIZE * 0.5,
                            },
                            b,
                        );
                    }
                    if let Ok(tb) = &text_b {
                        let d = 3.5;
                        rt.DrawLine(
                            D2D_POINT_2F { x: cx - d, y: cy - d },
                            D2D_POINT_2F { x: cx + d, y: cy + d },
                            tb,
                            1.4,
                            None,
                        );
                        rt.DrawLine(
                            D2D_POINT_2F { x: cx + d, y: cy - d },
                            D2D_POINT_2F { x: cx - d, y: cy + d },
                            tb,
                            1.4,
                            None,
                        );
                    }
                }
            }

            // Footer hint / active window title
            if let Ok(mb) = &muted_b {
                let sel_name = self
                    .cards
                    .get(self.selected)
                    .map(|c| c.win.title.as_str())
                    .unwrap_or("");
                let footer = format!(
                    "{}   ·   Alt+Tab cambia  ·  Rilascia Alt attiva  ·  Esc annulla",
                    truncate_str(sel_name, 36)
                );
                let wide: Vec<u16> = OsStr::new(&footer).encode_wide().collect();
                rt.DrawText(
                    &wide,
                    &self.hint_fmt,
                    &D2D_RECT_F {
                        left: OUTER_PAD as f32,
                        top: fh - FOOTER_H as f32 - 4.0,
                        right: fw - OUTER_PAD as f32,
                        bottom: fh - 4.0,
                    },
                    mb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            // Subtle inner perimeter rim
            if let Ok(rim) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: b1[0],
                    g: b1[1],
                    b: b1[2],
                    a: 0.20,
                },
                None,
            ) {
                rt.DrawRectangle(
                    &D2D_RECT_F {
                        left: 0.5,
                        top: 0.5,
                        right: fw - 0.5,
                        bottom: fh - 0.5,
                    },
                    &rim,
                    1.0,
                    None,
                );
            }

            if rt.EndDraw(None, None).is_err() {
                self.render_target = None;
            }
        }
    }

    fn hit_card(&self, x: i32, y: i32) -> (Option<usize>, Option<usize>) {
        let fx = x as f32;
        let fy = y as f32;
        for (i, c) in self.cards.iter().enumerate() {
            if x >= c.rect.left && x <= c.rect.right && y >= c.rect.top && y <= c.rect.bottom {
                let on_close = self.show_close_btn
                    && fx >= c.close_rect.left - 3.0
                    && fx <= c.close_rect.right + 3.0
                    && fy >= c.close_rect.top - 3.0
                    && fy <= c.close_rect.bottom + 3.0;
                return (Some(i), if on_close { Some(i) } else { None });
            }
        }
        (None, None)
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        let (card, close) = self.hit_card(x, y);
        if card != self.hovered_card || close != self.hovered_close {
            self.hovered_card = card;
            self.hovered_close = close;
            if let Some(idx) = card {
                self.selected = idx;
            }
            self.request_repaint();
        }
    }

    fn on_left_up(&mut self, x: i32, y: i32) {
        let (card, close) = self.hit_card(x, y);
        if let Some(idx) = close {
            self.close_card(idx);
        } else if let Some(idx) = card {
            self.selected = idx;
            self.commit();
        }
    }

    fn on_middle_up(&mut self, x: i32, y: i32) {
        let (card, _) = self.hit_card(x, y);
        if let Some(idx) = card {
            self.close_card(idx);
        }
    }

    fn close_card(&mut self, idx: usize) {
        if idx >= self.cards.len() {
            return;
        }
        let target = self.cards[idx].win.hwnd;
        unsafe {
            if PostMessageW(target, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0)).is_err() {
                let _ = PostMessageW(target, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        let remaining: Vec<RunningWindow> = self
            .cards
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != idx)
            .map(|(_, c)| c.win.clone())
            .collect();
        if remaining.is_empty() {
            self.hide();
        } else {
            self.selected = self.selected.min(remaining.len() - 1);
            self.rebuild_cards(remaining);
            self.show_window();
        }
    }
}

impl Drop for AltTabWindow {
    fn drop(&mut self) {
        self.unregister_thumbnails();
    }
}

/// Ensures the currently focused window is at index 0 (even when a topmost
/// window precedes it in EnumWindows Z-order) so Alt+Tab selects the previous
/// window at index 1 instead of re-selecting the active one.
fn order_windows_for_alt_tab(windows: &mut Vec<RunningWindow>) {
    if let Some(pos) = windows.iter().position(|w| w.is_focused) {
        if pos > 0 {
            let focused = windows.remove(pos);
            windows.insert(0, focused);
        }
    }
}

fn initial_selection(count: usize, reverse: bool) -> usize {
    if count > 1 {
        if reverse {
            count - 1
        } else {
            1
        }
    } else {
        0
    }
}

fn activate_window(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }

        let cur_tid = GetCurrentThreadId();
        let fg = GetForegroundWindow();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let target_tid = GetWindowThreadProcessId(hwnd, None);

        let attached_fg = fg_tid != 0
            && fg_tid != cur_tid
            && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
        let attached_target = target_tid != 0
            && target_tid != cur_tid
            && target_tid != fg_tid
            && AttachThreadInput(cur_tid, target_tid, true).as_bool();

        // Guarantee physical Z-order promotion above all non-topmost windows
        // (preserving WS_EX_TOPMOST if the target window already has it).
        let was_topmost = (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0) != 0;
        if was_topmost {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
        } else {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let _ = SetWindowPos(
                hwnd,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
        }

        let _ = BringWindowToTop(hwnd);
        let ok = SetForegroundWindow(hwnd).as_bool();

        if attached_target {
            let _ = AttachThreadInput(cur_tid, target_tid, false);
        }
        if attached_fg {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }

        if !ok || GetForegroundWindow() != hwnd {
            SwitchToThisWindow(hwnd, true);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

unsafe extern "system" fn alt_tab_wnd_proc(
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
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AltTabWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let Some(_guard) = AltTabBusyGuard::try_enter() else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    let win = &mut *ptr;

    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            win.render();
            let _ = EndPaint(hwnd, &ps);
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
        WM_MBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            win.on_middle_up(x, y);
            LRESULT(0)
        }
        WM_SYSCHAR | WM_SYSKEYUP => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_win(id: usize, title: &str, is_focused: bool) -> RunningWindow {
        RunningWindow {
            hwnd: HWND(id as *mut std::ffi::c_void),
            title: title.to_string(),
            exe_path: String::new(),
            is_focused,
        }
    }

    #[test]
    fn order_windows_moves_focused_to_front_when_topmost_precedes_it() {
        let mut wins = vec![
            fake_win(1, "Topmost PiP", false),
            fake_win(2, "Active Editor", true),
            fake_win(3, "Browser", false),
        ];
        order_windows_for_alt_tab(&mut wins);
        assert_eq!(wins[0].title, "Active Editor");
        assert_eq!(wins[1].title, "Topmost PiP");
        assert_eq!(wins[2].title, "Browser");
        // Pressing Alt+Tab once must select index 1 (not the active window)
        let sel = initial_selection(wins.len(), false);
        assert_eq!(sel, 1);
        assert!(!wins[sel].is_focused);
    }

    #[test]
    fn initial_selection_handles_single_and_reverse() {
        assert_eq!(initial_selection(1, false), 0);
        assert_eq!(initial_selection(1, true), 0);
        assert_eq!(initial_selection(4, false), 1);
        assert_eq!(initial_selection(4, true), 3);
    }
}
