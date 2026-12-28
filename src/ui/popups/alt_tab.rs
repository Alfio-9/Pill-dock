use crate::core::config::{AccentColor, AltTabConfig, AltTabStyle, BackgroundStyle};
use crate::core::icons::IconCache;
use crate::core::layered::trim_working_set;
use crate::core::win_utils::{activate_window_cross_desktop, BusyGuard};
use crate::system::windows_tracker::{enumerate_running_windows_ex, RunningWindow};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{w, GUID};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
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
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, IsIconic, KillTimer, LoadCursorW,
    PostMessageW, RegisterClassW, SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, CREATESTRUCTW, GWLP_USERDATA, HWND_TOPMOST, IDC_HAND, LWA_ALPHA,
    LWA_COLORKEY, SC_CLOSE, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE, WM_APP, WM_CLOSE,
    WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_PAINT, WM_SYSCOMMAND, WM_TIMER,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

/// Magic chroma-key color (`RGB(1, 1, 1)`) made 100% transparent by `LWA_COLORKEY`
/// so cards & DWM live previews float directly over the desktop with zero dark box behind them!
const CHROMA_KEY_COLORREF: u32 = 0x00010101;
const CHROMA_KEY_F: f32 = 1.0 / 255.0;
const DWMWA_COLOR_NONE_VAL: u32 = 0xFFFFFFFE;

pub const WM_ALT_TAB_STEP: u32 = WM_APP + 60;
pub const WM_ALT_TAB_COMMIT: u32 = WM_APP + 61;
pub const WM_ALT_TAB_CANCEL: u32 = WM_APP + 62;
pub const WM_ALT_TAB_DIR: u32 = WM_APP + 63;

const TIMER_ALT_TAB_ANIM: usize = 71;
const HEADER_H: i32 = 34;
const FOOTER_H: i32 = 44;
const CARD_GAP: i32 = 16;
const OUTER_PAD: i32 = 14;
const CLOSE_BTN_SIZE: f32 = 20.0;
const MAX_CARDS: usize = 12;

pub static ALT_TAB_OPEN: AtomicBool = AtomicBool::new(false);
static ALT_TAB_BUSY: AtomicBool = AtomicBool::new(false);

struct SwitchCard {
    win: RunningWindow,
    is_minimized: bool,
    desktop_badge: Option<String>,
    thumb_id: isize,
    rect: RECT,
    close_rect: D2D_RECT_F,
    opacity: f32,
    visible: bool,
    z_order: i32,
}

pub struct AltTabWindow {
    pub hwnd: HWND,
    d2d_factory: ID2D1Factory,
    title_fmt: IDWriteTextFormat,
    active_title_fmt: IDWriteTextFormat,
    hint_fmt: IDWriteTextFormat,
    render_target: Option<ID2D1HwndRenderTarget>,
    icon_cache: IconCache,
    bitmap_cache: HashMap<String, ID2D1Bitmap>,

    cards: Vec<SwitchCard>,
    selected: usize,
    anim_pos: f32,
    anim_running: bool,
    hovered_card: Option<usize>,
    hovered_close: Option<usize>,

