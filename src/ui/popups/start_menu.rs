use crate::core::config::{AccentColor, PinnedApp, StartMenuConfig};
use crate::core::icons::IconCache;
use crate::core::layered::{trim_working_set, LayeredSurface};
use crate::system::windows_tracker::launch_app;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1DCRenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_ESCAPE, VK_LWIN,
    VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, LoadCursorW, RegisterClassW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW,
    GWLP_USERDATA, HWND_TOPMOST, IDC_HAND, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOW, WA_INACTIVE,
    WM_ACTIVATE, WM_APP, WM_CHAR, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCCREATE, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

pub const WM_TOGGLE_START: u32 = WM_APP + 45;

const SHADOW_PAD: i32 = 16;
const FOOTER_H: f32 = 54.0;
const ROW_H: f32 = 42.0;

#[derive(Clone)]
struct StartApp {
    name: String,
    name_lower: String,
    path: String,
    args: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StartHit {
    Pinned(usize),
    App(usize),
    PowerBtn,
    PowerAction(usize), // 0=Lock, 1=Sleep, 2=Restart, 3=Shutdown
}

pub struct StartMenuWindow {
    pub hwnd: HWND,
    rt: ID2D1DCRenderTarget,
    search_fmt: IDWriteTextFormat,
    section_fmt: IDWriteTextFormat,
    tile_fmt: IDWriteTextFormat,
    row_fmt: IDWriteTextFormat,
    user_fmt: IDWriteTextFormat,
    btn_fmt: IDWriteTextFormat,
    surface: Option<LayeredSurface>,
    icon_cache: IconCache,
    bitmap_cache: HashMap<String, ID2D1Bitmap>,

    cfg: StartMenuConfig,
    accent: AccentColor,
    pinned: Vec<StartApp>,
    all_apps: Vec<StartApp>,
    catalog_loaded: bool,
    filtered: Vec<usize>, // indices into all_apps

    query: String,
    scroll_y: f32,
    hovered: Option<StartHit>,
    power_open: bool,
    username: String,

