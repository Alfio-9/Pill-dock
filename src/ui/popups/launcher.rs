use crate::core::icons::IconCache;
use crate::core::layered::{build_fluid_pill_geometry, trim_working_set, LayeredSurface};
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
    ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_BACK, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, KillTimer, LoadCursorW, RegisterClassW,
    SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW,
    GWLP_USERDATA, HWND_TOPMOST, IDC_HAND, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOW, WA_INACTIVE,
    WM_ACTIVATE, WM_CHAR, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_TIMER, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const TIMER_LAUNCHER_FLUID: usize = 1;
const PANEL_W: i32 = 560;
const SEARCH_H: i32 = 60;
const ROW_H: i32 = 48;
const MAX_RESULTS: usize = 6;
const SHADOW_PAD: i32 = 22;

#[derive(Clone)]
enum EntryKind {
    App { path: String, args: String },
    CalcResult(String),
}

#[derive(Clone)]
struct LauncherEntry {
    name: String,
    name_lower: String,
    subtitle: String,
    icon_path: String,
    kind: EntryKind,
}

pub struct LauncherWindow {
    pub hwnd: HWND,
    d2d_factory: ID2D1Factory,
    rt: ID2D1DCRenderTarget,
    dwrite_factory: IDWriteFactory,
    search_format: IDWriteTextFormat,
    item_format: IDWriteTextFormat,
    sub_format: IDWriteTextFormat,
    badge_format: IDWriteTextFormat,
    surface: Option<LayeredSurface>,
    icon_cache: IconCache,
    bitmap_cache: HashMap<String, ID2D1Bitmap>,

    catalog: Vec<LauncherEntry>,
    catalog_loaded: bool,
    results: Vec<LauncherEntry>,
    query: String,
    selected: usize,
    visible: bool,
    pos_x: i32,
    pos_y: i32,
    panel_h: i32,
    fluid_energy: f32,
    pop_scale: f32,
    pop_vel: f32,
    phase: f32,
    anim_running: bool,
}

