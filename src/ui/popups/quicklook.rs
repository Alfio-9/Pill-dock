//! Native macOS-style QuickLook preview window for PillDock.
//!
//! Uses `WS_EX_NOACTIVATE` so File Explorer / Desktop keep keyboard focus while
//! open — enabling seamless arrow-key file switching without losing selection.
//! Surface rendering delegates entirely to `crate::ui::chrome::draw_surface`.

use crate::core::config::{AccentColor, BackgroundStyle, SurfaceMode};
use crate::core::icons::IconData;
use crate::core::layered::{trim_working_set, LayeredSurface};
use crate::system::quicklook_loader::{
    format_file_size, QuickLookLoader, QuickLookPayload, QuickLookResult,
};
use crate::system::windows_tracker::launch_app;
use crate::ui::chrome::{draw_surface, global_surface_cfg, SurfaceSpec};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, KillTimer, LoadCursorW, RegisterClassW,
    SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW, GWLP_USERDATA,
    HWND_TOPMOST, IDC_ARROW, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE,
    SW_SHOWNOACTIVATE, WM_APP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCCREATE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

pub static QUICKLOOK_OPEN: AtomicBool = AtomicBool::new(false);

pub const WM_QUICKLOOK_TOGGLE: u32 = WM_APP + 70;
pub const WM_QUICKLOOK_CLOSE: u32 = WM_APP + 71;
pub const WM_QUICKLOOK_REFRESH: u32 = WM_APP + 72;
pub const WM_QUICKLOOK_OPEN_DEFAULT: u32 = WM_APP + 73;
pub const WM_QUICKLOOK_LOADED: u32 = WM_APP + 74;

const TIMER_ANIM: usize = 1;
const SHADOW_PAD: i32 = 18;
const HEADER_H: f32 = 52.0;
const LINE_H: f32 = 19.0;
const GUTTER_W: f32 = 46.0;
const SCROLLBAR_W: f32 = 6.0;
const CORNER_R: f32 = 18.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum HoverTarget {
    None,
    OpenBtn,
    CloseBtn,
}

enum RenderedContent {
    Loading,
    Image {
        bitmap: ID2D1Bitmap,
        orig_w: u32,
        orig_h: u32,
    },
    Text {
        lines: Vec<String>,
        truncated: bool,
        language: &'static str,
    },
    Info {
        icon_bmp: Option<ID2D1Bitmap>,
        is_dir: bool,
        item_count: Option<(usize, bool)>,
        type_label: String,
    },
    Error(String),
}

pub struct QuickLookWindow {
    pub hwnd: HWND,
    d2d_factory: ID2D1Factory,
    rt: ID2D1DCRenderTarget,
    title_fmt: IDWriteTextFormat,
    meta_fmt: IDWriteTextFormat,
    btn_fmt: IDWriteTextFormat,
    code_fmt: IDWriteTextFormat,
    line_num_fmt: IDWriteTextFormat,
    info_title_fmt: IDWriteTextFormat,
    info_label_fmt: IDWriteTextFormat,
    info_val_fmt: IDWriteTextFormat,
    center_muted_fmt: IDWriteTextFormat,

    loader: QuickLookLoader,
    surface: Option<LayeredSurface>,

    visible: bool,
    closing: bool,
    anim_t: f32,
    anim_running: bool,

    monitor_rect: RECT,
    pos_x: i32,
    pos_y: i32,
    panel_w: i32,
    panel_h: i32,

    bg_style: BackgroundStyle,
    bg_style_end: Option<BackgroundStyle>,
    bg_opacity: f32,
    accent: AccentColor,

    current_path: Option<PathBuf>,
    file_name: String,
    size_bytes: u64,
    modified_str: String,
    small_icon_bmp: Option<ID2D1Bitmap>,
    content: RenderedContent,

    scroll_y: f32,
    dragging_scrollbar: bool,
    drag_scroll_offset: f32,
    hover: HoverTarget,
    cursor_local: Option<(f32, f32)>,
    tracking_mouse: bool,
    open_btn_rect: D2D_RECT_F,
    close_btn_rect: D2D_RECT_F,
    scrollbar_track_rect: D2D_RECT_F,
    scrollbar_thumb_rect: D2D_RECT_F,
}