    style: AltTabStyle,
    cols: usize,
    card_w: i32,
    card_h: i32,
    width: i32,
    height: i32,
    visible: bool,
    opened_by_touchpad: bool,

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
                12.5,
                w!("it-IT"),
            )?;
            let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            f
        };
        let active_title_fmt = unsafe {
            let f = dwrite_factory.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                14.0,
                w!("it-IT"),
            )?;
            let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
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
            active_title_fmt,
            hint_fmt,
            render_target: None,
            icon_cache: IconCache::new(),
            bitmap_cache: HashMap::new(),
            cards: Vec::new(),
            selected: 0,
            anim_pos: 0.0,
            anim_running: false,
            hovered_card: None,
            hovered_close: None,
            style: AltTabStyle::Panorama,
            cols: 4,
            card_w: 310,
            card_h: 206,
            width: 960,
            height: 400,
            visible: false,
            opened_by_touchpad: false,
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
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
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

            let corner_pref = DWMWCP_DONOTROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner_pref as *const _ as *const std::ffi::c_void,
                std::mem::size_of_val(&corner_pref) as u32,
            );
            let no_border = COLORREF(DWMWA_COLOR_NONE_VAL);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &no_border as *const _ as *const std::ffi::c_void,
                std::mem::size_of_val(&no_border) as u32,
            );
            let _ = SetLayeredWindowAttributes(
                hwnd,
                COLORREF(CHROMA_KEY_COLORREF),
                255,
                LWA_COLORKEY,
            );
        }

        Ok(win)
    }

    #[allow(dead_code)]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn set_touchpad_mode(&mut self, from_touchpad: bool) {
        self.opened_by_touchpad = from_touchpad;
    }

    /// Failsafe polled periodically: if the switcher is visible via keyboard Alt+Tab
    /// and Alt is no longer held, commits the selection so the switcher can never get stuck open.
    pub fn poll_alt_released(&mut self) {
        if !self.visible {
            ALT_TAB_OPEN.store(false, Ordering::Release);
            self.opened_by_touchpad = false;
            return;
        }
        if self.opened_by_touchpad {
            return;
        }
        let alt_down = unsafe { (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 };
        if !alt_down {
            self.commit();
        }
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
        self.style = cfg.style;
        self.bg_style = cfg.bg_style;
        self.bg_style_end = cfg.bg_style_end;
        self.bg_opacity = cfg.bg_opacity.clamp(0.65, 0.96);
        self.live_previews = cfg.live_previews;
        self.show_close_btn = cfg.show_close_btn;
        self.monitor_rect = monitor_rect;

        if !self.visible {
            let mut running =
                enumerate_running_windows_ex(ignore_hwnds, cfg.show_all_desktops);
            // Order: current-desktop windows first (focused at index 0), then other virtual desktops.
            if cfg.show_all_desktops {
                let (mut curr, others): (Vec<_>, Vec<_>) =
                    running.into_iter().partition(|w| w.on_current_desktop);
                curr.extend(others);
                running = curr;
            }
            if let Some(fg_idx) = running.iter().position(|w| w.is_focused) {
                if fg_idx > 0 {
                    let fg_win = running.remove(fg_idx);
                    running.insert(0, fg_win);
                }
            }
            running.truncate(MAX_CARDS);
            if running.is_empty() {
                return;
            }
            self.cols = cfg.max_columns.clamp(3, 5);
            self.card_w = cfg.card_width.clamp(240, 440);
            self.card_h = ((self.card_w as f32) * 0.66).round() as i32;
            self.selected = if running.len() > 1 {
                if reverse {
                    running.len() - 1
                } else {
                    1
                }
            } else {
                0
            };
            self.anim_pos = self.selected as f32;
            self.rebuild_cards(running);
            self.show_window();
        } else if !self.cards.is_empty() {
            let n = self.cards.len();
            self.selected = if reverse {
                (self.selected + n - 1) % n
            } else {
                (self.selected + 1) % n
            };
            self.on_selection_changed();
        }
    }

    /// Moves selection with arrow keys (`dx` in -1..=1, `dy` in -1..=1).
    pub fn move_selection(&mut self, dx: isize, dy: isize) {
        if !self.visible || self.cards.is_empty() {
            return;
        }
        let n = self.cards.len() as isize;
        let next = match self.style {
            AltTabStyle::Grid => {
                let cols = self.cols.max(1) as isize;
                (self.selected as isize + dx + dy * cols).rem_euclid(n) as usize
            }
            AltTabStyle::Panorama | AltTabStyle::Helix => {
                let step = if dx != 0 { dx } else { dy };
                (self.selected as isize + step).rem_euclid(n) as usize
            }
        };
        self.selected = next;
        self.on_selection_changed();
    }

    fn on_selection_changed(&mut self) {
        if matches!(self.style, AltTabStyle::Panorama | AltTabStyle::Helix) {
            self.compute_card_rects();
            if self.live_previews {
                // Re-register in back-to-front Z-order so the active card stays on top of neighbors
                self.unregister_thumbnails();
                self.register_thumbnails();
            }
            self.start_anim();
        } else {
            self.request_repaint();
        }
    }

    fn start_anim(&mut self) {
        if !self.anim_running && !self.hwnd.0.is_null() {
            unsafe {
                SetTimer(self.hwnd, TIMER_ALT_TAB_ANIM, 16, None);
            }
            self.anim_running = true;
        }
    }

    fn stop_anim(&mut self) {
        if self.anim_running && !self.hwnd.0.is_null() {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_ALT_TAB_ANIM);
            }
            self.anim_running = false;
        }
    }

    fn tick_anim(&mut self) {
        if !self.visible || self.cards.is_empty() {
            self.stop_anim();
            return;
        }
        let n = self.cards.len() as f32;
        let target = self.selected as f32;
        // Shortest circular delta so wrap-around glides smoothly too
        let mut diff = target - self.anim_pos;
        if diff > n * 0.5 {
            diff -= n;
        } else if diff < -n * 0.5 {
            diff += n;
        }

        if diff.abs() < 0.008 {
            self.anim_pos = target;
            self.stop_anim();
        } else {
            self.anim_pos = (self.anim_pos + diff * 0.28).rem_euclid(n);
        }

        self.compute_card_rects();
        if self.live_previews {
            self.update_thumbnail_positions();
        }
        self.request_repaint();
    }

    /// Activates the currently selected window and closes the switcher.
    pub fn commit(&mut self) {
        if !self.visible {
            return;
        }
        let target = self
            .cards
            .get(self.selected)
            .map(|c| (c.win.hwnd, c.win.on_current_desktop));
        self.hide();
        if let Some((hwnd, on_current_desktop)) = target {
            activate_window_cross_desktop(hwnd, on_current_desktop);
        }
    }

    /// Closes the switcher without changing the active window.
    pub fn cancel(&mut self) {
        self.hide();
    }

    pub fn hide(&mut self) {
        self.stop_anim();
        self.unregister_thumbnails();
        self.cards.clear();
        self.bitmap_cache.clear();
        self.bitmap_cache.shrink_to_fit();
        self.icon_cache.clear();
        self.hovered_card = None;
        self.hovered_close = None;
        self.opened_by_touchpad = false;
        ALT_TAB_OPEN.store(false, Ordering::Release);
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

        let mon_w = (self.monitor_rect.right - self.monitor_rect.left).max(800);
        let mon_h = (self.monitor_rect.bottom - self.monitor_rect.top).max(600);
        let count = running.len();

        match self.style {
            AltTabStyle::Grid => {
                let cols = self.cols.min(count).max(1);
                let rows = count.div_ceil(cols);
                // Clamp card size so the grid always fits comfortably inside 90% of the monitor
                let max_w = ((mon_w as f32 * 0.90) as i32 - OUTER_PAD * 2 - (cols as i32 - 1) * CARD_GAP)
                    / cols as i32;
                let max_h = ((mon_h as f32 * 0.84) as i32 - OUTER_PAD * 2 - (rows as i32 - 1) * CARD_GAP)
                    / rows as i32;
                let eff_w = self.card_w.min(max_w.max(200));
                let eff_h = ((eff_w as f32) * 0.66).round() as i32;
                let eff_h = eff_h.min(max_h.max(132));
                let eff_w = ((eff_h as f32) / 0.66).round() as i32;
                self.card_w = eff_w;
                self.card_h = eff_h;

                self.width = OUTER_PAD * 2 + cols as i32 * self.card_w + (cols as i32 - 1) * CARD_GAP;
                self.height =
                    OUTER_PAD * 2 + rows as i32 * self.card_h + (rows as i32 - 1) * CARD_GAP;
            }
            AltTabStyle::Panorama => {
                let target_w = ((self.card_w as f32 * 3.15).round() as i32)
                    .clamp(780, (mon_w as f32 * 0.86) as i32);
                let hero_h = ((self.card_h as f32 * 1.42).round() as i32)
                    .clamp(220, (mon_h as f32 * 0.56) as i32);
                self.width = target_w;
                self.height = hero_h + OUTER_PAD * 2 + FOOTER_H + 34;
            }
            AltTabStyle::Helix => {
                let target_w = ((self.card_w as f32 * 3.25).round() as i32)
                    .clamp(820, (mon_w as f32 * 0.86) as i32);
                let target_h = ((self.card_h as f32 * 2.25).round() as i32)
                    .clamp(420, (mon_h as f32 * 0.78) as i32);
                self.width = target_w;
                self.height = target_h;
            }
        }

        let badges = assign_desktop_labels(&running);
        for (w, desktop_badge) in running.into_iter().zip(badges.into_iter()) {
            let is_minimized = unsafe { IsIconic(w.hwnd).as_bool() };
            self.cards.push(SwitchCard {
                win: w,
                is_minimized,
                desktop_badge,
                thumb_id: 0,
                rect: RECT::default(),
                close_rect: D2D_RECT_F::default(),
                opacity: 1.0,
                visible: true,
                z_order: 0,
            });
        }

        self.compute_card_rects();
    }

    fn compute_card_rects(&mut self) {
        let count = self.cards.len();
        if count == 0 {
            return;
        }
        let n_f = count as f32;

        match self.style {
            AltTabStyle::Grid => {
                let cols = self.cols.min(count).max(1);
                for (i, card) in self.cards.iter_mut().enumerate() {
                    let col = (i % cols) as i32;
                    let row = (i / cols) as i32;
                    let x = OUTER_PAD + col * (self.card_w + CARD_GAP);
                    let y = OUTER_PAD + row * (self.card_h + CARD_GAP);
                    card.rect = RECT {
                        left: x,
                        top: y,
                        right: x + self.card_w,
                        bottom: y + self.card_h,
                    };
                    card.opacity = 1.0;
                    card.visible = true;
                    card.z_order = if i == self.selected { 100 } else { i as i32 };
                    card.close_rect = make_close_rect(card.rect);
                }
            }
            AltTabStyle::Panorama => {
                let cx_win = self.width as f32 * 0.5;
                let cy_win = (self.height - FOOTER_H - 12) as f32 * 0.5 + 4.0;
                let hero_w = ((self.card_w as f32) * 1.42).min(self.width as f32 * 0.50);
                let hero_h = (hero_w * 0.65).min((self.height - FOOTER_H - 44) as f32);

                for (i, card) in self.cards.iter_mut().enumerate() {
                    let mut rel = (i as f32) - self.anim_pos;
                    if count > 2 {
                        if rel > n_f * 0.5 {
                            rel -= n_f;
                        } else if rel < -n_f * 0.5 {
                            rel += n_f;
                        }
                    }
                    let dist = rel.abs();
                    if dist > 2.45 {
                        card.visible = false;
                        card.opacity = 0.0;
                        card.z_order = -100;
                        continue;
                    }
                    let scale = (1.0 - dist * 0.21).clamp(0.56, 1.0);
                    let cw = (hero_w * scale).round() as i32;
                    let ch = (hero_h * scale).round() as i32;
                    let spacing = hero_w * 0.86;
                    let cx = cx_win + rel * spacing;
                    let cy = cy_win + dist * 6.0;
                    let left = (cx - cw as f32 * 0.5).round() as i32;
                    let top = (cy - ch as f32 * 0.5).round() as i32;
                    card.rect = RECT {
                        left,
                        top,
                        right: left + cw,
                        bottom: top + ch,
                    };
                    card.opacity = (1.0 - dist * 0.30).clamp(0.28, 1.0);
                    card.visible = true;
                    card.z_order = 1000 - (dist * 100.0).round() as i32;
                    card.close_rect = make_close_rect(card.rect);
                }
            }
            AltTabStyle::Helix => {
                let cx_win = self.width as f32 * 0.5;
                let cy_win = (self.height - FOOTER_H) as f32 * 0.5;
                let hero_w = ((self.card_w as f32) * 1.40).min(self.width as f32 * 0.48);
                let hero_h = (hero_w * 0.64).min((self.height - FOOTER_H - 76) as f32);

                for (i, card) in self.cards.iter_mut().enumerate() {
                    let mut rel = (i as f32) - self.anim_pos;
                    if count > 2 {
                        if rel > n_f * 0.5 {
                            rel -= n_f;
                        } else if rel < -n_f * 0.5 {
                            rel += n_f;
                        }
                    }
                    let dist = rel.abs();
                    if dist > 3.15 {
                        card.visible = false;
                        card.opacity = 0.0;
                        card.z_order = -100;
                        continue;
                    }
                    // Diagonal spiral/helix curve: neighbors fan out left-up and right-down with depth
                    let scale = (1.0 - dist * 0.19).clamp(0.42, 1.0);
                    let cw = (hero_w * scale).round() as i32;
                    let ch = (hero_h * scale).round() as i32;
                    let angle = rel * 0.72;
                    let offset_x = angle.sin() * (self.width as f32 * 0.31) + rel * 44.0;
                    let offset_y = rel * (self.height as f32 * 0.145)
                        - (angle.cos() - 1.0) * 18.0;
                    let cx = cx_win + offset_x;
                    let cy = cy_win + offset_y;
                    let left = (cx - cw as f32 * 0.5).round() as i32;
                    let top = (cy - ch as f32 * 0.5).round() as i32;
                    card.rect = RECT {
                        left,
                        top,
                        right: left + cw,
                        bottom: top + ch,
                    };
                    card.opacity = (1.0 - dist * 0.24).clamp(0.24, 1.0);
                    card.visible = true;
                    card.z_order = 1000 - (dist * 100.0).round() as i32;
                    card.close_rect = make_close_rect(card.rect);
                }
            }
        }
    }

    fn sorted_draw_indices(&self) -> Vec<usize> {
        let mut idxs: Vec<usize> = (0..self.cards.len())
            .filter(|&i| self.cards[i].visible)
            .collect();
        idxs.sort_by_key(|&i| self.cards[i].z_order);
        idxs
    }

    fn show_window(&mut self) {
        let mon_w = self.monitor_rect.right - self.monitor_rect.left;
        let mon_h = self.monitor_rect.bottom - self.monitor_rect.top;
        let x = self.monitor_rect.left + (mon_w - self.width) / 2;
        let y = self.monitor_rect.top + (mon_h - self.height) / 2;

        unsafe {
            // Keep outer container 100% transparent via chroma-key and apply user-configured opacity
            let win_alpha = (self.bg_opacity.clamp(0.65, 0.98) * 255.0).round() as u8;
            let _ = SetLayeredWindowAttributes(
                self.hwnd,
                COLORREF(CHROMA_KEY_COLORREF),
                win_alpha,
                LWA_COLORKEY | LWA_ALPHA,
            );
            let no_border = COLORREF(DWMWA_COLOR_NONE_VAL);
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_BORDER_COLOR,
                &no_border as *const _ as *const std::ffi::c_void,
                std::mem::size_of_val(&no_border) as u32,
            );

            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                self.width,
                self.height,
                SWP_NOACTIVATE,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        self.visible = true;
        ALT_TAB_OPEN.store(true, Ordering::Release);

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
        // Register back-to-front so the active foreground card renders ON TOP of background cards!
        // Note: DWM keeps live cached surfaces even for minimized windows on Windows 11.
        let order = self.sorted_draw_indices();
        unsafe {
            for i in order {
                // Minimized windows on another desktop rarely have a valid DWM live surface;
                // let them fall back cleanly to the centered app icon + status label.
                if !self.cards[i].win.on_current_desktop && self.cards[i].is_minimized {
                    continue;
                }
                if let Ok(tid) = DwmRegisterThumbnail(self.hwnd, self.cards[i].win.hwnd) {
                    let src = DwmQueryThumbnailSourceSize(tid).unwrap_or(SIZE { cx: 0, cy: 0 });
                    if src.cx > 0 && src.cy > 0 {
                        self.cards[i].thumb_id = tid;
                        Self::apply_thumb_props(&self.cards[i], self.style);
                    } else {
                        let _ = DwmUnregisterThumbnail(tid);
                    }
                }
            }
        }
    }

    fn update_thumbnail_positions(&self) {
        unsafe {
            for card in &self.cards {
                if card.thumb_id != 0 {
                    Self::apply_thumb_props(card, self.style);
                }
            }
        }
    }

    unsafe fn apply_thumb_props(card: &SwitchCard, style: AltTabStyle) {
        if !card.visible {
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_VISIBLE,
                fVisible: false.into(),
                ..Default::default()
            };
            let _ = DwmUpdateThumbnailProperties(card.thumb_id, &props);
            return;
        }

        let pad = if style == AltTabStyle::Grid { 8 } else { 6 };
        let top_inset = match style {
            AltTabStyle::Grid => HEADER_H + 2,
            AltTabStyle::Panorama | AltTabStyle::Helix => {
                if card.desktop_badge.is_some() {
                    28
                } else {
                    6
                }
            }
        };
        let avail_l = card.rect.left + pad;
        let avail_t = card.rect.top + top_inset;
        let avail_r = card.rect.right - pad;
        let avail_b = card.rect.bottom - pad;
        let avail_w = (avail_r - avail_l).max(1);
        let avail_h = (avail_b - avail_t).max(1);

        let src_size = DwmQueryThumbnailSourceSize(card.thumb_id).unwrap_or(SIZE {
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
        let op = (card.opacity * 255.0).round().clamp(40.0, 255.0) as u8;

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
            opacity: op,
            fVisible: true.into(),
            fSourceClientAreaOnly: false.into(),
            ..Default::default()
        };
        let _ = DwmUpdateThumbnailProperties(card.thumb_id, &props);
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
        let (c0, c1, _c2, b0, _b1, _sheen, _is_horiz) =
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

        let draw_order = self.sorted_draw_indices();

        unsafe {
            rt.BeginDraw();
            // Clear entire outer window to the chroma-key color so there is ZERO dark box behind cards!
            rt.Clear(Some(&D2D1_COLOR_F {
                r: CHROMA_KEY_F,
                g: CHROMA_KEY_F,
                b: CHROMA_KEY_F,
                a: 1.0,
            }));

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
                    a: 0.92,
                },
                None,
            );
            let close_idle_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.10,
                    g: 0.11,
                    b: 0.14,
                    a: 0.72,
                },
                None,
            );

            for i in draw_order {
                let card = &self.cards[i];
                let is_sel = i == self.selected;
                let is_hov = self.hovered_card == Some(i);
                let op = card.opacity;
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: card.rect.left as f32,
                        top: card.rect.top as f32,
                        right: card.rect.right as f32,
                        bottom: card.rect.bottom as f32,
                    },
                    radiusX: 12.0,
                    radiusY: 12.0,
                };

                // Soft drop shadow behind card in Panorama / Helix for real depth
                if matches!(self.style, AltTabStyle::Panorama | AltTabStyle::Helix) {
                    if let Ok(sh) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 0.0,
                            g: 0.0,
                            b: 0.0,
                            a: if is_sel { 0.44 } else { 0.26 * op },
                        },
                        None,
                    ) {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: rr.rect.left - 4.0,
                                    top: rr.rect.top + 6.0,
                                    right: rr.rect.right + 4.0,
                                    bottom: rr.rect.bottom + 10.0,
                                },
                                radiusX: 14.0,
                                radiusY: 14.0,
                            },
                            &sh,
                        );
                    }
                }

                // Card backing fill
                let fill_color = if self.style == AltTabStyle::Grid {
                    D2D1_COLOR_F {
                        r: c0[0].max(0.085),
                        g: c0[1].max(0.090),
                        b: c0[2].max(0.105),
                        a: 1.0,
                    }
                } else if is_sel {
                    D2D1_COLOR_F {
                        r: c0[0] * 0.65 + ar * 0.18,
                        g: c0[1] * 0.65 + ag * 0.18,
                        b: c0[2] * 0.65 + ab * 0.18,
                        a: 0.94,
                    }
                } else {
                    D2D1_COLOR_F {
                        r: c1[0] * 0.92,
                        g: c1[1] * 0.92,
                        b: c1[2] * 0.92,
                        a: (0.86 * op).clamp(0.25, 0.90),
                    }
                };
                if let Ok(fb) = rt.CreateSolidColorBrush(&fill_color, None) {
                    rt.FillRoundedRectangle(&rr, &fb);
                }

                // Card border (crisp accent/white frame on selected card, subtle rim on others)
                let border_color = if is_sel {
                    D2D1_COLOR_F {
                        r: ar,
                        g: ag,
                        b: ab,
                        a: 0.98,
                    }
                } else {
                    D2D1_COLOR_F {
                        r: b0[0],
                        g: b0[1],
                        b: b0[2],
                        a: if is_hov { 0.45 } else { 0.22 * op },
                    }
                };
                if let Ok(bb) = rt.CreateSolidColorBrush(&border_color, None) {
                    rt.DrawRoundedRectangle(
                        &rr,
                        &bb,
                        if is_sel {
                            if self.style == AltTabStyle::Grid { 2.6 } else { 2.4 }
                        } else if is_hov {
                            1.5
                        } else {
                            1.0
                        },
                        None,
                    );
                }

                let key = card.win.exe_path.to_lowercase();
                let top_inset = match self.style {
                    AltTabStyle::Grid => HEADER_H,
                    AltTabStyle::Panorama | AltTabStyle::Helix => {
                        if card.desktop_badge.is_some() {
                            28
                        } else {
                            6
                        }
                    }
                };

                // Fallback icon when DWM live preview is off or window is minimized
                if card.thumb_id == 0 {
                    if let Some(bmp) = self.bitmap_cache.get(&key) {
                        let cx = (card.rect.left + card.rect.right) as f32 * 0.5;
                        let cy = (card.rect.top + top_inset + card.rect.bottom) as f32 * 0.5
                            - if card.is_minimized { 10.0 } else { 0.0 };
                        let sz = ((card.rect.right - card.rect.left) as f32 * 0.22).clamp(36.0, 64.0);
                        rt.DrawBitmap(
                            bmp,
                            Some(&D2D_RECT_F {
                                left: cx - sz * 0.5,
                                top: cy - sz * 0.5,
                                right: cx + sz * 0.5,
                                bottom: cy + sz * 0.5,
                            }),
                            if card.is_minimized { 0.72 * op } else { 0.96 * op },
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                        if card.is_minimized {
                            if let Ok(mb) = &muted_b {
                                let lbl: Vec<u16> = OsStr::new("Minimizzata").encode_wide().collect();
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

                // Grid mode draws per-card header (icon + title); Panorama/Helix show clean full-bleed cards
                if self.style == AltTabStyle::Grid {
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
                    }
                    let mut title_right = if self.show_close_btn {
                        card.close_rect.left - 6.0
                    } else {
                        card.rect.right as f32 - 10.0
                    };
                    if let Some(badge) = &card.desktop_badge {
                        let badge_w =
                            (badge.chars().count() as f32 * 6.0 + 14.0).clamp(64.0, 96.0);
                        let badge_r = D2D_RECT_F {
                            left: (title_right - badge_w).max(title_left + 32.0),
                            top: card.rect.top as f32 + 7.0,
                            right: title_right,
                            bottom: card.rect.top as f32 + HEADER_H as f32 - 7.0,
                        };
                        if badge_r.right - badge_r.left >= 52.0 {
                            if let Ok(bg_b) = rt.CreateSolidColorBrush(
                                &D2D1_COLOR_F {
                                    r: ar,
                                    g: ag,
                                    b: ab,
                                    a: 0.24 * op,
                                },
                                None,
                            ) {
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: badge_r,
                                        radiusX: 7.0,
                                        radiusY: 7.0,
                                    },
                                    &bg_b,
                                );
                            }
                            if let Ok(bd_b) = rt.CreateSolidColorBrush(
                                &D2D1_COLOR_F {
                                    r: ar,
                                    g: ag,
                                    b: ab,
                                    a: 0.55 * op,
                                },
                                None,
                            ) {
                                rt.DrawRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: badge_r,
                                        radiusX: 7.0,
                                        radiusY: 7.0,
                                    },
                                    &bd_b,
                                    0.9,
                                    None,
                                );
                            }
                            if let Ok(tb) = &text_b {
                                let bw: Vec<u16> = OsStr::new(badge).encode_wide().collect();
                                rt.DrawText(
                                    &bw,
                                    &self.hint_fmt,
                                    &badge_r,
                                    tb,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                            title_right = badge_r.left - 6.0;
                        }
                    }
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
                } else if let Some(badge) = &card.desktop_badge {
                    // Panorama / Helix: compact badge in the reserved top strip above the DWM thumbnail
                    let badge_w = (badge.chars().count() as f32 * 6.0 + 16.0).clamp(68.0, 108.0);
                    let badge_r = D2D_RECT_F {
                        left: card.rect.left as f32 + 8.0,
                        top: card.rect.top as f32 + 5.0,
                        right: (card.rect.left as f32 + 8.0 + badge_w)
                            .min(card.rect.right as f32 - 30.0),
                        bottom: card.rect.top as f32 + 23.0,
                    };
                    if badge_r.right - badge_r.left >= 48.0 {
                        if let Ok(bg_b) = rt.CreateSolidColorBrush(
                            &D2D1_COLOR_F {
                                r: ar,
                                g: ag,
                                b: ab,
                                a: 0.24 * op,
                            },
                            None,
                        ) {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: badge_r,
                                    radiusX: 7.0,
                                    radiusY: 7.0,
                                },
                                &bg_b,
                            );
                        }
                        if let Ok(tb) = &text_b {
                            let bw: Vec<u16> = OsStr::new(badge).encode_wide().collect();
                            rt.DrawText(
                                &bw,
                                &self.hint_fmt,
                                &badge_r,
                                tb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }

                // Optional close button `×` (on all cards in Grid, or hovered/selected card in Panorama/Helix)
                let draw_close = self.show_close_btn
                    && (self.style == AltTabStyle::Grid || is_sel || is_hov);
                if draw_close {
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
                        let d = 3.8;
                        rt.DrawLine(
                            D2D_POINT_2F { x: cx - d, y: cy - d },
                            D2D_POINT_2F { x: cx + d, y: cy + d },
                            tb,
                            1.5,
                            None,
                        );
                        rt.DrawLine(
                            D2D_POINT_2F { x: cx + d, y: cy - d },
                            D2D_POINT_2F { x: cx - d, y: cy + d },
                            tb,
                            1.5,
                            None,
                        );
                    }
                }
            }

            // Bottom centered floating pill with active app icon + title (Panorama & Helix only;
            // Grid already displays icon + title inside every card header, just like Windows 11!)
            if self.style != AltTabStyle::Grid {
                if let Some(sel_card) = self.cards.get(self.selected) {
                    let base_title = truncate_str(&sel_card.win.title, 40);
                    let title_text = match &sel_card.desktop_badge {
                        Some(badge) => format!("{}  ·  {}", base_title, badge),
                        None => base_title,
                    };
                    let key = sel_card.win.exe_path.to_lowercase();
                    let approx_w =
                        (title_text.chars().count() as f32 * 7.6 + 52.0).clamp(160.0, fw - 48.0);
                    let pill_l = (fw - approx_w) * 0.5;
                    let pill_t = fh - FOOTER_H as f32 + 4.0;
                    let pill_r = pill_l + approx_w;
                    let pill_b = fh - 6.0;
                    let pill_rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: pill_l,
                            top: pill_t,
                            right: pill_r,
                            bottom: pill_b,
                        },
                        radiusX: 16.0,
                        radiusY: 16.0,
                    };
                    if let Ok(pb) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: c0[0].max(0.06),
                            g: c0[1].max(0.06),
                            b: c0[2].max(0.08),
                            a: 0.96,
                        },
                        None,
                    ) {
                        rt.FillRoundedRectangle(&pill_rr, &pb);
                    }
                    if let Ok(pbr) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: ar,
                            g: ag,
                            b: ab,
                            a: 0.55,
                        },
                        None,
                    ) {
                        rt.DrawRoundedRectangle(&pill_rr, &pbr, 1.2, None);
                    }

                    if let Ok(tb) = &text_b {
                        let wide: Vec<u16> = OsStr::new(&title_text).encode_wide().collect();
                        let mut text_left = pill_l + 14.0;
                        if let Some(bmp) = self.bitmap_cache.get(&key) {
                            let ix = pill_l + 12.0;
                            let iy = (pill_t + pill_b) * 0.5 - 9.0;
                            rt.DrawBitmap(
                                bmp,
                                Some(&D2D_RECT_F {
                                    left: ix,
                                    top: iy,
                                    right: ix + 18.0,
                                    bottom: iy + 18.0,
                                }),
                                1.0,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                            text_left = ix + 24.0;
                        }
                        rt.DrawText(
                            &wide,
                            &self.active_title_fmt,
                            &D2D_RECT_F {
                                left: text_left,
                                top: pill_t,
                                right: pill_r - 12.0,
                                bottom: pill_b,
                            },
                            tb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
            }

            if rt.EndDraw(None, None).is_err() {
                self.render_target = None;
            }
        }
    }

    fn hit_card(&self, x: i32, y: i32) -> (Option<usize>, Option<usize>) {
        let fx = x as f32;
        let fy = y as f32;
        // Hit-test front-to-back so overlapping cards in Helix/Panorama pick the topmost card!
        let order = self.sorted_draw_indices();
        for i in order.into_iter().rev() {
            let c = &self.cards[i];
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
            let prev_sel = self.selected;
            self.hovered_card = card;
            self.hovered_close = close;
            if let Some(idx) = card {
                if self.style == AltTabStyle::Grid {
                    self.selected = idx;
                }
            }
            if self.selected != prev_sel {
                self.on_selection_changed();
            } else {
                self.request_repaint();
            }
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
            self.anim_pos = self.selected as f32;
            self.rebuild_cards(remaining);
            self.show_window();
        }
    }
}