impl LauncherWindow {
    pub fn new(
        hinstance: HINSTANCE,
        d2d_factory: ID2D1Factory,
        rt: ID2D1DCRenderTarget,
        dwrite: IDWriteFactory,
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

        let search_format = make_fmt(18.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let item_format = make_fmt(14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let sub_format = make_fmt(11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_TRAILING)?;
        let badge_format = make_fmt(10.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;

        let mut launcher = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            d2d_factory,
            rt,
            dwrite_factory: dwrite,
            search_format,
            item_format,
            sub_format,
            badge_format,
            surface: None,
            icon_cache: IconCache::new(),
            bitmap_cache: HashMap::new(),
            catalog: Vec::new(),
            catalog_loaded: false,
            results: Vec::new(),
            query: String::new(),
            selected: 0,
            visible: false,
            pos_x: 200,
            pos_y: 200,
            panel_h: SEARCH_H,
            fluid_energy: 0.0,
            pop_scale: 1.0,
            pop_vel: 0.0,
            phase: 0.0,
            anim_running: false,
        });

        unsafe {
            let class_name = w!("PillDockLauncherClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(launcher_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *launcher as *mut LauncherWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class_name,
                w!("PillDock Launcher"),
                WS_POPUP,
                0,
                0,
                PANEL_W + SHADOW_PAD * 2,
                SEARCH_H + SHADOW_PAD * 2,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            launcher.hwnd = hwnd;
        }

        Ok(launcher)
    }

    pub fn toggle(&mut self, monitor_rect: RECT) {
        if self.visible {
            self.hide();
        } else {
            self.show(monitor_rect);
        }
    }

    pub fn show(&mut self, monitor_rect: RECT) {
        if !self.catalog_loaded {
            self.catalog = index_installed_apps();
            self.catalog_loaded = true;
        }
        self.query.clear();
        self.results.clear();
        self.selected = 0;
        self.panel_h = SEARCH_H;

        let mon_w = monitor_rect.right - monitor_rect.left;
        let mon_h = monitor_rect.bottom - monitor_rect.top;
        self.pos_x = monitor_rect.left + (mon_w - PANEL_W) / 2 - SHADOW_PAD;
        self.pos_y = monitor_rect.top + (mon_h as f32 * 0.22) as i32 - SHADOW_PAD;

        // Ferrofluid pop-in impulse
        self.fluid_energy = 1.0;
        self.pop_scale = 0.80;
        self.pop_vel = 0.11;
        self.phase = 0.0;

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
            if !self.anim_running {
                self.anim_running = true;
                SetTimer(self.hwnd, TIMER_LAUNCHER_FLUID, 16, None);
            }
        }
        self.visible = true;
    }

    pub fn hide(&mut self) {
        if self.anim_running {
            self.anim_running = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_LAUNCHER_FLUID);
            }
        }
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.query.clear();
            self.results.clear();
            self.surface = None;
            self.bitmap_cache.clear();
            trim_working_set();
        }
    }

    fn tick_fluid(&mut self) {
        self.phase += 0.26;
        self.fluid_energy *= 0.86;
        let force = (1.0 - self.pop_scale) * 0.30;
        self.pop_vel = (self.pop_vel + force) * 0.66;
        self.pop_scale += self.pop_vel;

        if self.fluid_energy < 0.012
            && (self.pop_scale - 1.0).abs() < 0.004
            && self.pop_vel.abs() < 0.004
        {
            self.fluid_energy = 0.0;
            self.pop_scale = 1.0;
            self.pop_vel = 0.0;
            self.anim_running = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_LAUNCHER_FLUID);
            }
        }
        self.render();
    }

    fn update_results(&mut self) {
        self.results.clear();
        self.selected = 0;

        let trimmed = self.query.trim();
        if trimmed.is_empty() {
            self.panel_h = SEARCH_H;
            self.render();
            return;
        }

        // 1. Live math calculator if query looks like an arithmetic expression
        if let Some(val) = eval_math_expr(trimmed) {
            let formatted = if (val - val.round()).abs() < 1e-9 && val.abs() < 1e15 {
                format!("{}", val.round() as i64)
            } else {
                format!("{:.4}", val)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_string()
            };
            self.results.push(LauncherEntry {
                name: format!("= {}", formatted),
                name_lower: formatted.clone(),
                subtitle: "Calcolatrice".to_string(),
                icon_path: String::new(),
                kind: EntryKind::CalcResult(formatted),
            });
        }

        // 2. Fuzzy / prefix / substring search across indexed apps & commands
        let q = trimmed.to_lowercase();
        let mut scored: Vec<(i32, &LauncherEntry)> = self
            .catalog
            .iter()
            .filter_map(|e| {
                let score = if e.name_lower == q {
                    100
                } else if e.name_lower.starts_with(&q) {
                    80
                } else if e
                    .name_lower
                    .split_whitespace()
                    .any(|w| w.starts_with(&q))
                {
                    60
                } else if e.name_lower.contains(&q) {
                    40
                } else {
                    return None;
                };
                Some((score, e))
            })
            .collect();

        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.len().cmp(&b.1.name.len())));

        let slots_left = MAX_RESULTS.saturating_sub(self.results.len());
        for (_, entry) in scored.into_iter().take(slots_left) {
            self.results.push(entry.clone());
        }

        self.panel_h = if self.results.is_empty() {
            SEARCH_H
        } else {
            SEARCH_H + 10 + (self.results.len() as i32) * ROW_H + 10
        };
        self.render();
    }

    fn execute_selected(&mut self) {
        let Some(entry) = self.results.get(self.selected).cloned() else {
            return;
        };
        self.hide();
        match entry.kind {
            EntryKind::App { path, args } => {
                launch_app(&path, &args);
            }
            EntryKind::CalcResult(val) => {
                // Keep result visible in query if user wants, or launch calc
                let _ = val;
            }
        }
    }

    fn on_char(&mut self, ch: u32) {
        if ch == 0x08 {
            // Backspace
            self.query.pop();
            self.update_results();
            return;
        }
        if ch < 0x20 || ch == 0x7F {
            return;
        }
        if let Some(c) = char::from_u32(ch) {
            if self.query.len() < 80 {
                self.query.push(c);
                self.update_results();
            }
        }
    }

    fn on_key_down(&mut self, vk: u16) {
        if vk == VK_ESCAPE.0 {
            self.hide();
        } else if vk == VK_RETURN.0 {
            self.execute_selected();
        } else if vk == VK_DOWN.0 || vk == VK_TAB.0 {
            if !self.results.is_empty() {
                self.selected = (self.selected + 1) % self.results.len();
                self.render();
            }
        } else if vk == VK_UP.0 {
            if !self.results.is_empty() {
                self.selected = (self.selected + self.results.len() - 1) % self.results.len();
                self.render();
            }
        } else if vk == VK_BACK.0 && self.query.is_empty() {
            // Nothing to delete
        }
    }

    fn hit_test_row(&self, x: i32, y: i32) -> Option<usize> {
        if self.results.is_empty() {
            return None;
        }
        let fx = x - SHADOW_PAD;
        let fy = y - SHADOW_PAD;
        if fx < 8 || fx > PANEL_W - 8 {
            return None;
        }
        let list_top = SEARCH_H + 10;
        if fy < list_top {
            return None;
        }
        let idx = ((fy - list_top) / ROW_H) as usize;
        if idx < self.results.len() {
            Some(idx)
        } else {
            None
        }
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        if let Some(idx) = self.hit_test_row(x, y) {
            if idx != self.selected {
                self.selected = idx;
                self.render();
            }
        }
    }

    fn on_left_up(&mut self, x: i32, y: i32) {
        if let Some(idx) = self.hit_test_row(x, y) {
            self.selected = idx;
            self.execute_selected();
        }
    }

    fn get_or_create_bitmap(
        rt: &ID2D1DCRenderTarget,
        bitmap_cache: &mut HashMap<String, ID2D1Bitmap>,
        icon_cache: &mut IconCache,
        path: &str,
    ) -> Option<ID2D1Bitmap> {
        if path.is_empty() {
            return None;
        }
        if let Some(bmp) = bitmap_cache.get(path) {
            return Some(bmp.clone());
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
        let bmp = unsafe {
            rt.CreateBitmap(
                D2D_SIZE_U {
                    width: icon.width,
                    height: icon.height,
                },
                Some(icon.bgra.as_ptr() as *const std::ffi::c_void),
                icon.width * 4,
                &props,
            )
            .ok()?
        };
        bitmap_cache.insert(path.to_string(), bmp.clone());
        Some(bmp)
    }

    fn render(&mut self) {
        let win_w = PANEL_W + SHADOW_PAD * 2;
        let win_h = self.panel_h + SHADOW_PAD * 2;

        let needs_new = match &self.surface {
            Some(s) => s.width != win_w || s.height != win_h,
            None => true,
        };
        if needs_new {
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
        let pw = PANEL_W as f32;
        let ph = self.panel_h as f32;
        let radius = if self.results.is_empty() {
            (SEARCH_H as f32) * 0.5
        } else {
            22.0
        };
        let is_fluid = self.fluid_energy > 0.02 || (self.pop_scale - 1.0).abs() > 0.005;
        let fluid_geo = if is_fluid {
            unsafe {
                build_fluid_pill_geometry(
                    &self.d2d_factory,
                    ox,
                    oy,
                    pw,
                    ph,
                    radius,
                    self.pop_scale,
                    self.fluid_energy,
                    self.phase,
                )
            }
        } else {
            None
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

            // 1. Soft outer drop shadow
            for (spread, y_off, alpha) in [(9.0, 7.0, 0.14), (4.5, 4.0, 0.22), (1.8, 2.0, 0.30)] {
                if let Ok(sh) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: alpha,
                    },
                    None,
                ) {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: ox - spread,
                            top: oy - spread + y_off,
                            right: ox + pw + spread,
                            bottom: oy + ph + spread + y_off,
                        },
                        radiusX: radius + spread * 0.4,
                        radiusY: radius + spread * 0.4,
                    };
                    rt.FillRoundedRectangle(&rr, &sh);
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

            // 2. Dark obsidian smoked-glass gradient
            let bg_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: 0.10,
                        g: 0.108,
                        b: 0.125,
                        a: 0.94,
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: 0.045,
                        g: 0.048,
                        b: 0.060,
                        a: 0.96,
                    },
                },
            ];
            if let Ok(sc) =
                rt.CreateGradientStopCollection(&bg_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            {
                let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: 0.0, y: oy },
                    endPoint: D2D_POINT_2F { x: 0.0, y: oy + ph },
                };
                if let Ok(bg) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                    if let Some(fg) = &fluid_geo {
                        rt.FillGeometry(fg, &bg, None);
                    } else {
                        rt.FillRoundedRectangle(&panel_rr, &bg);
                    }
                }
            }

            // 3. Top-lit 1px specular border
            let border_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.25 + 0.16 * self.fluid_energy.min(1.0),
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.08,
                    },
                },
            ];
            if let Ok(sc) = rt.CreateGradientStopCollection(
                &border_stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: 0.0, y: oy },
                    endPoint: D2D_POINT_2F { x: 0.0, y: oy + ph },
                };
                if let Ok(bb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                    if let Some(fg) = &fluid_geo {
                        rt.DrawGeometry(fg, &bb, 1.35, None);
                    } else {
                        rt.DrawRoundedRectangle(&panel_rr, &bb, 1.15, None);
                    }
                }
            }

            // 4. Magnifying glass icon on left of search bar
            if let Ok(icon_b) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.72,
                    g: 0.75,
                    b: 0.82,
                    a: 0.90,
                },
                None,
            ) {
                let gx = ox + 30.0;
                let gy = oy + (SEARCH_H as f32) * 0.5 - 1.5;
                rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: gx, y: gy },
                        radiusX: 7.5,
                        radiusY: 7.5,
                    },
                    &icon_b,
                    1.8,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F {
                        x: gx + 5.5,
                        y: gy + 5.5,
                    },
                    D2D_POINT_2F {
                        x: gx + 10.5,
                        y: gy + 10.5,
                    },
                    &icon_b,
                    1.9,
                    None,
                );
            }

            // 5. Search input text or placeholder + subtle caret
            let text_left = ox + 52.0;
            let text_right = ox + pw - 68.0;
            let search_rect = D2D_RECT_F {
                left: text_left,
                top: oy,
                right: text_right,
                bottom: oy + SEARCH_H as f32,
            };

            if self.query.is_empty() {
                if let Ok(ph_b) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.55,
                        g: 0.58,
                        b: 0.65,
                        a: 0.85,
                    },
                    None,
                ) {
                    let wide: Vec<u16> = OsStr::new("Cerca app, comandi o calcola...")
                        .encode_wide()
                        .collect();
                    rt.DrawText(
                        &wide,
                        &self.search_format,
                        &search_rect,
                        &ph_b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            } else if let Ok(tx_b) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.96,
                    g: 0.97,
                    b: 1.0,
                    a: 1.0,
                },
                None,
            ) {
                let wide: Vec<u16> = OsStr::new(&self.query).encode_wide().collect();
                rt.DrawText(
                    &wide,
                    &self.search_format,
                    &search_rect,
                    &tx_b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                // Measure text width to draw crisp caret
                if let Ok(layout) = self.dwrite_factory.CreateTextLayout(
                    &wide,
                    &self.search_format,
                    text_right - text_left,
                    SEARCH_H as f32,
                ) {
                    let mut m = Default::default();
                    if layout.GetMetrics(&mut m).is_ok() {
                        let cx = (text_left + m.widthIncludingTrailingWhitespace + 2.0)
                            .min(text_right - 2.0);
                        rt.DrawLine(
                            D2D_POINT_2F {
                                x: cx,
                                y: oy + 18.0,
                            },
                            D2D_POINT_2F {
                                x: cx,
                                y: oy + SEARCH_H as f32 - 18.0,
                            },
                            &tx_b,
                            1.5,
                            None,
                        );
                    }
                }
            }

            // 6. Subtle "ESC" badge pill on the right of the search bar
            let badge_r = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: ox + pw - 54.0,
                    top: oy + 19.0,
                    right: ox + pw - 18.0,
                    bottom: oy + 41.0,
                },
                radiusX: 6.0,
                radiusY: 6.0,
            };
            if let Ok(bbg) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.08,
                },
                None,
            ) {
                rt.FillRoundedRectangle(&badge_r, &bbg);
            }
            if let Ok(bt) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.68,
                    g: 0.72,
                    b: 0.78,
                    a: 0.90,
                },
                None,
            ) {
                let esc_w: Vec<u16> = OsStr::new("ESC").encode_wide().collect();
                rt.DrawText(
                    &esc_w,
                    &self.badge_format,
                    &badge_r.rect,
                    &bt,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            // 7. Results list
            if !self.results.is_empty() {
                if let Ok(div_b) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.12,
                    },
                    None,
                ) {
                    rt.DrawLine(
                        D2D_POINT_2F {
                            x: ox + 16.0,
                            y: oy + SEARCH_H as f32,
                        },
                        D2D_POINT_2F {
                            x: ox + pw - 16.0,
                            y: oy + SEARCH_H as f32,
                        },
                        &div_b,
                        1.0,
                        None,
                    );
                }

                let sel_bg = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.11,
                    },
                    None,
                );
                let name_b = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.95,
                        g: 0.96,
                        b: 0.99,
                        a: 0.98,
                    },
                    None,
                );
                let sub_b = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.60,
                        g: 0.64,
                        b: 0.72,
                        a: 0.85,
                    },
                    None,
                );

                for (i, entry) in self.results.iter().enumerate() {
                    let row_top = oy + (SEARCH_H + 10 + (i as i32) * ROW_H) as f32;
                    let row_bot = row_top + ROW_H as f32;

                    if i == self.selected {
                        if let Ok(sb) = &sel_bg {
                            let rr = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: ox + 10.0,
                                    top: row_top + 2.0,
                                    right: ox + pw - 10.0,
                                    bottom: row_bot - 2.0,
                                },
                                radiusX: 12.0,
                                radiusY: 12.0,
                            };
                            rt.FillRoundedRectangle(&rr, sb);
                        }
                    }

                    // App icon (28x28)
                    let icon_rect = D2D_RECT_F {
                        left: ox + 22.0,
                        top: row_top + (ROW_H as f32 - 28.0) * 0.5,
                        right: ox + 50.0,
                        bottom: row_top + (ROW_H as f32 + 28.0) * 0.5,
                    };
                    if let Some(bmp) = Self::get_or_create_bitmap(
                        rt,
                        &mut self.bitmap_cache,
                        &mut self.icon_cache,
                        &entry.icon_path,
                    ) {
                        rt.DrawBitmap(
                            &bmp,
                            Some(&icon_rect),
                            1.0,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    } else if let Ok(ph_b) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 0.14,
                        },
                        None,
                    ) {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: icon_rect,
                                radiusX: 7.0,
                                radiusY: 7.0,
                            },
                            &ph_b,
                        );
                    }

                    // Name
                    if let Ok(nb) = &name_b {
                        let wide: Vec<u16> = OsStr::new(&entry.name).encode_wide().collect();
                        let nr = D2D_RECT_F {
                            left: ox + 62.0,
                            top: row_top,
                            right: ox + pw - 110.0,
                            bottom: row_bot,
                        };
                        rt.DrawText(
                            &wide,
                            &self.item_format,
                            &nr,
                            nb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    // Subtitle
                    if let Ok(sb) = &sub_b {
                        let wide: Vec<u16> = OsStr::new(&entry.subtitle).encode_wide().collect();
                        let sr = D2D_RECT_F {
                            left: ox + pw - 110.0,
                            top: row_top,
                            right: ox + pw - 22.0,
                            bottom: row_bot,
                        };
                        rt.DrawText(
                            &wide,
                            &self.sub_format,
                            &sr,
                            sb,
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

fn index_installed_apps() -> Vec<LauncherEntry> {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();

    // Built-in quick system & power commands
    let builtins = [
        ("Impostazioni", "ms-settings:", "", "Sistema", r"C:\Windows\System32\imageres.dll"),
        ("Esplora file", r"C:\Windows\explorer.exe", "", "Sistema", r"C:\Windows\explorer.exe"),
        ("Calcolatrice", "calc.exe", "", "App", r"C:\Windows\System32\calc.exe"),
        ("Gestione attività", "taskmgr.exe", "", "Sistema", r"C:\Windows\System32\Taskmgr.exe"),
        ("Blocco note", "notepad.exe", "", "App", r"C:\Windows\System32\notepad.exe"),
        ("Blocca PC", "rundll32.exe", "user32.dll,LockWorkStation", "Comando", ""),
        ("Riavvia PC", "shutdown.exe", "/r /t 0", "Comando", ""),
        ("Spegni PC", "shutdown.exe", "/s /t 0", "Comando", ""),
    ];
    for (name, path, args, sub, icon) in builtins {
        seen.insert(name.to_lowercase());
        entries.push(LauncherEntry {
            name: name.to_string(),
            name_lower: name.to_lowercase(),
            subtitle: sub.to_string(),
            icon_path: icon.to_string(),
            kind: EntryKind::App {
                path: path.to_string(),
                args: args.to_string(),
            },
        });
    }

    // Scan Start Menu Programs (all users + current user)
    let mut roots = Vec::new();
    if let Ok(pd) = std::env::var("ProgramData") {
        roots.push(PathBuf::from(pd).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Ok(ad) = std::env::var("APPDATA") {
        roots.push(PathBuf::from(ad).join(r"Microsoft\Windows\Start Menu\Programs"));
    }

    for root in roots {
        scan_lnk_dir(&root, 0, &mut seen, &mut entries);
    }

    entries
}

fn scan_lnk_dir(
    dir: &Path,
    depth: usize,
    seen: &mut HashSet<String>,
    out: &mut Vec<LauncherEntry>,
) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_lnk_dir(&path, depth + 1, seen, out);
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
            if lower.contains("uninstall")
                || lower.contains("disinstalla")
                || lower.contains("readme")
                || lower.contains("website")
                || lower.contains("help")
            {
                continue;
            }
            if seen.insert(lower.clone()) {
                let pstr = path.to_string_lossy().to_string();
                out.push(LauncherEntry {
                    name: stem.to_string(),
                    name_lower: lower,
                    subtitle: "App".to_string(),
                    icon_path: pstr.clone(),
                    kind: EntryKind::App {
                        path: pstr,
                        args: String::new(),
                    },
                });
            }
        }
    }
}

/// Tiny safe recursive-descent arithmetic evaluator (`+`, `-`, `*`, `/`, `(`, `)`).
fn eval_math_expr(input: &str) -> Option<f64> {
    if !input.chars().any(|c| "+-*/".contains(c)) {
        return None;
    }
    let bytes: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if bytes.is_empty() {
        return None;
    }
    let mut pos = 0;
    let val = parse_add(&bytes, &mut pos)?;
    if pos == bytes.len() && val.is_finite() {
        Some(val)
    } else {
        None
    }
}

fn parse_add(s: &[u8], pos: &mut usize) -> Option<f64> {
    let mut left = parse_mul(s, pos)?;
    while *pos < s.len() {
        match s[*pos] {
            b'+' => {
                *pos += 1;
                left += parse_mul(s, pos)?;
            }
            b'-' => {
                *pos += 1;
                left -= parse_mul(s, pos)?;
            }
            _ => break,
        }
    }
    Some(left)
}

fn parse_mul(s: &[u8], pos: &mut usize) -> Option<f64> {
    let mut left = parse_atom(s, pos)?;
    while *pos < s.len() {
        match s[*pos] {
            b'*' => {
                *pos += 1;
                left *= parse_atom(s, pos)?;
            }
            b'/' => {
                *pos += 1;
                let right = parse_atom(s, pos)?;
                if right.abs() < 1e-12 {
                    return None;
                }
                left /= right;
            }
            _ => break,
        }
    }
    Some(left)
}

fn parse_atom(s: &[u8], pos: &mut usize) -> Option<f64> {
    if *pos >= s.len() {
        return None;
    }
    if s[*pos] == b'-' {
        *pos += 1;
        return Some(-parse_atom(s, pos)?);
    }
    if s[*pos] == b'(' {
        *pos += 1;
        let v = parse_add(s, pos)?;
        if *pos < s.len() && s[*pos] == b')' {
            *pos += 1;
            return Some(v);
        }
        return None;
    }
    let start = *pos;
    while *pos < s.len() && (s[*pos].is_ascii_digit() || s[*pos] == b'.') {
        *pos += 1;
    }
    if start == *pos {
        return None;
    }
    std::str::from_utf8(&s[start..*pos]).ok()?.parse::<f64>().ok()
}

unsafe extern "system" fn launcher_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LauncherWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let launcher = &mut *ptr;

    match msg {
        WM_TIMER => {
            if wparam.0 == TIMER_LAUNCHER_FLUID {
                launcher.tick_fluid();
            }
            LRESULT(0)
        }
        WM_CHAR => {
            launcher.on_char(wparam.0 as u32);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            launcher.on_key_down(wparam.0 as u16);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            launcher.on_mouse_move(x, y);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            launcher.on_left_up(x, y);
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                launcher.hide();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