impl QuickLookWindow {
    pub fn new(
        hinstance: HINSTANCE,
        owner_hwnd: HWND,
        d2d_factory: ID2D1Factory,
        rt: ID2D1DCRenderTarget,
        dwrite: &IDWriteFactory,
    ) -> windows::core::Result<Box<Self>> {
        let make_fmt = |family, size: f32, weight, align, palign| unsafe {
            let f = dwrite.CreateTextFormat(
                family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("it-IT"),
            )?;
            let _ = f.SetTextAlignment(align);
            let _ = f.SetParagraphAlignment(palign);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            Ok::<_, windows::core::Error>(f)
        };

        let ui_font = w!("Segoe UI Variable Text");
        let mono_font = w!("Cascadia Mono");

        let title_fmt = make_fmt(
            ui_font,
            14.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let meta_fmt = make_fmt(
            ui_font,
            11.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let btn_fmt = make_fmt(
            ui_font,
            12.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let code_fmt = make_fmt(
            mono_font,
            12.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
        )?;
        let line_num_fmt = make_fmt(
            mono_font,
            11.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
            DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
        )?;
        let info_title_fmt = make_fmt(
            ui_font,
            16.5,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let info_label_fmt = make_fmt(
            ui_font,
            12.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let info_val_fmt = make_fmt(
            ui_font,
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let center_muted_fmt = make_fmt(
            ui_font,
            13.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;

        let loader = QuickLookLoader::start(owner_hwnd, WM_QUICKLOOK_LOADED);

        let mut win = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            d2d_factory,
            rt,
            title_fmt,
            meta_fmt,
            btn_fmt,
            code_fmt,
            line_num_fmt,
            info_title_fmt,
            info_label_fmt,
            info_val_fmt,
            center_muted_fmt,
            loader,
            surface: None,
            visible: false,
            closing: false,
            anim_t: 0.0,
            anim_running: false,
            monitor_rect: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            pos_x: 0,
            pos_y: 0,
            panel_w: 620,
            panel_h: 440,
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            bg_opacity: 0.92,
            accent: AccentColor::Ice,
            current_path: None,
            file_name: String::new(),
            size_bytes: 0,
            modified_str: String::new(),
            small_icon_bmp: None,
            content: RenderedContent::Loading,
            scroll_y: 0.0,
            dragging_scrollbar: false,
            drag_scroll_offset: 0.0,
            hover: HoverTarget::None,
            cursor_local: None,
            tracking_mouse: false,
            open_btn_rect: D2D_RECT_F::default(),
            close_btn_rect: D2D_RECT_F::default(),
            scrollbar_track_rect: D2D_RECT_F::default(),
            scrollbar_thumb_rect: D2D_RECT_F::default(),
        });

        unsafe {
            let class_name = w!("PillDockQuickLookClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(quicklook_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *win as *mut QuickLookWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                class_name,
                w!("PillDock QuickLook"),
                WS_POPUP,
                0,
                0,
                win.panel_w + SHADOW_PAD * 2,
                win.panel_h + SHADOW_PAD * 2,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            win.hwnd = hwnd;
        }

        Ok(win)
    }

    pub fn is_visible(&self) -> bool {
        self.visible && !self.closing
    }

    pub fn update_theme(
        &mut self,
        bg_style: BackgroundStyle,
        bg_style_end: Option<BackgroundStyle>,
        bg_opacity: f32,
        accent: AccentColor,
    ) {
        self.bg_style = bg_style;
        self.bg_style_end = bg_style_end;
        self.bg_opacity = bg_opacity.clamp(0.75, 0.98);
        self.accent = accent;
        if self.visible {
            self.render();
        }
    }

    /// Opens or updates the preview for `path` asynchronously without stealing focus.
    pub fn show_file(
        &mut self,
        path: PathBuf,
        monitor_rect: RECT,
        bg_style: BackgroundStyle,
        bg_style_end: Option<BackgroundStyle>,
        bg_opacity: f32,
        accent: AccentColor,
    ) {
        self.monitor_rect = monitor_rect;
        self.bg_style = bg_style;
        self.bg_style_end = bg_style_end;
        self.bg_opacity = bg_opacity.clamp(0.75, 0.98);
        self.accent = accent;

        // Avoid redundant reload when already showing this exact path
        if self.visible && !self.closing && self.current_path.as_ref() == Some(&path) {
            return;
        }

        self.file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string());
        self.current_path = Some(path.clone());
        self.scroll_y = 0.0;
        self.dragging_scrollbar = false;

        let was_visible = self.visible && !self.closing;
        if !was_visible {
            self.content = RenderedContent::Loading;
            self.small_icon_bmp = None;
            self.size_bytes = 0;
            self.modified_str.clear();
            self.set_panel_size(640, 440);
            self.visible = true;
            self.closing = false;
            self.anim_t = 0.0;
            QUICKLOOK_OPEN.store(true, Ordering::Release);
            self.start_anim();
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
            self.render();
        }

        self.loader.request(path);
    }

    /// Smoothly closes QuickLook and releases transient bitmap/surface memory.
    pub fn hide(&mut self) {
        if !self.visible {
            QUICKLOOK_OPEN.store(false, Ordering::Release);
            return;
        }
        QUICKLOOK_OPEN.store(false, Ordering::Release);
        self.loader.cancel_pending();
        self.closing = true;
        self.start_anim();
    }

    pub fn open_current_with_default(&mut self) {
        let Some(path) = self.current_path.clone() else {
            return;
        };
        let path_str = path.to_string_lossy().to_string();
        self.hide();
        launch_app(&path_str, "");
    }

    /// Called when the background worker finishes decoding the requested file.
    pub fn on_worker_loaded(&mut self) {
        let Some(res) = self.loader.take_latest() else {
            return;
        };
        if !self.visible || self.closing {
            return;
        }
        self.apply_result(res);
        self.render();
    }

    fn apply_result(&mut self, res: QuickLookResult) {
        self.current_path = Some(res.path);
        self.file_name = res.file_name;
        self.size_bytes = res.size_bytes;
        self.modified_str = res.modified_str;
        self.scroll_y = 0.0;
        self.small_icon_bmp = res.small_icon.as_ref().and_then(|ic| self.upload_icon(ic));

        let (target_w, target_h, rendered) = match res.payload {
            QuickLookPayload::Image {
                width,
                height,
                orig_w,
                orig_h,
                bgra,
            } => {
                let bmp = self.upload_bgra(width, height, &bgra);
                let (pw, ph) = self.compute_image_panel_size(orig_w, orig_h);
                match bmp {
                    Some(bitmap) => (
                        pw,
                        ph,
                        RenderedContent::Image {
                            bitmap,
                            orig_w,
                            orig_h,
                        },
                    ),
                    None => (
                        520,
                        320,
                        RenderedContent::Error("Impossibile visualizzare l'immagine.".to_string()),
                    ),
                }
            }
            QuickLookPayload::Text {
                lines,
                truncated,
                language,
            } => {
                let mw = (self.monitor_rect.right - self.monitor_rect.left).max(800);
                let mh = (self.monitor_rect.bottom - self.monitor_rect.top).max(600);
                let pw = ((mw as f32 * 0.56).round() as i32).clamp(620, 860);
                let ph = ((mh as f32 * 0.64).round() as i32).clamp(440, 640);
                (
                    pw,
                    ph,
                    RenderedContent::Text {
                        lines,
                        truncated,
                        language,
                    },
                )
            }
            QuickLookPayload::Info {
                icon,
                is_dir,
                item_count,
                type_label,
            } => {
                let icon_bmp = icon.as_ref().and_then(|ic| self.upload_icon(ic));
                (
                    520,
                    340,
                    RenderedContent::Info {
                        icon_bmp,
                        is_dir,
                        item_count,
                        type_label,
                    },
                )
            }
            QuickLookPayload::Error(msg) => (500, 260, RenderedContent::Error(msg)),
        };

        self.content = rendered;
        self.set_panel_size(target_w, target_h);
    }

    fn compute_image_panel_size(&self, orig_w: u32, orig_h: u32) -> (i32, i32) {
        let mw = (self.monitor_rect.right - self.monitor_rect.left).max(800);
        let mh = (self.monitor_rect.bottom - self.monitor_rect.top).max(600);
        let max_pw = ((mw as f32 * 0.68).round() as i32).clamp(640, 960);
        let max_ph = ((mh as f32 * 0.72).round() as i32).clamp(460, 720);
        let pad_w = 32;
        let pad_h = HEADER_H as i32 + 32;

        let max_img_w = (max_pw - pad_w).max(200) as f32;
        let max_img_h = (max_ph - pad_h).max(200) as f32;
        let ow = orig_w.max(1) as f32;
        let oh = orig_h.max(1) as f32;
        let scale = (max_img_w / ow).min(max_img_h / oh).min(1.0);

        let pw = ((ow * scale).round() as i32 + pad_w).clamp(500, max_pw);
        let ph = ((oh * scale).round() as i32 + pad_h).clamp(360, max_ph);
        (pw, ph)
    }

    fn set_panel_size(&mut self, pw: i32, ph: i32) {
        if self.panel_w != pw || self.panel_h != ph {
            self.panel_w = pw;
            self.panel_h = ph;
            self.surface = None;
        }
        let mw = self.monitor_rect.right - self.monitor_rect.left;
        let mh = self.monitor_rect.bottom - self.monitor_rect.top;
        let win_w = self.panel_w + SHADOW_PAD * 2;
        let win_h = self.panel_h + SHADOW_PAD * 2;
        self.pos_x = self.monitor_rect.left + (mw - win_w) / 2;
        self.pos_y = self.monitor_rect.top + (mh - win_h) / 2;
    }

    fn upload_icon(&self, icon: &IconData) -> Option<ID2D1Bitmap> {
        self.upload_bgra(icon.width, icon.height, &icon.bgra)
    }

    fn upload_bgra(&self, width: u32, height: u32, bgra: &[u8]) -> Option<ID2D1Bitmap> {
        if width == 0 || height == 0 || bgra.len() < (width * height * 4) as usize {
            return None;
        }
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        unsafe {
            self.rt
                .CreateBitmap(
                    D2D_SIZE_U { width, height },
                    Some(bgra.as_ptr() as *const std::ffi::c_void),
                    width * 4,
                    &props,
                )
                .ok()
        }
    }

    fn start_anim(&mut self) {
        if !self.anim_running {
            self.anim_running = true;
            unsafe {
                SetTimer(self.hwnd, TIMER_ANIM, 16, None);
            }
        }
    }

    fn stop_anim(&mut self) {
        if self.anim_running {
            self.anim_running = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_ANIM);
            }
        }
    }

    fn on_anim_tick(&mut self) {
        if self.closing {
            self.anim_t = (self.anim_t - 0.22).max(0.0);
            if self.anim_t <= 0.001 {
                self.stop_anim();
                self.visible = false;
                self.closing = false;
                self.surface = None;
                self.content = RenderedContent::Loading;
                self.small_icon_bmp = None;
                self.current_path = None;
                self.hover = HoverTarget::None;
                self.cursor_local = None;
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
                trim_working_set();
                return;
            }
        } else {
            self.anim_t = (self.anim_t + 0.16).min(1.0);
            if self.anim_t >= 0.999 {
                self.anim_t = 1.0;
                self.stop_anim();
            }
        }
        self.render();
    }

    fn text_viewport_height(&self) -> f32 {
        let footer = match &self.content {
            RenderedContent::Text {
                truncated: true, ..
            } => 28.0,
            _ => 0.0,
        };
        (self.panel_h as f32 - HEADER_H - 24.0 - footer).max(60.0)
    }

    fn max_scroll_y(&self) -> f32 {
        match &self.content {
            RenderedContent::Text { lines, .. } => {
                let total_h = lines.len() as f32 * LINE_H + 16.0;
                (total_h - self.text_viewport_height()).max(0.0)
            }
            _ => 0.0,
        }
    }

    fn on_mouse_wheel(&mut self, delta: i16) {
        let max_s = self.max_scroll_y();
        if max_s <= 0.0 {
            return;
        }
        let step = -(delta as f32 / 120.0) * (LINE_H * 3.5);
        let next = (self.scroll_y + step).clamp(0.0, max_s);
        if (next - self.scroll_y).abs() > 0.1 {
            self.scroll_y = next;
            self.render();
        }
    }

    fn hit_rect(r: D2D_RECT_F, x: f32, y: f32) -> bool {
        x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        if !self.tracking_mouse {
            self.tracking_mouse = true;
            unsafe {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
        }
        let fx = x as f32;
        let fy = y as f32;
        let prev_cur = self.cursor_local;
        self.cursor_local = Some((fx, fy));

        if self.dragging_scrollbar {
            let track = self.scrollbar_track_rect;
            let thumb_h = (self.scrollbar_thumb_rect.bottom - self.scrollbar_thumb_rect.top).max(16.0);
            let travel = (track.bottom - track.top - thumb_h).max(1.0);
            let frac = ((fy - track.top - self.drag_scroll_offset) / travel).clamp(0.0, 1.0);
            self.scroll_y = frac * self.max_scroll_y();
            self.render();
            return;
        }

        let new_hover = if Self::hit_rect(self.close_btn_rect, fx, fy) {
            HoverTarget::CloseBtn
        } else if Self::hit_rect(self.open_btn_rect, fx, fy) {
            HoverTarget::OpenBtn
        } else {
            HoverTarget::None
        };

        let scfg = global_surface_cfg();
        let spec_moved = scfg.mode == SurfaceMode::LiquidGlass
            && scfg.cursor_specular
            && prev_cur
                .map(|(px, py)| (px - fx).abs() + (py - fy).abs() >= 4.0)
                .unwrap_or(true);
        if new_hover != self.hover || spec_moved {
            self.hover = new_hover;
            self.render();
        }
    }

    fn on_mouse_leave(&mut self) {
        self.tracking_mouse = false;
        self.cursor_local = None;
        if self.hover != HoverTarget::None {
            self.hover = HoverTarget::None;
        }
        if self.visible && !self.closing {
            self.render();
        }
    }

    fn on_lbutton_down(&mut self, x: i32, y: i32) {
        let fx = x as f32;
        let fy = y as f32;
        if self.max_scroll_y() > 0.0 && Self::hit_rect(self.scrollbar_track_rect, fx, fy) {
            self.dragging_scrollbar = true;
            if Self::hit_rect(self.scrollbar_thumb_rect, fx, fy) {
                self.drag_scroll_offset = fy - self.scrollbar_thumb_rect.top;
            } else {
                let thumb_h =
                    (self.scrollbar_thumb_rect.bottom - self.scrollbar_thumb_rect.top).max(16.0);
                self.drag_scroll_offset = thumb_h * 0.5;
                let track = self.scrollbar_track_rect;
                let travel = (track.bottom - track.top - thumb_h).max(1.0);
                let frac = ((fy - track.top - self.drag_scroll_offset) / travel).clamp(0.0, 1.0);
                self.scroll_y = frac * self.max_scroll_y();
                self.render();
            }
            unsafe {
                SetCapture(self.hwnd);
            }
        }
    }

    fn on_lbutton_up(&mut self, x: i32, y: i32) {
        if self.dragging_scrollbar {
            self.dragging_scrollbar = false;
            unsafe {
                let _ = ReleaseCapture();
            }
            return;
        }
        let fx = x as f32;
        let fy = y as f32;
        if Self::hit_rect(self.close_btn_rect, fx, fy) {
            self.hide();
        } else if Self::hit_rect(self.open_btn_rect, fx, fy) {
            self.open_current_with_default();
        }
    }

    fn metadata_subtitle(&self) -> String {
        match &self.content {
            RenderedContent::Loading => "Caricamento...".to_string(),
            RenderedContent::Image { orig_w, orig_h, .. } => {
                format!("{} × {}  ·  {}", orig_w, orig_h, format_file_size(self.size_bytes))
            }
            RenderedContent::Text {
                lines, language, ..
            } => format!(
                "{}  ·  {}  ·  {} righe",
                language,
                format_file_size(self.size_bytes),
                lines.len()
            ),
            RenderedContent::Info {
                is_dir,
                item_count,
                type_label,
                ..
            } => {
                if *is_dir {
                    match item_count {
                        Some((n, true)) => format!("{}  ·  {}+ elementi", type_label, n),
                        Some((1, false)) => format!("{}  ·  1 elemento", type_label),
                        Some((n, false)) => format!("{}  ·  {} elementi", type_label, n),
                        None => type_label.clone(),
                    }
                } else {
                    format!("{}  ·  {}", type_label, format_file_size(self.size_bytes))
                }
            }
            RenderedContent::Error(_) => "Anteprima non disponibile".to_string(),
        }
    }

    fn render(&mut self) {
        if !self.visible {
            return;
        }
        let win_w = self.panel_w + SHADOW_PAD * 2;
        let win_h = self.panel_h + SHADOW_PAD * 2;

        let recreate = self
            .surface
            .as_ref()
            .map(|s| s.width != win_w || s.height != win_h)
            .unwrap_or(true);
        if recreate {
            self.surface = LayeredSurface::new(win_w, win_h).ok();
        }
        {
            let Some(surf) = self.surface.as_mut() else {
                return;
            };
            surf.clear_transparent();
            if surf.bind(&self.rt).is_err() {
                return;
            }
        }

        // Smooth cubic ease-out scale on open/close
        let ease = 1.0 - (1.0 - self.anim_t).powi(3);
        let scale = 0.94 + 0.06 * ease;
        let pw = (self.panel_w as f32) * scale;
        let ph = (self.panel_h as f32) * scale;
        let ox = (win_w as f32 - pw) * 0.5;
        let oy = (win_h as f32 - ph) * 0.5 + (1.0 - ease) * 10.0;

        let (ar, ag, ab) = self.accent.rgb();
        let accent_is_light = (0.299 * ar + 0.587 * ag + 0.114 * ab) > 0.62;
        let subtitle = self.metadata_subtitle();

        // Precompute header button hit rects (8px grid)
        let close_sz = 28.0;
        let close_r = D2D_RECT_F {
            left: ox + pw - 16.0 - close_sz,
            top: oy + (HEADER_H - close_sz) * 0.5,
            right: ox + pw - 16.0,
            bottom: oy + (HEADER_H + close_sz) * 0.5,
        };
        let open_w = 78.0;
        let open_h = 28.0;
        let open_r = D2D_RECT_F {
            left: close_r.left - 8.0 - open_w,
            top: oy + (HEADER_H - open_h) * 0.5,
            right: close_r.left - 8.0,
            bottom: oy + (HEADER_H + open_h) * 0.5,
        };
        self.close_btn_rect = close_r;
        self.open_btn_rect = open_r;
        self.scrollbar_track_rect = D2D_RECT_F::default();
        self.scrollbar_thumb_rect = D2D_RECT_F::default();

        unsafe {
            let rt = &self.rt;
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            let panel_rect = D2D_RECT_F {
                left: ox + 0.5,
                top: oy + 0.5,
                right: ox + pw - 0.5,
                bottom: oy + ph - 0.5,
            };

            draw_surface(
                rt,
                Some(&self.d2d_factory),
                &SurfaceSpec {
                    rect: panel_rect,
                    radius: CORNER_R,
                    screen_rect: RECT {
                        left: self.pos_x + ox.round() as i32,
                        top: self.pos_y + oy.round() as i32,
                        right: self.pos_x + (ox + pw).round() as i32,
                        bottom: self.pos_y + (oy + ph).round() as i32,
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

            let Ok(text_b) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.96,
                    g: 0.97,
                    b: 1.0,
                    a: 0.96 * ease,
                },
                None,
            ) else {
                let _ = rt.EndDraw(None, None);
                return;
            };
            let Ok(muted_b) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.72,
                    g: 0.76,
                    b: 0.84,
                    a: 0.84 * ease,
                },
                None,
            ) else {
                let _ = rt.EndDraw(None, None);
                return;
            };
            let Ok(dim_b) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.56,
                    g: 0.61,
                    b: 0.70,
                    a: 0.68 * ease,
                },
                None,
            ) else {
                let _ = rt.EndDraw(None, None);
                return;
            };
            let Ok(divider_b) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.09 * ease,
                },
                None,
            ) else {
                let _ = rt.EndDraw(None, None);
                return;
            };
            let Ok(stage_b) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.02,
                    g: 0.03,
                    b: 0.05,
                    a: 0.34 * ease,
                },
                None,
            ) else {
                let _ = rt.EndDraw(None, None);
                return;
            };

            // Header: small icon + filename + metadata
            let mut text_left = ox + 16.0;
            if let Some(ic) = &self.small_icon_bmp {
                let ic_r = D2D_RECT_F {
                    left: text_left,
                    top: oy + (HEADER_H - 22.0) * 0.5,
                    right: text_left + 22.0,
                    bottom: oy + (HEADER_H + 22.0) * 0.5,
                };
                rt.DrawBitmap(
                    ic,
                    Some(&ic_r),
                    ease,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
                text_left += 30.0;
            }
            let text_right = (open_r.left - 12.0).max(text_left + 40.0);

            let name_w = encode_wide(&self.file_name);
            rt.DrawText(
                &name_w,
                &self.title_fmt,
                &D2D_RECT_F {
                    left: text_left,
                    top: oy + 6.0,
                    right: text_right,
                    bottom: oy + 28.0,
                },
                &text_b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            let meta_w = encode_wide(&subtitle);
            rt.DrawText(
                &meta_w,
                &self.meta_fmt,
                &D2D_RECT_F {
                    left: text_left,
                    top: oy + 26.0,
                    right: text_right,
                    bottom: oy + 44.0,
                },
                &muted_b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );

            // "Apri" pill button
            let open_alpha = if self.hover == HoverTarget::OpenBtn {
                0.96
            } else {
                0.82
            };
            if let Ok(open_bg) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: ar,
                    g: ag,
                    b: ab,
                    a: open_alpha * ease,
                },
                None,
            ) {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: open_r,
                        radiusX: 8.0,
                        radiusY: 8.0,
                    },
                    &open_bg,
                );
            }
            let on_accent = if accent_is_light {
                D2D1_COLOR_F {
                    r: 0.08,
                    g: 0.10,
                    b: 0.14,
                    a: 0.96 * ease,
                }
            } else {
                D2D1_COLOR_F {
                    r: 0.98,
                    g: 0.99,
                    b: 1.0,
                    a: 0.98 * ease,
                }
            };
            if let Ok(open_fg) = rt.CreateSolidColorBrush(&on_accent, None) {
                let lbl = encode_wide("Apri ↵");
                rt.DrawText(
                    &lbl,
                    &self.btn_fmt,
                    &open_r,
                    &open_fg,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            // Close circle button
            let close_bg_a = if self.hover == HoverTarget::CloseBtn {
                0.20
            } else {
                0.08
            };
            if let Ok(cbg) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: close_bg_a * ease,
                },
                None,
            ) {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: (close_r.left + close_r.right) * 0.5,
                            y: (close_r.top + close_r.bottom) * 0.5,
                        },
                        radiusX: close_sz * 0.5,
                        radiusY: close_sz * 0.5,
                    },
                    &cbg,
                );
            }
            let cx = (close_r.left + close_r.right) * 0.5;
            let cy = (close_r.top + close_r.bottom) * 0.5;
            let d = 4.5;
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - d,
                    y: cy - d,
                },
                D2D_POINT_2F {
                    x: cx + d,
                    y: cy + d,
                },
                &text_b,
                1.4,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx + d,
                    y: cy - d,
                },
                D2D_POINT_2F {
                    x: cx - d,
                    y: cy + d,
                },
                &text_b,
                1.4,
                None,
            );

            // Header separator
            rt.DrawLine(
                D2D_POINT_2F {
                    x: ox + 12.0,
                    y: oy + HEADER_H,
                },
                D2D_POINT_2F {
                    x: ox + pw - 12.0,
                    y: oy + HEADER_H,
                },
                &divider_b,
                1.0,
                None,
            );

            // Main content area
            let content_r = D2D_RECT_F {
                left: ox + 16.0,
                top: oy + HEADER_H + 12.0,
                right: ox + pw - 16.0,
                bottom: oy + ph - 16.0,
            };

            match &self.content {
                RenderedContent::Loading => {
                    let lbl = encode_wide("Caricamento anteprima...");
                    rt.DrawText(
                        &lbl,
                        &self.center_muted_fmt,
                        &content_r,
                        &muted_b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                RenderedContent::Image {
                    bitmap,
                    orig_w,
                    orig_h,
                } => {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: content_r,
                            radiusX: 12.0,
                            radiusY: 12.0,
                        },
                        &stage_b,
                    );
                    let vw = (content_r.right - content_r.left - 16.0).max(1.0);
                    let vh = (content_r.bottom - content_r.top - 16.0).max(1.0);
                    let iw = (*orig_w).max(1) as f32;
                    let ih = (*orig_h).max(1) as f32;
                    let sc = (vw / iw).min(vh / ih);
                    let dw = iw * sc;
                    let dh = ih * sc;
                    let dst = D2D_RECT_F {
                        left: content_r.left + (content_r.right - content_r.left - dw) * 0.5,
                        top: content_r.top + (content_r.bottom - content_r.top - dh) * 0.5,
                        right: content_r.left + (content_r.right - content_r.left + dw) * 0.5,
                        bottom: content_r.top + (content_r.bottom - content_r.top + dh) * 0.5,
                    };
                    rt.DrawBitmap(
                        bitmap,
                        Some(&dst),
                        ease,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                }
                RenderedContent::Text {
                    lines, truncated, ..
                } => {
                    let footer_h = if *truncated { 26.0 } else { 0.0 };
                    let code_box = D2D_RECT_F {
                        left: content_r.left,
                        top: content_r.top,
                        right: content_r.right,
                        bottom: (content_r.bottom - footer_h).max(content_r.top + 40.0),
                    };
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: code_box,
                            radiusX: 12.0,
                            radiusY: 12.0,
                        },
                        &stage_b,
                    );
                    rt.DrawLine(
                        D2D_POINT_2F {
                            x: code_box.left + GUTTER_W,
                            y: code_box.top + 6.0,
                        },
                        D2D_POINT_2F {
                            x: code_box.left + GUTTER_W,
                            y: code_box.bottom - 6.0,
                        },
                        &divider_b,
                        1.0,
                        None,
                    );

                    // Draw ONLY visible lines: O(visible_lines) per frame!
                    rt.PushAxisAlignedClip(&code_box, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    let inner_top = code_box.top + 8.0;
                    let vp_h = (code_box.bottom - code_box.top).max(1.0);
                    let first_line = ((self.scroll_y - 8.0).max(0.0) / LINE_H).floor() as usize;
                    let visible_count = (vp_h / LINE_H).ceil() as usize + 2;
                    let end_line = (first_line + visible_count).min(lines.len());
                    let text_right_edge = code_box.right - 16.0;

                    for i in first_line..end_line {
                        let y = inner_top + (i as f32) * LINE_H - self.scroll_y;
                        let num_str = (i + 1).to_string();
                        let num_w = encode_wide(&num_str);
                        rt.DrawText(
                            &num_w,
                            &self.line_num_fmt,
                            &D2D_RECT_F {
                                left: code_box.left + 4.0,
                                top: y + 1.0,
                                right: code_box.left + GUTTER_W - 8.0,
                                bottom: y + LINE_H,
                            },
                            &dim_b,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        if !lines[i].is_empty() {
                            let line_w = encode_wide(&lines[i]);
                            rt.DrawText(
                                &line_w,
                                &self.code_fmt,
                                &D2D_RECT_F {
                                    left: code_box.left + GUTTER_W + 10.0,
                                    top: y,
                                    right: text_right_edge,
                                    bottom: y + LINE_H + 2.0,
                                },
                                &text_b,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                    rt.PopAxisAlignedClip();

                    // Vertical scrollbar if content overflows
                    let max_s = self.max_scroll_y();
                    if max_s > 1.0 {
                        let track = D2D_RECT_F {
                            left: code_box.right - SCROLLBAR_W - 4.0,
                            top: code_box.top + 8.0,
                            right: code_box.right - 4.0,
                            bottom: code_box.bottom - 8.0,
                        };
                        let track_h = (track.bottom - track.top).max(20.0);
                        let total_h = lines.len() as f32 * LINE_H + 16.0;
                        let thumb_h = ((vp_h / total_h) * track_h).clamp(24.0, track_h);
                        let ratio = (self.scroll_y / max_s).clamp(0.0, 1.0);
                        let thumb_y = track.top + ratio * (track_h - thumb_h);
                        let thumb = D2D_RECT_F {
                            left: track.left,
                            top: thumb_y,
                            right: track.right,
                            bottom: thumb_y + thumb_h,
                        };
                        self.scrollbar_track_rect = D2D_RECT_F {
                            left: track.left - 6.0,
                            top: track.top,
                            right: track.right + 4.0,
                            bottom: track.bottom,
                        };
                        self.scrollbar_thumb_rect = thumb;

                        if let Ok(sb) = rt.CreateSolidColorBrush(
                            &D2D1_COLOR_F {
                                r: 1.0,
                                g: 1.0,
                                b: 1.0,
                                a: 0.28 * ease,
                            },
                            None,
                        ) {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: thumb,
                                    radiusX: SCROLLBAR_W * 0.5,
                                    radiusY: SCROLLBAR_W * 0.5,
                                },
                                &sb,
                            );
                        }
                    }

                    if *truncated {
                        let note = encode_wide(
                            "Anteprima parziale (file grande) · premi Invio per aprirlo completo",
                        );
                        rt.DrawText(
                            &note,
                            &self.center_muted_fmt,
                            &D2D_RECT_F {
                                left: content_r.left,
                                top: code_box.bottom + 4.0,
                                right: content_r.right,
                                bottom: content_r.bottom,
                            },
                            &dim_b,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
                RenderedContent::Info {
                    icon_bmp,
                    is_dir,
                    item_count,
                    type_label,
                } => {
                    let mid_x = (content_r.left + content_r.right) * 0.5;
                    let icon_box = D2D_RECT_F {
                        left: mid_x - 48.0,
                        top: content_r.top + 8.0,
                        right: mid_x + 48.0,
                        bottom: content_r.top + 104.0,
                    };
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: icon_box,
                            radiusX: 16.0,
                            radiusY: 16.0,
                        },
                        &stage_b,
                    );
                    if let Some(bmp) = icon_bmp {
                        let pad = 12.0;
                        rt.DrawBitmap(
                            bmp,
                            Some(&D2D_RECT_F {
                                left: icon_box.left + pad,
                                top: icon_box.top + pad,
                                right: icon_box.right - pad,
                                bottom: icon_box.bottom - pad,
                            }),
                            ease,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }

                    let title_w = encode_wide(&self.file_name);
                    rt.DrawText(
                        &title_w,
                        &self.info_title_fmt,
                        &D2D_RECT_F {
                            left: content_r.left + 12.0,
                            top: icon_box.bottom + 12.0,
                            right: content_r.right - 12.0,
                            bottom: icon_box.bottom + 38.0,
                        },
                        &text_b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    let size_or_items = if *is_dir {
                        match item_count {
                            Some((n, true)) => format!("{}+ elementi", n),
                            Some((1, false)) => "1 elemento".to_string(),
                            Some((n, false)) => format!("{} elementi", n),
                            None => "—".to_string(),
                        }
                    } else {
                        format_file_size(self.size_bytes)
                    };
                    let path_disp = self
                        .current_path
                        .as_ref()
                        .and_then(|p| p.parent())
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_default();

                    let rows = [
                        ("Tipo", type_label.as_str()),
                        (
                            if *is_dir { "Contenuto" } else { "Dimensione" },
                            size_or_items.as_str(),
                        ),
                        ("Modificato", self.modified_str.as_str()),
                        ("Percorso", path_disp.as_str()),
                    ];

                    let mut ry = icon_box.bottom + 48.0;
                    let split_x = content_r.left + 120.0;
                    for (k, v) in rows {
                        if v.is_empty() {
                            continue;
                        }
                        let kw = encode_wide(k);
                        let vw = encode_wide(v);
                        rt.DrawText(
                            &kw,
                            &self.info_label_fmt,
                            &D2D_RECT_F {
                                left: content_r.left,
                                top: ry,
                                right: split_x - 12.0,
                                bottom: ry + 22.0,
                            },
                            &dim_b,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        rt.DrawText(
                            &vw,
                            &self.info_val_fmt,
                            &D2D_RECT_F {
                                left: split_x,
                                top: ry,
                                right: content_r.right - 8.0,
                                bottom: ry + 22.0,
                            },
                            &muted_b,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        ry += 24.0;
                    }
                }
                RenderedContent::Error(msg) => {
                    let mw = encode_wide(msg);
                    rt.DrawText(
                        &mw,
                        &self.center_muted_fmt,
                        &content_r,
                        &muted_b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            let _ = rt.EndDraw(None, None);
        }

        if let Some(surf) = &self.surface {
            surf.present(self.hwnd, self.pos_x, self.pos_y);
        }
    }
}

fn encode_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().collect()
}

unsafe extern "system" fn quicklook_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut QuickLookWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ql = &mut *ptr;

    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_TIMER => {
            if wparam.0 == TIMER_ANIM {
                ql.on_anim_tick();
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            ql.on_mouse_wheel(delta);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            ql.on_mouse_move(x, y);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            ql.on_mouse_leave();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            ql.on_lbutton_down(x, y);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            ql.on_lbutton_up(x, y);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