    visible: bool,
    pos_x: i32,
    pos_y: i32,
}

impl StartMenuWindow {
    pub fn new(
        hinstance: HINSTANCE,
        rt: ID2D1DCRenderTarget,
        dwrite: &IDWriteFactory,
    ) -> windows::core::Result<Box<Self>> {
        let make_fmt = |size: f32, weight, align| unsafe {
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
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            Ok::<_, windows::core::Error>(f)
        };

        let search_fmt = make_fmt(15.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let section_fmt =
            make_fmt(13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let tile_fmt = make_fmt(12.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let row_fmt = make_fmt(13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let user_fmt = make_fmt(13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let btn_fmt = make_fmt(12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;

        let username = std::env::var("USERNAME").unwrap_or_else(|_| "Utente".to_string());
        let cfg = StartMenuConfig::default();

        let mut sm = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            rt,
            search_fmt,
            section_fmt,
            tile_fmt,
            row_fmt,
            user_fmt,
            btn_fmt,
            surface: None,
            icon_cache: IconCache::new(),
            bitmap_cache: HashMap::new(),
            cfg: cfg.clone(),
            accent: AccentColor::Ice,
            pinned: Vec::new(),
            all_apps: Vec::new(),
            catalog_loaded: false,
            filtered: Vec::new(),
            query: String::new(),
            scroll_y: 0.0,
            hovered: None,
            power_open: false,
            username,
            visible: false,
            pos_x: 0,
            pos_y: 0,
        });

        unsafe {
            let class_name = w!("PillDockStartMenuClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(start_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *sm as *mut StartMenuWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class_name,
                w!("PillStart"),
                WS_POPUP,
                0,
                0,
                cfg.width + SHADOW_PAD * 2,
                cfg.height + SHADOW_PAD * 2,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            sm.hwnd = hwnd;
        }

        Ok(sm)
    }

    #[allow(dead_code)]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn toggle(
        &mut self,
        cfg: &StartMenuConfig,
        accent: AccentColor,
        pinned: &[PinnedApp],
        dock_top_y: i32,
        monitor_rect: RECT,
    ) {
        if self.visible {
            self.hide();
            return;
        }
        self.cfg = cfg.clone();
        self.cfg.width = self.cfg.width.clamp(440, 720);
        self.cfg.height = self.cfg.height.clamp(440, 760);
        self.cfg.pinned_cols = self.cfg.pinned_cols.clamp(4, 6);
        self.accent = accent;
        self.query.clear();
        self.scroll_y = 0.0;
        self.hovered = None;
        self.power_open = false;

        self.pinned = pinned
            .iter()
            .map(|p| StartApp {
                name: p.name.clone(),
                name_lower: p.name.to_lowercase(),
                path: p.exe_path.clone(),
                args: p.args.clone(),
            })
            .collect();

        if !self.catalog_loaded {
            self.all_apps = scan_start_menu_apps();
            self.catalog_loaded = true;
        }
        self.rebuild_filter();

        let mon_w = monitor_rect.right - monitor_rect.left;
        let win_w = self.cfg.width + SHADOW_PAD * 2;
        let win_h = self.cfg.height + SHADOW_PAD * 2;
        self.pos_x = monitor_rect.left + (mon_w - win_w) / 2;
        let bottom_anchor = dock_top_y.min(monitor_rect.bottom - 18);
        self.pos_y = (bottom_anchor - self.cfg.height - 10 - SHADOW_PAD)
            .clamp(monitor_rect.top + 12 - SHADOW_PAD, monitor_rect.bottom - win_h + SHADOW_PAD);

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
    }

    pub fn hide(&mut self) {
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.power_open = false;
            self.hovered = None;
            self.surface = None;
            self.bitmap_cache.clear();
            trim_working_set();
        }
    }

    fn rebuild_filter(&mut self) {
        let q = self.query.trim().to_lowercase();
        self.filtered.clear();
        if q.is_empty() {
            self.filtered.extend(0..self.all_apps.len());
        } else {
            for (i, app) in self.all_apps.iter().enumerate() {
                if app.name_lower.contains(&q) {
                    self.filtered.push(i);
                }
            }
        }
        self.scroll_y = 0.0;
    }

    fn list_top_y(&self) -> f32 {
        let mut y = SHADOW_PAD as f32 + 18.0;
        if self.cfg.show_search {
            y += 52.0;
        }
        if self.cfg.show_pinned && self.query.is_empty() && !self.pinned.is_empty() {
            let cols = self.cfg.pinned_cols.clamp(4, 6);
            let rows = ((self.pinned.len().min(cols * 2) + cols - 1) / cols).max(1);
            y += 28.0 + (rows as f32) * 76.0 + 12.0;
        }
        y
    }

    fn list_bot_y(&self) -> f32 {
        let ph = self.cfg.height as f32;
        let footer = if self.cfg.show_footer { FOOTER_H } else { 14.0 };
        SHADOW_PAD as f32 + ph - footer - 6.0
    }

    fn max_scroll(&self) -> f32 {
        if !self.cfg.show_all_apps && self.query.is_empty() {
            return 0.0;
        }
        let vp_h = (self.list_bot_y() - self.list_top_y() - 26.0).max(40.0);
        let total = (self.filtered.len() as f32) * ROW_H + 8.0;
        (total - vp_h).max(0.0)
    }

    fn power_btn_rect(&self) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = self.cfg.width as f32;
        let ph = self.cfg.height as f32;
        D2D_RECT_F {
            left: ox + pw - 50.0,
            top: oy + ph - FOOTER_H + 10.0,
            right: ox + pw - 16.0,
            bottom: oy + ph - 10.0,
        }
    }

    fn power_action_rect(&self, idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = self.cfg.width as f32;
        let ph = self.cfg.height as f32;
        let total_w = 312.0;
        let start_x = ox + pw - 16.0 - total_w;
        let w = (total_w - 18.0) / 4.0;
        let x = start_x + (idx as f32) * (w + 6.0);
        let y = oy + ph - FOOTER_H - 42.0;
        D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + 34.0,
        }
    }

    fn hit_test(&self, x: i32, y: i32) -> Option<StartHit> {
        let fx = x as f32;
        let fy = y as f32;
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = self.cfg.width as f32;

        if self.power_open {
            for i in 0..4 {
                let r = self.power_action_rect(i);
                if fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom {
                    return Some(StartHit::PowerAction(i));
                }
            }
        }

        if self.cfg.show_footer {
            let pr = self.power_btn_rect();
            if fx >= pr.left && fx <= pr.right && fy >= pr.top && fy <= pr.bottom {
                return Some(StartHit::PowerBtn);
            }
        }

        // Pinned grid
        if self.cfg.show_pinned && self.query.is_empty() && !self.pinned.is_empty() {
            let cols = self.cfg.pinned_cols.clamp(4, 6);
            let grid_top = oy + 18.0 + if self.cfg.show_search { 52.0 } else { 0.0 } + 28.0;
            let grid_w = pw - 40.0;
            let cell_w = grid_w / (cols as f32);
            let max_show = self.pinned.len().min(cols * 2);
            for i in 0..max_show {
                let r = i / cols;
                let c = i % cols;
                let left = ox + 20.0 + (c as f32) * cell_w + 3.0;
                let top = grid_top + (r as f32) * 76.0;
                if fx >= left && fx <= left + cell_w - 6.0 && fy >= top && fy <= top + 70.0 {
                    return Some(StartHit::Pinned(i));
                }
            }
        }

        // All apps / Search results list
        if self.cfg.show_all_apps || !self.query.is_empty() {
            let vp_top = self.list_top_y() + 26.0;
            let vp_bot = self.list_bot_y();
            if fy >= vp_top && fy <= vp_bot && fx >= ox + 18.0 && fx <= ox + pw - 22.0 {
                let rel_y = fy - vp_top + self.scroll_y;
                if rel_y >= 0.0 {
                    let idx = (rel_y / ROW_H) as usize;
                    if idx < self.filtered.len() {
                        return Some(StartHit::App(idx));
                    }
                }
            }
        }

        None
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        let hit = self.hit_test(x, y);
        if hit != self.hovered {
            self.hovered = hit;
            self.render();
        }
    }

    fn on_mouse_wheel(&mut self, delta: i16) {
        let max_s = self.max_scroll();
        if max_s <= 0.0 {
            return;
        }
        let step = (delta as f32 / 120.0) * 56.0;
        let next = (self.scroll_y - step).clamp(0.0, max_s);
        if (next - self.scroll_y).abs() > 0.1 {
            self.scroll_y = next;
            self.render();
        }
    }

    fn on_left_up(&mut self, x: i32, y: i32) {
        let Some(hit) = self.hit_test(x, y) else {
            if self.power_open {
                self.power_open = false;
                self.render();
            }
            return;
        };
        match hit {
            StartHit::Pinned(i) => {
                if let Some(app) = self.pinned.get(i).cloned() {
                    self.hide();
                    launch_app(&app.path, &app.args);
                }
            }
            StartHit::App(fi) => {
                if let Some(&idx) = self.filtered.get(fi) {
                    if let Some(app) = self.all_apps.get(idx).cloned() {
                        self.hide();
                        launch_app(&app.path, &app.args);
                    }
                }
            }
            StartHit::PowerBtn => {
                self.power_open = !self.power_open;
                self.render();
            }
            StartHit::PowerAction(act) => {
                self.hide();
                match act {
                    0 => launch_app("rundll32.exe", "user32.dll,LockWorkStation"),
                    1 => launch_app("rundll32.exe", "powrprof.dll,SetSuspendState 0,1,0"),
                    2 => launch_app("shutdown.exe", "/r /t 0"),
                    _ => launch_app("shutdown.exe", "/s /t 0"),
                }
            }
        }
    }

    fn on_char(&mut self, ch: u32) {
        if !self.cfg.show_search {
            return;
        }
        if ch == 8 {
            self.query.pop();
            self.rebuild_filter();
            self.render();
        } else if ch >= 32 {
            if let Some(c) = char::from_u32(ch) {
                if self.query.chars().count() < 40 {
                    self.query.push(c);
                    self.rebuild_filter();
                    self.render();
                }
            }
        }
    }

    fn on_key_down(&mut self, vk: u16) {
        if vk == VK_ESCAPE.0 {
            if !self.query.is_empty() {
                self.query.clear();
                self.rebuild_filter();
                self.render();
            } else {
                self.hide();
            }
        } else if vk == VK_RETURN.0 {
            if let Some(&idx) = self.filtered.first() {
                if let Some(app) = self.all_apps.get(idx).cloned() {
                    self.hide();
                    launch_app(&app.path, &app.args);
                }
            }
        }
    }

    fn get_bitmap(
        rt: &ID2D1DCRenderTarget,
        bitmap_cache: &mut HashMap<String, ID2D1Bitmap>,
        icon_cache: &mut IconCache,
        path: &str,
    ) -> Option<ID2D1Bitmap> {
        if let Some(b) = bitmap_cache.get(path) {
            return Some(b.clone());
        }
        let icon = icon_cache.get_or_load(path, path, None)?;
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let size = D2D_SIZE_U {
            width: icon.width,
            height: icon.height,
        };
        let bmp = unsafe {
            rt.CreateBitmap(
                size,
                Some(icon.bgra.as_ptr() as *const _),
                icon.width * 4,
                &props,
            )
            .ok()?
        };
        bitmap_cache.insert(path.to_string(), bmp.clone());
        Some(bmp)
    }

    fn render(&mut self) {
        let pw_i = self.cfg.width.clamp(440, 720);
        let ph_i = self.cfg.height.clamp(440, 760);
        let win_w = pw_i + SHADOW_PAD * 2;
        let win_h = ph_i + SHADOW_PAD * 2;

        let list_top = self.list_top_y();
        let list_bot = self.list_bot_y();
        let max_s = self.max_scroll();
        let power_r = self.power_btn_rect();
        let power_acts = [
            self.power_action_rect(0),
            self.power_action_rect(1),
            self.power_action_rect(2),
            self.power_action_rect(3),
        ];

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
        let pw = pw_i as f32;
        let ph = ph_i as f32;
        let radius = 22.0;

        let (ar, ag, ab) = self.accent.rgb();
        let accent_is_light = (0.299 * ar + 0.587 * ag + 0.114 * ab) > 0.62;
        let (c_top, c_mid, c_bot, b_top, b_bot, liquid_sheen, is_horiz) = self
            .cfg
            .bg_style
            .resolved_gradient(self.cfg.bg_style_end, self.cfg.bg_opacity.max(0.80));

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
            for (spread, y_off, alpha) in [(8.0, 6.0, 0.14), (4.0, 3.0, 0.24)] {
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

            // 2. Background gradient
            let bg_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: c_top[0],
                        g: c_top[1],
                        b: c_top[2],
                        a: (c_top[3] + 0.06).min(0.97),
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: D2D1_COLOR_F {
                        r: c_mid[0],
                        g: c_mid[1],
                        b: c_mid[2],
                        a: (c_mid[3] + 0.06).min(0.97),
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: c_bot[0],
                        g: c_bot[1],
                        b: c_bot[2],
                        a: (c_bot[3] + 0.06).min(0.98),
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

            if liquid_sheen {
                let sheen_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 0.16,
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.35,
                        color: D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 0.03,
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
                    &sheen_stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) {
                    let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: 0.0, y: oy + 1.0 },
                        endPoint: D2D_POINT_2F {
                            x: 0.0,
                            y: oy + ph * 0.36,
                        },
                    };
                    if let Ok(sb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                        rt.FillRoundedRectangle(&panel_rr, &sb);
                    }
                }
            }

            // 3. Border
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
            if let Ok(sc) =
                rt.CreateGradientStopCollection(&b_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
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
                if let Ok(bb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                    rt.DrawRoundedRectangle(&panel_rr, &bb, 1.15, None);
                }
            }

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
                    r: 0.66,
                    g: 0.71,
                    b: 0.79,
                    a: 0.88,
                },
                None,
            );
            let card_bg = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.07,
                },
                None,
            );
            let hover_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.13,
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
            let accent_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: ar,
                    g: ag,
                    b: ab,
                    a: 0.95,
                },
                None,
            );
            let dark_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.06,
                    g: 0.07,
                    b: 0.09,
                    a: 0.98,
                },
                None,
            );

            let mut cur_y = oy + 18.0;

            // 4. Search Bar
            if self.cfg.show_search {
                let sr = D2D_RECT_F {
                    left: ox + 20.0,
                    top: cur_y,
                    right: ox + pw - 20.0,
                    bottom: cur_y + 40.0,
                };
                if let Ok(cb) = &card_bg {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: sr,
                            radiusX: 20.0,
                            radiusY: 20.0,
                        },
                        cb,
                    );
                }
                if let Ok(db) = &div_b {
                    rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: sr,
                            radiusX: 20.0,
                            radiusY: 20.0,
                        },
                        db,
                        1.0,
                        None,
                    );
                }
                // Magnifying glass vector icon
                if let Ok(ab) = &accent_b {
                    let gx = sr.left + 20.0;
                    let gy = (sr.top + sr.bottom) * 0.5 - 1.0;
                    rt.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: gx, y: gy },
                            radiusX: 5.5,
                            radiusY: 5.5,
                        },
                        ab,
                        1.7,
                        None,
                    );
                    rt.DrawLine(
                        D2D_POINT_2F { x: gx + 4.0, y: gy + 4.0 },
                        D2D_POINT_2F { x: gx + 8.0, y: gy + 8.0 },
                        ab,
                        1.7,
                        None,
                    );
                }
                let search_text = if self.query.is_empty() {
                    "Cerca app...".to_string()
                } else {
                    format!("{}│", self.query)
                };
                let tb = if self.query.is_empty() { &muted_b } else { &white_b };
                if let Ok(b) = tb {
                    let sw: Vec<u16> = OsStr::new(&search_text).encode_wide().collect();
                    rt.DrawText(
                        &sw,
                        &self.search_fmt,
                        &D2D_RECT_F {
                            left: sr.left + 38.0,
                            top: sr.top,
                            right: sr.right - 16.0,
                            bottom: sr.bottom,
                        },
                        b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                cur_y += 52.0;
            }

            // 5. Pinned Apps Grid
            if self.cfg.show_pinned && self.query.is_empty() && !self.pinned.is_empty() {
                if let Ok(mb) = &muted_b {
                    let pw_lbl: Vec<u16> = OsStr::new("Preferiti").encode_wide().collect();
                    rt.DrawText(
                        &pw_lbl,
                        &self.section_fmt,
                        &D2D_RECT_F {
                            left: ox + 24.0,
                            top: cur_y,
                            right: ox + pw - 24.0,
                            bottom: cur_y + 22.0,
                        },
                        mb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                cur_y += 28.0;
                let cols = self.cfg.pinned_cols.clamp(4, 6);
                let grid_w = pw - 40.0;
                let cell_w = grid_w / (cols as f32);
                let max_show = self.pinned.len().min(cols * 2);
                for i in 0..max_show {
                    let r = i / cols;
                    let c = i % cols;
                    let left = ox + 20.0 + (c as f32) * cell_w + 3.0;
                    let top = cur_y + (r as f32) * 76.0;
                    let tr = D2D_RECT_F {
                        left,
                        top,
                        right: left + cell_w - 6.0,
                        bottom: top + 70.0,
                    };
                    if self.hovered == Some(StartHit::Pinned(i)) {
                        if let Ok(hb) = &hover_b {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: tr,
                                    radiusX: 12.0,
                                    radiusY: 12.0,
                                },
                                hb,
                            );
                        }
                    }
                    let app = &self.pinned[i];
                    let icx = (tr.left + tr.right) * 0.5;
                    let icy = tr.top + 25.0;
                    let dst = D2D_RECT_F {
                        left: icx - 16.0,
                        top: icy - 16.0,
                        right: icx + 16.0,
                        bottom: icy + 16.0,
                    };
                    if let Some(bmp) = Self::get_bitmap(
                        rt,
                        &mut self.bitmap_cache,
                        &mut self.icon_cache,
                        &app.path,
                    ) {
                        rt.DrawBitmap(
                            &bmp,
                            Some(&dst),
                            1.0,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                    if let Ok(wb) = &white_b {
                        let nw: Vec<u16> = OsStr::new(&app.name).encode_wide().collect();
                        rt.DrawText(
                            &nw,
                            &self.tile_fmt,
                            &D2D_RECT_F {
                                left: tr.left + 2.0,
                                top: tr.top + 46.0,
                                right: tr.right - 2.0,
                                bottom: tr.bottom - 2.0,
                            },
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
            }

            // 6. All Apps / Search Results Scrollable List
            if self.cfg.show_all_apps || !self.query.is_empty() {
                let hdr = if self.query.is_empty() {
                    "Tutte le app"
                } else {
                    "Risultati"
                };
                if let Ok(mb) = &muted_b {
                    let hw: Vec<u16> = OsStr::new(hdr).encode_wide().collect();
                    rt.DrawText(
                        &hw,
                        &self.section_fmt,
                        &D2D_RECT_F {
                            left: ox + 24.0,
                            top: list_top,
                            right: ox + pw - 24.0,
                            bottom: list_top + 22.0,
                        },
                        mb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                let vp_top = list_top + 26.0;
                rt.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: ox + 16.0,
                        top: vp_top,
                        right: ox + pw - 16.0,
                        bottom: list_bot.max(vp_top),
                    },
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );

                let first_vis = (self.scroll_y / ROW_H).floor().max(0.0) as usize;
                let max_vis = (((list_bot - vp_top) / ROW_H).ceil() as usize + 2)
                    .min(self.filtered.len().saturating_sub(first_vis));

                for offset in 0..max_vis {
                    let fi = first_vis + offset;
                    let Some(&app_idx) = self.filtered.get(fi) else {
                        break;
                    };
                    let app = &self.all_apps[app_idx];
                    let ry = vp_top + (fi as f32) * ROW_H - self.scroll_y;
                    let rr = D2D_RECT_F {
                        left: ox + 18.0,
                        top: ry + 2.0,
                        right: ox + pw - 26.0,
                        bottom: ry + ROW_H - 2.0,
                    };
                    if self.hovered == Some(StartHit::App(fi)) {
                        if let Ok(hb) = &hover_b {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: rr,
                                    radiusX: 10.0,
                                    radiusY: 10.0,
                                },
                                hb,
                            );
                        }
                    }
                    let icx = rr.left + 20.0;
                    let icy = (rr.top + rr.bottom) * 0.5;
                    let dst = D2D_RECT_F {
                        left: icx - 12.0,
                        top: icy - 12.0,
                        right: icx + 12.0,
                        bottom: icy + 12.0,
                    };
                    if let Some(bmp) = Self::get_bitmap(
                        rt,
                        &mut self.bitmap_cache,
                        &mut self.icon_cache,
                        &app.path,
                    ) {
                        rt.DrawBitmap(
                            &bmp,
                            Some(&dst),
                            1.0,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                    if let Ok(wb) = &white_b {
                        let nw: Vec<u16> = OsStr::new(&app.name).encode_wide().collect();
                        rt.DrawText(
                            &nw,
                            &self.row_fmt,
                            &D2D_RECT_F {
                                left: rr.left + 42.0,
                                top: rr.top,
                                right: rr.right - 10.0,
                                bottom: rr.bottom,
                            },
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                rt.PopAxisAlignedClip();

                // Thin scrollbar
                if max_s > 0.0 {
                    let vp_h = (list_bot - vp_top).max(40.0);
                    let total_h = (self.filtered.len() as f32) * ROW_H + 8.0;
                    let thumb_h = (vp_h * (vp_h / total_h)).clamp(28.0, vp_h);
                    let thumb_y = vp_top + (vp_h - thumb_h) * (self.scroll_y / max_s);
                    if let Ok(sb) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 0.22,
                        },
                        None,
                    ) {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: ox + pw - 13.0,
                                    top: thumb_y,
                                    right: ox + pw - 9.0,
                                    bottom: thumb_y + thumb_h,
                                },
                                radiusX: 2.0,
                                radiusY: 2.0,
                            },
                            &sb,
                        );
                    }
                }
            }

            // 7. Footer (User avatar + name + Power button)
            if self.cfg.show_footer {
                let fy = oy + ph - FOOTER_H;
                if let Ok(db) = &div_b {
                    rt.DrawLine(
                        D2D_POINT_2F { x: ox + 16.0, y: fy },
                        D2D_POINT_2F { x: ox + pw - 16.0, y: fy },
                        db,
                        1.0,
                        None,
                    );
                }
                // Avatar circle
                let acx = ox + 36.0;
                let acy = fy + FOOTER_H * 0.5;
                if let Ok(ab) = &accent_b {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: acx, y: acy },
                            radiusX: 14.0,
                            radiusY: 14.0,
                        },
                        ab,
                    );
                }
                let initial = self
                    .username
                    .chars()
                    .next()
                    .unwrap_or('U')
                    .to_uppercase()
                    .to_string();
                let init_b = if accent_is_light { &dark_b } else { &white_b };
                if let Ok(ib) = init_b {
                    let iw: Vec<u16> = OsStr::new(&initial).encode_wide().collect();
                    rt.DrawText(
                        &iw,
                        &self.btn_fmt,
                        &D2D_RECT_F {
                            left: acx - 14.0,
                            top: acy - 14.0,
                            right: acx + 14.0,
                            bottom: acy + 14.0,
                        },
                        ib,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                if let Ok(wb) = &white_b {
                    let uw: Vec<u16> = OsStr::new(&self.username).encode_wide().collect();
                    rt.DrawText(
                        &uw,
                        &self.user_fmt,
                        &D2D_RECT_F {
                            left: ox + 58.0,
                            top: fy,
                            right: ox + pw - 70.0,
                            bottom: oy + ph,
                        },
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                // Power button `⏻`
                if self.hovered == Some(StartHit::PowerBtn) || self.power_open {
                    if let Ok(hb) = &hover_b {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: power_r,
                                radiusX: 12.0,
                                radiusY: 12.0,
                            },
                            hb,
                        );
                    }
                }
                if let Ok(wb) = &white_b {
                    let pcx = (power_r.left + power_r.right) * 0.5;
                    let pcy = (power_r.top + power_r.bottom) * 0.5;
                    rt.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: pcx, y: pcy + 1.0 },
                            radiusX: 6.2,
                            radiusY: 6.2,
                        },
                        wb,
                        1.6,
                        None,
                    );
                    rt.DrawLine(
                        D2D_POINT_2F { x: pcx, y: pcy - 7.5 },
                        D2D_POINT_2F { x: pcx, y: pcy - 0.5 },
                        wb,
                        1.8,
                        None,
                    );
                }
            }

            // 8. Inline Power Actions Popover (Blocca | Sospendi | Riavvia | Spegni)
            if self.power_open {
                let labels = ["Blocca", "Sospendi", "Riavvia", "Spegni"];
                let bg_r = D2D_RECT_F {
                    left: power_acts[0].left - 6.0,
                    top: power_acts[0].top - 6.0,
                    right: power_acts[3].right + 6.0,
                    bottom: power_acts[3].bottom + 6.0,
                };
                if let Ok(pb) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.08,
                        g: 0.09,
                        b: 0.12,
                        a: 0.96,
                    },
                    None,
                ) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: bg_r,
                            radiusX: 14.0,
                            radiusY: 14.0,
                        },
                        &pb,
                    );
                }
                if let Ok(db) = &div_b {
                    rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: bg_r,
                            radiusX: 14.0,
                            radiusY: 14.0,
                        },
                        db,
                        1.0,
                        None,
                    );
                }
                for (i, lbl) in labels.iter().enumerate() {
                    let r = power_acts[i];
                    let is_h = self.hovered == Some(StartHit::PowerAction(i));
                    if is_h {
                        if i == 3 {
                            if let Ok(rb) = rt.CreateSolidColorBrush(
                                &D2D1_COLOR_F {
                                    r: 0.85,
                                    g: 0.22,
                                    b: 0.26,
                                    a: 0.90,
                                },
                                None,
                            ) {
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: r,
                                        radiusX: 10.0,
                                        radiusY: 10.0,
                                    },
                                    &rb,
                                );
                            }
                        } else if let Ok(hb) = &hover_b {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: r,
                                    radiusX: 10.0,
                                    radiusY: 10.0,
                                },
                                hb,
                            );
                        }
                    }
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
            }

            let _ = rt.EndDraw(None, None);
        }

        surf.present(self.hwnd, self.pos_x, self.pos_y);
    }
}