impl Drop for AltTabWindow {
    fn drop(&mut self) {
        self.stop_anim();
        self.unregister_thumbnails();
    }
}

fn make_close_rect(rect: RECT) -> D2D_RECT_F {
    D2D_RECT_F {
        left: rect.right as f32 - CLOSE_BTN_SIZE - 8.0,
        top: rect.top as f32 + 6.0,
        right: rect.right as f32 - 8.0,
        bottom: rect.top as f32 + 6.0 + CLOSE_BTN_SIZE,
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
    let Some(_guard) = BusyGuard::try_enter(&ALT_TAB_BUSY) else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    let win = &mut *ptr;

    match msg {
        WM_TIMER => {
            if wparam.0 == TIMER_ALT_TAB_ANIM {
                win.tick_anim();
            }
            LRESULT(0)
        }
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
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Assigns concise workspace badges for windows belonging to other Virtual Desktops:
/// - `None` for windows on the current desktop
/// - `"Altro desktop"` when all cross-desktop windows come from a single other desktop
/// - `"Desktop 2"`, `"Desktop 3"`, ... when multiple distinct other desktop GUIDs are present
fn assign_desktop_labels(windows: &[RunningWindow]) -> Vec<Option<String>> {
    let mut distinct_guids: Vec<GUID> = Vec::new();
    for w in windows {
        if !w.on_current_desktop {
            if let Some(g) = w.desktop_id {
                if !distinct_guids.contains(&g) {
                    distinct_guids.push(g);
                }
            }
        }
    }
    let multi = distinct_guids.len() > 1;
    windows
        .iter()
        .map(|w| {
            if w.on_current_desktop {
                None
            } else if multi {
                let idx = w
                    .desktop_id
                    .and_then(|g| distinct_guids.iter().position(|x| *x == g))
                    .map(|p| p + 2)
                    .unwrap_or(2);
                Some(format!("Desktop {}", idx))
            } else {
                Some("Altro desktop".to_string())
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_win(on_current: bool, id: Option<u32>) -> RunningWindow {
        RunningWindow {
            hwnd: HWND(std::ptr::null_mut()),
            title: "App".to_string(),
            exe_path: "app.exe".to_string(),
            is_focused: false,
            on_current_desktop: on_current,
            desktop_id: id.map(|v| GUID::from_u128(v as u128)),
        }
    }

    #[test]
    fn assign_desktop_labels_handles_single_and_multiple_other_desktops() {
        let single = vec![mk_win(true, None), mk_win(false, Some(10)), mk_win(false, Some(10))];
        assert_eq!(
            assign_desktop_labels(&single),
            vec![
                None,
                Some("Altro desktop".to_string()),
                Some("Altro desktop".to_string()),
            ]
        );

        let multi = vec![
            mk_win(true, None),
            mk_win(false, Some(10)),
            mk_win(false, Some(20)),
            mk_win(false, Some(10)),
        ];
        assert_eq!(
            assign_desktop_labels(&multi),
            vec![
                None,
                Some("Desktop 2".to_string()),
                Some("Desktop 3".to_string()),
                Some("Desktop 2".to_string()),
            ]
        );
    }
}