pub fn open_native_windows_start() {
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_LWIN,
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_LWIN,
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        },
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn scan_start_menu_apps() -> Vec<StartApp> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(pd) = std::env::var("ProgramData") {
        roots.push(PathBuf::from(pd).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Ok(ad) = std::env::var("APPDATA") {
        roots.push(PathBuf::from(ad).join(r"Microsoft\Windows\Start Menu\Programs"));
    }

    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for root in roots {
        collect_lnk_recursive(&root, &mut seen, &mut apps, 0);
    }
    apps.sort_by(|a, b| a.name_lower.cmp(&b.name_lower));
    apps
}

fn collect_lnk_recursive(
    dir: &Path,
    seen: &mut HashSet<String>,
    out: &mut Vec<StartApp>,
    depth: u8,
) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_lnk_recursive(&path, seen, out, depth + 1);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("lnk"))
            .unwrap_or(false)
        {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let lower = stem.to_lowercase();
            if lower.contains("uninstall") || lower.contains("disinstall") || lower.contains("readme")
            {
                continue;
            }
            if seen.insert(lower.clone()) {
                out.push(StartApp {
                    name: stem.to_string(),
                    name_lower: lower,
                    path: path.to_string_lossy().to_string(),
                    args: String::new(),
                });
            }
        }
    }
}

unsafe extern "system" fn start_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut StartMenuWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let sm = &mut *ptr;

    match msg {
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                sm.hide();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            sm.on_mouse_move(x, y);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            sm.on_mouse_wheel(delta);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            sm.on_left_up(x, y);
            LRESULT(0)
        }
        WM_CHAR => {
            sm.on_char(wparam.0 as u32);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            sm.on_key_down(wparam.0 as u16);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
