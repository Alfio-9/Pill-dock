use crate::alt_tab::{
    AltTabWindow, ALT_TAB_OPEN, WM_ALT_TAB_CANCEL, WM_ALT_TAB_COMMIT, WM_ALT_TAB_DIR,
    WM_ALT_TAB_STEP,
};
use crate::audio_viz::{AudioVisualizer, AudioVizSnapshot};
use crate::calendar::CalendarWindow;
use crate::config::{
    AutoHideMode, DockClickAction, DockConfig, IndicatorStyle, MusicCardCorner, MusicPosition,
    RadialAction,
};
use crate::control_center::{
    ControlCenterWindow, TOP_CMD_OPEN_LAUNCHER, TOP_CMD_OPEN_SETTINGS, TOP_CMD_REFRESH_WEATHER,
    TOP_CMD_TOGGLE_CALENDAR, TOP_CMD_TOGGLE_CC, TOP_CMD_TOGGLE_MUTE, TOP_CMD_TOGGLE_TIMER,
    TOP_CMD_TOGGLE_WEATHER, TOP_CMD_VOL_DOWN, TOP_CMD_VOL_UP, WM_TOP_ISLAND_CMD,
};
use crate::sticky_note::{StickyNoteWindow, WM_NOTE_CHANGED, WM_TOGGLE_NOTE};
use crate::timer_popup::TimerPopupWindow;
use crate::weather_popup::WeatherPopupWindow;
use crate::focus_dimmer::FocusDimmer;
use crate::icons::IconCache;
use crate::launcher::LauncherWindow;
use crate::layered::{create_shared_dc_rt, trim_working_set, LayeredSurface};
use crate::media::{MediaCommand, MediaController, MediaState};
use crate::music_card::{
    decode_owner_cmd, MusicCardWindow, MUSIC_CMD_POS_SAVED, MUSIC_CMD_REDOCK, MUSIC_CMD_VOL_DOWN,
    MUSIC_CMD_VOL_UP, WM_MUSIC_CARD_CMD,
};
use crate::osd::OsdWindow;
use crate::preview::PreviewWindow;
use crate::radial_menu::{RadialMenuWindow, WM_OPEN_RADIAL, WM_RADIAL_CMD};
use crate::settings::{
    SettingsWindow, WM_SETTINGS_CHANGED, WM_SETTINGS_REFRESH_WALLPAPER, WM_SETTINGS_TEST_NOTIF,
};
use crate::start_menu::{open_native_windows_start, StartMenuWindow, WM_TOGGLE_START};
use crate::taskbar::TaskbarGuard;
use crate::tooltip::TooltipWindow;
use crate::top_island::TopIslandWindow;
use crate::touchpad::{register_touchpad_raw_input, TouchpadEvent, TouchpadGestureTracker};
use crate::tray::{
    TrayIcon, CMD_TRAY_ALWAYS_HIDE, CMD_TRAY_ALWAYS_VISIBLE, CMD_TRAY_EXIT, CMD_TRAY_OPEN_CONFIG,
    CMD_TRAY_RELOAD, CMD_TRAY_SETTINGS, CMD_TRAY_SMART, CMD_TRAY_TOGGLE_MAGNIFICATION,
    CMD_TRAY_TOGGLE_MUSIC, CMD_TRAY_TOGGLE_NATIVE_TASKBAR, WM_TRAYICON,
};
use crate::wallpaper_accent::WallpaperAccentWatcher;
use crate::win_notifications::{format_notification_banner, WinNotificationWatcher};
use crate::window_border::WindowBorder;
use crate::windows_tracker::{
    activate_or_toggle_item, build_dock_items, close_item_windows, cycle_item_window,
    is_any_window_overlapping, is_fullscreen_active, is_game_active, launch_app, DockItem,
};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::Instant;
use windows::core::{w, Interface, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, ReleaseCapture, SendInput, SetCapture, TrackMouseEvent,
    UnregisterHotKey, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MOD_ALT,
    MOD_CONTROL, MOD_SHIFT, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_CONTROL, VK_DOWN,
    VK_ESCAPE, VK_LEFT, VK_LMENU, VK_LWIN, VK_MENU, VK_RIGHT, VK_RMENU, VK_RWIN, VK_SHIFT,
    VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, IShellLinkW, ShellLink, HDROP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallNextHookEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, KillTimer, LoadCursorW,
    PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, SetWindowPos, SetWindowsHookExW, TrackPopupMenu, UnhookWindowsHookEx,
    WindowFromPoint, CREATESTRUCTW, EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, GWLP_USERDATA, HHOOK, HWND_TOPMOST,
    IDC_HAND, KBDLLHOOKSTRUCT, MF_SEPARATOR, MF_STRING, MSLLHOOKSTRUCT, OBJID_WINDOW,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_DESTROY,
    WM_DROPFILES, WM_HOTKEY, WM_INPUT, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN,
    WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WS_VISIBLE,
};

const TIMER_POLL: usize = 1;
const TIMER_ANIM: usize = 2;

static mut GLOBAL_DOCK_PTR: *mut DockApp = std::ptr::null_mut();
static DOCK_BUSY: AtomicBool = AtomicBool::new(false);
static HOOK_DOCK_HWND: AtomicIsize = AtomicIsize::new(0);
static HOOK_RADIAL_ENABLED: AtomicBool = AtomicBool::new(false);
static HOOK_INTERCEPT_WIN: AtomicBool = AtomicBool::new(false);
static HOOK_ALT_TAB_ENABLED: AtomicBool = AtomicBool::new(false);
static HOOK_GAME_ACTIVE: AtomicBool = AtomicBool::new(false);
static SUPPRESS_NEXT_RBUTTONUP: AtomicBool = AtomicBool::new(false);
static WIN_KEY_DOWN: AtomicBool = AtomicBool::new(false);
static WIN_COMBO_USED: AtomicBool = AtomicBool::new(false);

/// RAII re-entrancy guard preventing overlapping `&mut DockApp` borrows across
/// Win32 modal loops (`TrackPopupMenu`), synchronous messages, and `WinEventHook` callbacks.
struct BusyGuard(&'static AtomicBool);

impl BusyGuard {
    #[inline]
    fn try_enter(flag: &'static AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| Self(flag))
    }
}

impl Drop for BusyGuard {
    #[inline]
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
const HOTKEY_RESTORE_TASKBAR: i32 = 1;
const HOTKEY_LAUNCHER: i32 = 2;

const CMD_ITEM_LAUNCH: usize = 2001;
const CMD_ITEM_TOGGLE_PIN: usize = 2002;
const CMD_ITEM_CLOSE: usize = 2003;

const HORIZONTAL_PADDING: f32 = 16.0;
const DIVIDER_SLOT_WIDTH: f32 = 16.0;
const MUSIC_SECTION_WIDTH: f32 = 212.0;

/// Transparent padding around the pill inside the layered window
const SIDE_PAD: i32 = 16;
const TOP_PAD: i32 = 40; // generous headroom so magnified & tilted icons pop cleanly above the pill
const BOTTOM_PAD: i32 = 12;

struct ItemSlot {
    index: usize,
    left: f32,
    right: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MediaButton {
    Prev,
    PlayPause,
    Next,
}

struct MusicLayout {
    section_left: f32,
    section_right: f32,
    divider_x: f32,
    art_rect: D2D_RECT_F,
    title_rect: D2D_RECT_F,
    artist_rect: D2D_RECT_F,
    prev_rect: D2D_RECT_F,
    play_rect: D2D_RECT_F,
    next_rect: D2D_RECT_F,
}

pub struct DockApp {
    pub hwnd: HWND,
    config: DockConfig,
    d2d_factory: ID2D1Factory,
    shared_rt: ID2D1DCRenderTarget,
    title_format: IDWriteTextFormat,
    artist_format: IDWriteTextFormat,
    surface: Option<LayeredSurface>,
    bitmap_cache: HashMap<String, ID2D1Bitmap>,
    art_bitmap: Option<(String, ID2D1Bitmap)>,
    icon_cache: IconCache,
    taskbar_guard: TaskbarGuard,
    tooltip: TooltipWindow,
    preview: Box<PreviewWindow>,
    music_card: Option<Box<MusicCardWindow>>,
    launcher: Option<Box<LauncherWindow>>,
    osd: Option<Box<OsdWindow>>,
    settings: Option<Box<SettingsWindow>>,
    top_island: Option<Box<TopIslandWindow>>,
    control_center: Option<Box<ControlCenterWindow>>,
    calendar: Option<Box<CalendarWindow>>,
    weather_popup: Option<Box<WeatherPopupWindow>>,
    timer_popup: Option<Box<TimerPopupWindow>>,
    sticky_note: Option<Box<StickyNoteWindow>>,
    start_menu: Option<Box<StartMenuWindow>>,
    radial_menu: Option<Box<RadialMenuWindow>>,
    window_border: Option<WindowBorder>,
    focus_dimmer: Option<FocusDimmer>,
    alt_tab: Option<Box<AltTabWindow>>,
    touchpad: TouchpadGestureTracker,
    wallpaper_watcher: WallpaperAccentWatcher,
    notif_watcher: WinNotificationWatcher,
    win_event_hooks: Vec<HWINEVENTHOOK>,
    mouse_hook: Option<HHOOK>,
    kbd_hook: Option<HHOOK>,
    media: MediaController,
    media_state: Option<MediaState>,
    audio_viz: AudioVisualizer,
    viz_snap: AudioVizSnapshot,
    tray: Option<TrayIcon>,

    items: Vec<DockItem>,
    slots: Vec<ItemSlot>,
    start_btn_rect: Option<D2D_RECT_F>,
    start_div_x: Option<f32>,
    hovered_start: bool,
    start_hover_anim: f32,
    start_mag_scale: f32,
    start_mag_tilt: f32,
    divider_x: Option<f32>,
    music_layout: Option<MusicLayout>,

    // Geometry & monitor (pill dimensions, excluding pads)
    monitor_rect: RECT,
    pill_width: i32,
    display_pill_width: f32,
    width_vel: f32,
    width_initialized: bool,
    pill_height: i32,
    base_x: i32,
    base_y: i32,

    // Hover, magnification, liquid specular glow, bounce & equalizer state
    hovered_index: Option<usize>,
    hovered_media_btn: Option<MediaButton>,
    mouse_x_in_pill: Option<f32>,
    cursor_glow_x: Option<f32>,
    glow_opacity: f32,
    hover_anim: Vec<f32>,
    mag_scales: Vec<f32>,
    mag_tilts: Vec<f32>,
    bounce_anim: Vec<f32>,
    eq_phase: f32,
    tracking_mouse: bool,

    drag_candidate_idx: Option<usize>,
    drag_start_x: f32,
    drag_current_x: f32,
    is_dragging: bool,
    music_drag_candidate: bool,
    music_drag_start_x: f32,
    music_drag_start_y: f32,

    // Smart auto-hide state
    target_hidden: bool,
    hide_progress: f32,
    last_interaction: Instant,
    anim_running: bool,
}

impl DockApp {
    pub fn create(hinstance: HINSTANCE) -> windows::core::Result<Box<Self>> {
        let config = DockConfig::load_or_create();
        let d2d_factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let shared_rt = create_shared_dc_rt(&d2d_factory)?;
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let title_format = unsafe {
            let f = dwrite.CreateTextFormat(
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
        let artist_format = unsafe {
            let f = dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                10.5,
                w!("it-IT"),
            )?;
            let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            f
        };

        let tooltip = TooltipWindow::new(hinstance, shared_rt.clone(), dwrite.clone())?;
        let preview = PreviewWindow::new(hinstance, d2d_factory.clone(), &dwrite)?;
        let media = MediaController::start();

        let monitor_rect = primary_monitor_rect();
        let pill_height = config.appearance.height.clamp(40, 76);
        let init_width = 240;
        let taskbar_guard = TaskbarGuard::new(config.behavior.hide_native_taskbar);
        let audio_viz = AudioVisualizer::new(config.appearance.audio_visualizer_enabled);

        let mut app = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            config,
            d2d_factory,
            shared_rt: shared_rt.clone(),
            title_format,
            artist_format,
            surface: None,
            bitmap_cache: HashMap::new(),
            art_bitmap: None,
            icon_cache: IconCache::new(),
            taskbar_guard,
            tooltip,
            preview,
            music_card: None,
            launcher: None,
            osd: None,
            settings: None,
            top_island: None,
            control_center: None,
            calendar: None,
            weather_popup: None,
            timer_popup: None,
            sticky_note: None,
            start_menu: None,
            radial_menu: None,
            window_border: None,
            focus_dimmer: None,
            alt_tab: None,
            touchpad: TouchpadGestureTracker::new(),
            wallpaper_watcher: WallpaperAccentWatcher::new(),
            notif_watcher: WinNotificationWatcher::new(),
            win_event_hooks: Vec::new(),
            mouse_hook: None,
            kbd_hook: None,
            media,
            media_state: None,
            audio_viz,
            viz_snap: AudioVizSnapshot::default(),
            tray: None,
            items: Vec::new(),
            slots: Vec::new(),
            start_btn_rect: None,
            start_div_x: None,
            hovered_start: false,
            start_hover_anim: 0.0,
            start_mag_scale: 1.0,
            start_mag_tilt: 0.0,
            divider_x: None,
            music_layout: None,
            monitor_rect,
            pill_width: init_width,
            display_pill_width: init_width as f32,
            width_vel: 0.0,
            width_initialized: false,
            pill_height,
            base_x: 0,
            base_y: 0,
            hovered_index: None,
            hovered_media_btn: None,
            mouse_x_in_pill: None,
            cursor_glow_x: None,
            glow_opacity: 0.0,
            hover_anim: Vec::new(),
            mag_scales: Vec::new(),
            mag_tilts: Vec::new(),
            bounce_anim: Vec::new(),
            eq_phase: 0.0,
            tracking_mouse: false,
            drag_candidate_idx: None,
            drag_start_x: 0.0,
            drag_current_x: 0.0,
            is_dragging: false,
            music_drag_candidate: false,
            music_drag_start_x: 0.0,
            music_drag_start_y: 0.0,
            target_hidden: false,
            hide_progress: 0.0,
            last_interaction: Instant::now(),
            anim_running: false,
        });

        unsafe {
            let class_name = w!("PillDockMainClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(dock_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *app as *mut DockApp as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                class_name,
                w!("PillDock"),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                init_width + SIDE_PAD * 2,
                pill_height + TOP_PAD + BOTTOM_PAD,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            app.hwnd = hwnd;
            DragAcceptFiles(hwnd, true);
            register_touchpad_raw_input(hwnd);
            app.music_card = MusicCardWindow::new(
                hinstance,
                hwnd,
                app.d2d_factory.clone(),
                shared_rt.clone(),
                &dwrite,
            )
            .ok();
            if app.config.music_card.detached {
                if let Some(mc) = &mut app.music_card {
                    mc.restore_detached_state(
                        app.config.music_card.x,
                        app.config.music_card.y,
                        app.monitor_rect,
                    );
                }
            }
            app.osd = OsdWindow::new(
                hinstance,
                app.d2d_factory.clone(),
                shared_rt.clone(),
                &dwrite,
            )
            .ok();
            app.settings = SettingsWindow::new(
                hinstance,
                hwnd,
                shared_rt.clone(),
                &dwrite,
                app.config.clone(),
            )
            .ok();
            app.top_island = TopIslandWindow::new(
                hinstance,
                hwnd,
                app.d2d_factory.clone(),
                shared_rt.clone(),
                &dwrite,
            )
            .ok();
            app.control_center = ControlCenterWindow::new(
                hinstance,
                hwnd,
                app.d2d_factory.clone(),
                shared_rt.clone(),
                &dwrite,
            )
            .ok();
            app.calendar = CalendarWindow::new(hinstance, shared_rt.clone(), &dwrite).ok();
            app.weather_popup =
                WeatherPopupWindow::new(hinstance, hwnd, shared_rt.clone(), &dwrite).ok();
            app.timer_popup = TimerPopupWindow::new(hinstance, shared_rt.clone(), &dwrite).ok();
            app.sticky_note = StickyNoteWindow::new(
                hinstance,
                hwnd,
                shared_rt.clone(),
                dwrite.clone(),
                app.config.sticky_note.clone(),
            )
            .ok();
            app.start_menu = StartMenuWindow::new(hinstance, shared_rt.clone(), &dwrite).ok();
            app.radial_menu = RadialMenuWindow::new(
                hinstance,
                hwnd,
                app.d2d_factory.clone(),
                shared_rt.clone(),
                &dwrite,
            )
            .ok();
            app.window_border = WindowBorder::new(hinstance, shared_rt.clone()).ok();
            app.focus_dimmer = FocusDimmer::new(hinstance).ok();
            app.alt_tab = AltTabWindow::new(hinstance, app.d2d_factory.clone(), &dwrite).ok();
            app.launcher = LauncherWindow::new(
                hinstance,
                app.d2d_factory.clone(),
                shared_rt,
                dwrite,
            )
            .ok();

            // Initialize dynamic Material You accent immediately if enabled
            app.wallpaper_watcher.poll(
                app.config.appearance.wallpaper_accent_enabled,
                true,
                app.config.appearance.wallpaper_accent_boost,
            );

            app.tray = Some(TrayIcon::add(hwnd));
            app.refresh_items();
            app.render();
            trim_working_set();

            let _ = RegisterHotKey(
                hwnd,
                HOTKEY_RESTORE_TASKBAR,
                MOD_CONTROL | MOD_ALT | MOD_SHIFT,
                'R' as u32,
            );
            let _ = RegisterHotKey(hwnd, HOTKEY_LAUNCHER, MOD_ALT, VK_SPACE.0 as u32);

            SetTimer(hwnd, TIMER_POLL, 250, None);

            // Real-time WinEventHooks for zero-lag 60-144Hz active window border tracking
            GLOBAL_DOCK_PTR = &mut *app as *mut DockApp;
            HOOK_DOCK_HWND.store(hwnd.0 as isize, Ordering::Release);
            app.sync_hook_flags();
            let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
            let h1 = SetWinEventHook(
                EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_LOCATIONCHANGE,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            );
            let h2 = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            );
            let h3 = SetWinEventHook(
                EVENT_SYSTEM_MINIMIZESTART,
                EVENT_SYSTEM_MINIMIZEEND,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            );
            for h in [h1, h2, h3] {
                if !h.is_invalid() {
                    app.win_event_hooks.push(h);
                }
            }
            if let Ok(mh) = SetWindowsHookExW(WH_MOUSE_LL, Some(desktop_mouse_hook), hinstance, 0) {
                app.mouse_hook = Some(mh);
            }
            if let Ok(kh) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(win_key_hook), hinstance, 0) {
                app.kbd_hook = Some(kh);
            }
        }

        Ok(app)
    }

    fn toggle_start_menu(&mut self) {
        self.monitor_rect = primary_monitor_rect();
        if self.config.start_menu.use_custom_start {
            let dock_top_y = self.monitor_rect.bottom
                - self.pill_height
                - self.config.appearance.bottom_margin
                - 14;
            let cfg = self.config.start_menu.clone();
            let accent = self.config.appearance.effective_accent();
            let pinned = self.config.pinned.clone();
            let mon = self.monitor_rect;
            if let Some(sm) = &mut self.start_menu {
                sm.toggle(&cfg, accent, &pinned, dock_top_y, mon);
            }
        } else {
            open_native_windows_start();
        }
    }

    fn is_inline_music_playing(&self) -> bool {
        self.config.appearance.show_music_pill
            && !self.is_music_detached()
            && self
                .media_state
                .as_ref()
                .map(|m| m.is_playing)
                .unwrap_or(false)
    }

    fn is_music_detached(&self) -> bool {
        self.music_card
            .as_ref()
            .map(|c| c.detached)
            .unwrap_or(false)
    }

    fn ignore_hwnds(&self) -> Vec<HWND> {
        let mut v = vec![self.hwnd, self.tooltip.hwnd, self.preview.hwnd];
        if let Some(mc) = &self.music_card {
            v.push(mc.hwnd);
        }
        if let Some(ln) = &self.launcher {
            v.push(ln.hwnd);
        }
        if let Some(osd) = &self.osd {
            v.push(osd.hwnd);
        }
        if let Some(st) = &self.settings {
            v.push(st.hwnd);
        }
        if let Some(ti) = &self.top_island {
            v.push(ti.hwnd);
        }
        if let Some(cc) = &self.control_center {
            v.push(cc.hwnd);
        }
        if let Some(cal) = &self.calendar {
            v.push(cal.hwnd);
        }
        if let Some(wp) = &self.weather_popup {
            v.push(wp.hwnd);
        }
        if let Some(tp) = &self.timer_popup {
            v.push(tp.hwnd);
        }
        if let Some(sn) = &self.sticky_note {
            v.push(sn.hwnd);
        }
        if let Some(sm) = &self.start_menu {
            v.push(sm.hwnd);
        }
        if let Some(rm) = &self.radial_menu {
            v.push(rm.hwnd);
        }
        if let Some(wb) = &self.window_border {
            v.push(wb.hwnd);
        }
        if let Some(fd) = &self.focus_dimmer {
            v.push(fd.hwnd);
        }
        if let Some(at) = &self.alt_tab {
            v.push(at.hwnd);
        }
        v
    }

    fn current_surface_width(&self) -> i32 {
        self.surface
            .as_ref()
            .map(|s| s.width)
            .unwrap_or(self.pill_width + SIDE_PAD * 2)
    }

    fn pill_origin_x_in_surface(&self) -> f32 {
        (self.current_surface_width() as f32 - self.display_pill_width) * 0.5
    }

    fn current_window_pos(&self) -> (i32, i32) {
        let hidden_offset = ((self.pill_height
            + self.config.appearance.bottom_margin
            + TOP_PAD
            + BOTTOM_PAD
            + 8) as f32
            * self.hide_progress)
            .round() as i32;
        let mon_w = self.monitor_rect.right - self.monitor_rect.left;
        let surf_w = self.current_surface_width();
        let wx = self.monitor_rect.left + (mon_w - surf_w) / 2;
        (wx, self.base_y - TOP_PAD + hidden_offset)
    }

    fn resting_rect(&self) -> RECT {
        RECT {
            left: self.base_x,
            top: self.base_y,
            right: self.base_x + self.pill_width,
            bottom: self.base_y + self.pill_height + self.config.appearance.bottom_margin,
        }
    }

    fn refresh_items(&mut self) {
        if self.is_dragging {
            return;
        }
        self.monitor_rect = primary_monitor_rect();
        let new_items = build_dock_items(&self.config, &self.ignore_hwnds());

        let new_media = if self.config.appearance.show_music_pill {
            self.media.snapshot()
        } else {
            None
        };

        let media_changed = match (&self.media_state, &new_media) {
            (None, None) => false,
            (Some(a), Some(b)) => a.track_key != b.track_key || a.is_playing != b.is_playing,
            _ => true,
        };

        let items_changed = new_items.len() != self.items.len()
            || new_items.iter().zip(&self.items).any(|(a, b)| {
                a.key != b.key
                    || a.pinned != b.pinned
                    || a.is_focused != b.is_focused
                    || a.hwnds.len() != b.hwnds.len()
            });

        if items_changed || media_changed || self.items.is_empty() {
            self.items = new_items;
            self.media_state = new_media;
            if let Some(mc) = &mut self.music_card {
                mc.update_media(self.media_state.clone(), self.monitor_rect);
            }
            self.hover_anim.resize(self.items.len(), 0.0);
            self.mag_scales.resize(self.items.len(), 1.0);
            self.mag_tilts.resize(self.items.len(), 0.0);
            self.bounce_anim.resize(self.items.len(), 0.0);
            if self.is_inline_music_playing() && self.hide_progress < 0.9 {
                self.ensure_anim_timer();
            }
            if let Some(h) = self.hovered_index {
                if h >= self.items.len() {
                    self.hovered_index = None;
                    self.tooltip.hide();
                    self.preview.hide();
                }
            }
            self.compute_layout();
            self.render();
        }
    }

    fn compute_layout(&mut self) {
        self.slots.clear();
        self.start_btn_rect = None;
        self.start_div_x = None;
        self.divider_x = None;
        self.music_layout = None;

        self.pill_height = self.config.appearance.height.clamp(40, 76);
        let ph = self.pill_height as f32;
        let show_inline_music = self.config.appearance.show_music_pill
            && self.media_state.is_some()
            && !self.is_music_detached()
            && self.config.music_card.position != MusicPosition::Floating;
        let music_on_left =
            show_inline_music && self.config.music_card.position == MusicPosition::DockLeft;

        let build_music_layout = |start_x: f32, div_x: f32| -> MusicLayout {
            let art_sz = (ph - 20.0).clamp(26.0, 38.0);
            let art_x = start_x + 4.0;
            let art_y = (ph - art_sz) * 0.5;
            let art_rect = D2D_RECT_F {
                left: art_x,
                top: art_y,
                right: art_x + art_sz,
                bottom: art_y + art_sz,
            };

            let btn_sz = 22.0;
            let btn_gap = 2.0;
            let controls_w = btn_sz * 3.0 + btn_gap * 2.0;
            let controls_right = start_x + MUSIC_SECTION_WIDTH - 4.0;
            let controls_left = controls_right - controls_w;
            let btn_y = (ph - btn_sz) * 0.5;

            let prev_rect = D2D_RECT_F {
                left: controls_left,
                top: btn_y,
                right: controls_left + btn_sz,
                bottom: btn_y + btn_sz,
            };
            let play_rect = D2D_RECT_F {
                left: prev_rect.right + btn_gap,
                top: btn_y,
                right: prev_rect.right + btn_gap + btn_sz,
                bottom: btn_y + btn_sz,
            };
            let next_rect = D2D_RECT_F {
                left: play_rect.right + btn_gap,
                top: btn_y,
                right: play_rect.right + btn_gap + btn_sz,
                bottom: btn_y + btn_sz,
            };

            let text_left = art_rect.right + 8.0;
            let text_right = (controls_left - 6.0).max(text_left + 20.0);
            let title_rect = D2D_RECT_F {
                left: text_left,
                top: ph * 0.5 - 15.0,
                right: text_right,
                bottom: ph * 0.5 + 1.0,
            };
            let artist_rect = D2D_RECT_F {
                left: text_left,
                top: ph * 0.5,
                right: text_right,
                bottom: ph * 0.5 + 14.0,
            };

            MusicLayout {
                section_left: start_x,
                section_right: start_x + MUSIC_SECTION_WIDTH,
                divider_x: div_x,
                art_rect,
                title_rect,
                artist_rect,
                prev_rect,
                play_rect,
                next_rect,
            }
        };

        let item_w = self.config.appearance.item_width;
        let has_pinned = self.items.iter().any(|i| i.pinned);
        let has_unpinned = self.items.iter().any(|i| !i.pinned);
        let mut x = HORIZONTAL_PADDING;
        let mut divider_inserted = false;

        if self.config.start_menu.show_dock_button {
            let btn_w = item_w.clamp(38.0, 52.0);
            let sms = if self.config.appearance.magnification_enabled {
                self.start_mag_scale
            } else {
                1.0
            };
            let dyn_w = btn_w + (sms - 1.0).max(0.0) * btn_w * 0.58;
            self.start_btn_rect = Some(D2D_RECT_F {
                left: x,
                top: 4.0,
                right: x + dyn_w,
                bottom: ph - 4.0,
            });
            x += dyn_w;
            self.start_div_x = Some(x + DIVIDER_SLOT_WIDTH * 0.5);
            x += DIVIDER_SLOT_WIDTH;
        }

        if music_on_left {
            let start_x = x;
            x += MUSIC_SECTION_WIDTH;
            let div_x = x + DIVIDER_SLOT_WIDTH * 0.5;
            x += DIVIDER_SLOT_WIDTH;
            self.music_layout = Some(build_music_layout(start_x, div_x));
        }

        for (idx, item) in self.items.iter().enumerate() {
            if has_pinned && has_unpinned && !item.pinned && !divider_inserted {
                self.divider_x = Some(x + DIVIDER_SLOT_WIDTH * 0.5);
                x += DIVIDER_SLOT_WIDTH;
                divider_inserted = true;
            }
            let ms = if self.config.appearance.magnification_enabled {
                self.mag_scales.get(idx).copied().unwrap_or(1.0)
            } else {
                1.0
            };
            let dyn_w = item_w + (ms - 1.0).max(0.0) * item_w * 0.58;
            self.slots.push(ItemSlot {
                index: idx,
                left: x,
                right: x + dyn_w,
            });
            x += dyn_w;
        }

        // Optional Music Pill section on the right, separated by a vertical hairline divider
        if show_inline_music && !music_on_left {
            let div_x = x + DIVIDER_SLOT_WIDTH * 0.5;
            x += DIVIDER_SLOT_WIDTH;
            let start_x = x;
            self.music_layout = Some(build_music_layout(start_x, div_x));
            x += MUSIC_SECTION_WIDTH;
        }

        let total_w = (x + HORIZONTAL_PADDING).ceil() as i32;
        self.pill_width = total_w.max(96);
        if !self.width_initialized {
            self.display_pill_width = self.pill_width as f32;
            self.width_initialized = true;
        } else if (self.display_pill_width - self.pill_width as f32).abs() > 0.5 {
            self.ensure_anim_timer();
        }

        let mon_w = self.monitor_rect.right - self.monitor_rect.left;
        self.base_x = self.monitor_rect.left + (mon_w - self.pill_width) / 2;
        self.base_y =
            self.monitor_rect.bottom - self.pill_height - self.config.appearance.bottom_margin;
    }

    fn present_position(&self) {
        if let Some(surf) = &self.surface {
            let (wx, wy) = self.current_window_pos();
            surf.present(self.hwnd, wx, wy);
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
            }
        }
    }

    fn update_auto_hide_state(&mut self) {
        if self.is_dragging {
            return;
        }

        let mut cursor = POINT::default();
        let _ = unsafe { GetCursorPos(&mut cursor) };

        let over_preview = self.preview.is_cursor_inside();

        // Hide preview if cursor left both the dock and the preview window
        if self.preview.is_visible() && !over_preview && self.hovered_index.is_none() {
            self.preview.hide();
        }

        let trigger = self.config.behavior.hover_trigger_px.max(6);
        let at_bottom_edge = cursor.y >= self.monitor_rect.bottom - trigger
            && cursor.x >= self.base_x - 80
            && cursor.x <= self.base_x + self.pill_width + 80;

        let over_dock = (!self.target_hidden
            && cursor.x >= self.base_x - 32
            && cursor.x <= self.base_x + self.pill_width + 32
            && cursor.y >= self.base_y - 28
            && cursor.y <= self.monitor_rect.bottom)
            || over_preview;

        if at_bottom_edge || over_dock {
            self.last_interaction = Instant::now();
        }

        let ignore = self.ignore_hwnds();
        let game_active = self.config.behavior.hide_on_fullscreen
            && is_game_active(&ignore, self.monitor_rect);
        let fullscreen = self.config.behavior.hide_on_fullscreen
            && (game_active || is_fullscreen_active(&ignore, self.monitor_rect));

        let delay_ms = self.config.behavior.hide_delay_ms.max(800);
        let elapsed_ms = self.last_interaction.elapsed().as_millis() as u64;

        let should_hide = if game_active {
            // Completely locked hidden during games, even if mouse hits the bottom edge
            true
        } else if fullscreen {
            !(at_bottom_edge || (over_dock && elapsed_ms < delay_ms))
        } else {
            match self.config.behavior.auto_hide_mode {
                AutoHideMode::AlwaysVisible => false,
                AutoHideMode::AlwaysHide => {
                    !(at_bottom_edge || over_dock) && elapsed_ms >= delay_ms
                }
                AutoHideMode::Smart => {
                    if at_bottom_edge || over_dock {
                        false
                    } else if elapsed_ms < delay_ms {
                        self.target_hidden
                    } else {
                        is_any_window_overlapping(&self.ignore_hwnds(), self.resting_rect())
                    }
                }
            }
        };

        if should_hide != self.target_hidden {
            self.target_hidden = should_hide;
            if should_hide {
                self.hovered_index = None;
                self.hovered_media_btn = None;
                self.mouse_x_in_pill = None;
                self.cursor_glow_x = None;
                self.tooltip.hide();
                self.preview.hide();
            }
            self.ensure_anim_timer();
        } else if !should_hide && self.is_inline_music_playing() {
            self.ensure_anim_timer();
        }
    }

    fn ensure_anim_timer(&mut self) {
        if !self.anim_running {
            self.anim_running = true;
            unsafe {
                SetTimer(self.hwnd, TIMER_ANIM, 16, None);
            }
        }
    }

    fn tick_animation(&mut self) {
        let mut active = false;

        // 1. Slide animation
        let target_h = if self.target_hidden { 1.0 } else { 0.0 };
        let diff_h = target_h - self.hide_progress;
        if diff_h.abs() > 0.004 {
            let speed = if self.target_hidden { 0.18 } else { 0.28 };
            self.hide_progress += diff_h * speed;
            self.present_position();
            active = true;
        } else if (self.hide_progress - target_h).abs() > 0.0 {
            self.hide_progress = target_h;
            self.present_position();
        }

        // 1b. Elastic spring-damper width resizing when apps open/close or music starts/stops
        let mut needs_redraw = false;
        let target_w = self.pill_width as f32;
        let wdiff = target_w - self.display_pill_width;
        if wdiff.abs() > 0.35 || self.width_vel.abs() > 0.12 {
            self.width_vel = (self.width_vel + wdiff * 0.24) * 0.66;
            self.display_pill_width = (self.display_pill_width + self.width_vel).max(80.0);
            active = true;
            needs_redraw = true;
        } else if (self.display_pill_width - target_w).abs() > 0.0 || self.width_vel != 0.0 {
            self.display_pill_width = target_w;
            self.width_vel = 0.0;
            needs_redraw = true;
        }

        // 2. Per-icon hover highlight + macOS/Lucent-style magnification wave with tilt & dynamic push
        let mag_enabled = self.config.appearance.magnification_enabled && !self.is_dragging;
        let mag_max = self.config.appearance.magnification_scale.clamp(1.0, 1.75);
        let mag_radius = self.config.appearance.item_width * 2.15;
        let mut mag_changed = false;

        // 2a. Start button smooth hover + magnification wave + tilt
        if let Some(sr) = self.start_btn_rect {
            let target_h = if self.hovered_start && !self.is_dragging { 1.0 } else { 0.0 };
            let dh = target_h - self.start_hover_anim;
            if dh.abs() > 0.01 {
                self.start_hover_anim += dh * 0.30;
                active = true;
                needs_redraw = true;
            } else if (self.start_hover_anim - target_h).abs() > 0.0 {
                self.start_hover_anim = target_h;
                needs_redraw = true;
            }

            let scx = (sr.left + sr.right) * 0.5;
            let (target_sc, target_tl) = if mag_enabled {
                if let Some(mx) = self.mouse_x_in_pill {
                    let dist = (scx - mx).abs();
                    if dist < mag_radius {
                        let t = dist / mag_radius;
                        let wave = 0.5 * (1.0 + (std::f32::consts::PI * t).cos());
                        let sc = 1.0 + (mag_max - 1.0) * wave;
                        let rel = ((scx - mx) / (self.config.appearance.item_width * 1.45)).clamp(-1.0, 1.0);
                        let tilt_mult = self.config.appearance.magnification_tilt.clamp(0.0, 2.0);
                        let tilt = rel * (sc - 1.0) * 16.0 * tilt_mult;
                        (sc, tilt)
                    } else {
                        (1.0, 0.0)
                    }
                } else {
                    (1.0, 0.0)
                }
            } else {
                (1.0, 0.0)
            };

            let ds = target_sc - self.start_mag_scale;
            if ds.abs() > 0.004 {
                self.start_mag_scale += ds * 0.28;
                active = true;
                needs_redraw = true;
                mag_changed = true;
            } else if (self.start_mag_scale - target_sc).abs() > 0.0 {
                self.start_mag_scale = target_sc;
                needs_redraw = true;
                mag_changed = true;
            }

            let dt = target_tl - self.start_mag_tilt;
            if dt.abs() > 0.05 {
                self.start_mag_tilt += dt * 0.26;
                active = true;
                needs_redraw = true;
            } else if (self.start_mag_tilt - target_tl).abs() > 0.0 {
                self.start_mag_tilt = target_tl;
                needs_redraw = true;
            }
        }

        for (i, slot) in self.slots.iter().enumerate() {
            // Hover pill opacity
            if let Some(val) = self.hover_anim.get_mut(i) {
                let target = if self.hovered_index == Some(i) && !self.is_dragging {
                    1.0
                } else {
                    0.0
                };
                let diff = target - *val;
                if diff.abs() > 0.01 {
                    *val += diff * 0.30;
                    active = true;
                    needs_redraw = true;
                } else if (*val - target).abs() > 0.0 {
                    *val = target;
                    needs_redraw = true;
                }
            }

            // Magnification scale wave (raised cosine bell curve around cursor X)
            let cx = (slot.left + slot.right) * 0.5;
            let (target_scale, target_tilt) = if mag_enabled {
                if let Some(mx) = self.mouse_x_in_pill {
                    let dist = (cx - mx).abs();
                    if dist < mag_radius {
                        let t = dist / mag_radius;
                        let wave = 0.5 * (1.0 + (std::f32::consts::PI * t).cos());
                        let sc = 1.0 + (mag_max - 1.0) * wave;
                        // Subtle playful outward tilt as the wave pushes neighbor icons
                        let rel = ((cx - mx) / (self.config.appearance.item_width * 1.45)).clamp(-1.0, 1.0);
                        let tilt_mult = self.config.appearance.magnification_tilt.clamp(0.0, 2.0);
                        let tilt = rel * (sc - 1.0) * 16.0 * tilt_mult;
                        (sc, tilt)
                    } else {
                        (1.0, 0.0)
                    }
                } else {
                    (1.0, 0.0)
                }
            } else {
                (1.0, 0.0)
            };

            if let Some(scale) = self.mag_scales.get_mut(i) {
                let diff = target_scale - *scale;
                if diff.abs() > 0.004 {
                    *scale += diff * 0.28;
                    active = true;
                    needs_redraw = true;
                    mag_changed = true;
                } else if (*scale - target_scale).abs() > 0.0 {
                    *scale = target_scale;
                    needs_redraw = true;
                    mag_changed = true;
                }
            }
            if let Some(tilt) = self.mag_tilts.get_mut(i) {
                let diff = target_tilt - *tilt;
                if diff.abs() > 0.05 {
                    *tilt += diff * 0.26;
                    active = true;
                    needs_redraw = true;
                } else if (*tilt - target_tilt).abs() > 0.0 {
                    *tilt = target_tilt;
                    needs_redraw = true;
                }
            }
        }

        if mag_changed {
            self.compute_layout();
        }

        // 3. Liquid Specular Cursor Glow fade
        let target_glow = if self.config.appearance.cursor_glow_enabled
            && self.cursor_glow_x.is_some()
            && !self.target_hidden
        {
            1.0
        } else {
            0.0
        };
        let gdiff = target_glow - self.glow_opacity;
        if gdiff.abs() > 0.01 {
            self.glow_opacity += gdiff * 0.22;
            active = true;
            needs_redraw = true;
        } else if (self.glow_opacity - target_glow).abs() > 0.0 {
            self.glow_opacity = target_glow;
            needs_redraw = true;
        }

        // 4. Launch bounce animation (macOS-style damped 2-hop bounce)
        for b in self.bounce_anim.iter_mut() {
            if *b > 0.0 {
                *b = (*b - 0.022).max(0.0);
                active = true;
                needs_redraw = true;
            }
        }

        // 5. Live WASAPI Audio Visualizer & Mini-equalizer animation
        if self.config.appearance.audio_visualizer_enabled {
            let snap = self.audio_viz.snapshot();
            let was_active = self.viz_snap.active;
            self.viz_snap = snap;
            let card_visible = self
                .music_card
                .as_ref()
                .map(|c| c.detached)
                .unwrap_or(false);
            if card_visible {
                let viz_int = self.config.appearance.audio_visualizer_intensity;
                if let Some(mc) = &mut self.music_card {
                    mc.update_viz(snap, viz_int);
                }
                if snap.active {
                    active = true;
                }
            }
            if (snap.active || was_active) && self.hide_progress < 0.9 {
                active = true;
                needs_redraw = true;
            }
        } else if self.viz_snap.active {
            self.viz_snap = AudioVizSnapshot::default();
            let viz_int = self.config.appearance.audio_visualizer_intensity;
            if let Some(mc) = &mut self.music_card {
                mc.update_viz(self.viz_snap, viz_int);
            }
            needs_redraw = true;
        }

        if self.is_inline_music_playing() && self.hide_progress < 0.9 {
            self.eq_phase += 0.16;
            active = true;
            needs_redraw = true;
        }

        if needs_redraw {
            self.render();
        }

        if !active && self.anim_running {
            self.anim_running = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_ANIM);
            }
        }
    }

    fn hit_test(&self, client_x: i32, client_y: i32) -> Option<usize> {
        let fx = client_x as f32 - self.pill_origin_x_in_surface();
        let fy = (client_y - TOP_PAD) as f32;
        if fy < -12.0 || fy > self.pill_height as f32 + 4.0 {
            return None;
        }
        for slot in &self.slots {
            if fx >= slot.left && fx < slot.right {
                return Some(slot.index);
            }
        }
        None
    }

    fn hit_test_media(&self, client_x: i32, client_y: i32) -> Option<MediaButton> {
        let ml = self.music_layout.as_ref()?;
        let fx = client_x as f32 - self.pill_origin_x_in_surface();
        let fy = (client_y - TOP_PAD) as f32;
        let in_rect = |r: &D2D_RECT_F| fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom;
        if in_rect(&ml.prev_rect) {
            Some(MediaButton::Prev)
        } else if in_rect(&ml.play_rect) {
            Some(MediaButton::PlayPause)
        } else if in_rect(&ml.next_rect) {
            Some(MediaButton::Next)
        } else {
            None
        }
    }

    fn is_in_music_region(&self, client_x: i32, client_y: i32) -> bool {
        let Some(ml) = &self.music_layout else {
            return false;
        };
        let fx = client_x as f32 - self.pill_origin_x_in_surface();
        let fy = (client_y - TOP_PAD) as f32;
        fx >= ml.section_left
            && fx <= ml.section_right
            && fy >= 0.0
            && fy <= self.pill_height as f32
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        self.last_interaction = Instant::now();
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

        let fx = client_x_to_pill_x(x, self.pill_origin_x_in_surface());
        let fy = (y - TOP_PAD) as f32;

        // Handle dragging the Music Pill out of the dock to detach it into a floating card
        if self.music_drag_candidate {
            let dx = fx - self.music_drag_start_x;
            let dy = fy - self.music_drag_start_y;
            if dy < -24.0 || dx.abs() > 48.0 {
                self.music_drag_candidate = false;
                unsafe {
                    let _ = ReleaseCapture();
                }
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                if let Some(mc) = &mut self.music_card {
                    mc.detach_at(
                        pt.x,
                        pt.y,
                        self.monitor_rect,
                        self.media_state.clone(),
                        true,
                    );
                    self.config.music_card.position = MusicPosition::Floating;
                    self.config.music_card.detached = true;
                    self.config.music_card.x = Some(mc.pos_x);
                    self.config.music_card.y = Some(mc.pos_y);
                    let _ = self.config.save();
                }
                self.hovered_media_btn = None;
                self.compute_layout();
                self.render();
                return;
            }
            return;
        }

        // Handle active drag-to-reorder of pinned icons
        if let Some(drag_idx) = self.drag_candidate_idx {
            if !self.is_dragging && (fx - self.drag_start_x).abs() > 6.0 {
                self.is_dragging = true;
                self.tooltip.hide();
                self.preview.hide();
            }
            if self.is_dragging {
                self.drag_current_x = fx;
                let pinned_count = self.config.pinned.len();
                if drag_idx < pinned_count {
                    // Check if dragged past left or right pinned neighbor
                    if drag_idx > 0 {
                        if let Some(prev_slot) = self.slots.get(drag_idx - 1) {
                            let prev_cx = (prev_slot.left + prev_slot.right) * 0.5;
                            if fx < prev_cx {
                                self.config.pinned.swap(drag_idx, drag_idx - 1);
                                self.items.swap(drag_idx, drag_idx - 1);
                                self.drag_candidate_idx = Some(drag_idx - 1);
                            }
                        }
                    }
                    if let Some(cur_idx) = self.drag_candidate_idx {
                        if cur_idx + 1 < pinned_count {
                            if let Some(next_slot) = self.slots.get(cur_idx + 1) {
                                let next_cx = (next_slot.left + next_slot.right) * 0.5;
                                if fx > next_cx {
                                    self.config.pinned.swap(cur_idx, cur_idx + 1);
                                    self.items.swap(cur_idx, cur_idx + 1);
                                    self.drag_candidate_idx = Some(cur_idx + 1);
                                }
                            }
                        }
                    }
                }
                self.render();
                return;
            }
        }

        // Update cursor glow X across entire pill width
        if fx >= 0.0 && fx <= self.pill_width as f32 {
            self.cursor_glow_x = Some(fx);
            self.ensure_anim_timer();
        } else if self.cursor_glow_x.is_some() {
            self.cursor_glow_x = None;
            self.ensure_anim_timer();
        }

        // Update cursor X for smooth magnification wave (only when over the icons region)
        let icons_right = self
            .slots
            .last()
            .map(|s| s.right + 8.0)
            .unwrap_or(0.0);
        let new_mx = if fx >= 0.0 && fx <= icons_right {
            Some(fx)
        } else {
            None
        };
        if new_mx != self.mouse_x_in_pill {
            self.mouse_x_in_pill = new_mx;
            self.ensure_anim_timer();
        }

        // Check Windows Start button hover
        let start_hit = self
            .start_btn_rect
            .map(|r| fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom)
            .unwrap_or(false);
        if start_hit != self.hovered_start {
            self.hovered_start = start_hit;
            self.ensure_anim_timer();
        }

        // Check media buttons hover
        let media_hit = self.hit_test_media(x, y);
        if media_hit != self.hovered_media_btn {
            self.hovered_media_btn = media_hit;
            self.render();
        }

        // Check app icon hover -> live DWM preview (if open) or pill tooltip (if closed)
        let hit = self.hit_test(x, y);
        if hit != self.hovered_index {
            self.hovered_index = hit;
            self.ensure_anim_timer();
            if let Some(idx) = hit {
                if let (Some(item), Some(slot)) = (self.items.get(idx), self.slots.get(idx)) {
                    let center_x = self.base_x + ((slot.left + slot.right) * 0.5) as i32;
                    let top_y = self.base_y;
                    if !item.hwnds.is_empty() && self.config.appearance.hover_preview_enabled {
                        self.tooltip.hide();
                        self.preview.show(
                            &item.key,
                            &item.hwnds,
                            center_x,
                            top_y,
                            self.monitor_rect,
                        );
                    } else {
                        self.preview.hide();
                        self.tooltip.show(&item.name, center_x, top_y);
                    }
                }
            } else {
                self.tooltip.hide();
                if !self.preview.is_cursor_inside() {
                    self.preview.hide();
                }
            }
        }
    }

    fn on_mouse_leave(&mut self) {
        self.tracking_mouse = false;
        self.mouse_x_in_pill = None;
        self.cursor_glow_x = None;
        if self.hovered_media_btn.is_some() {
            self.hovered_media_btn = None;
            self.render();
        }
        if self.hovered_index.is_some() {
            self.hovered_index = None;
            self.tooltip.hide();
            if !self.preview.is_cursor_inside() {
                self.preview.hide();
            }
        }
        self.ensure_anim_timer();
    }

    fn on_left_down(&mut self, x: i32, y: i32) {
        self.last_interaction = Instant::now();
        // Check if starting a drag on the Music Pill (outside the 3 transport buttons)
        if self.is_in_music_region(x, y) && self.hit_test_media(x, y).is_none() {
            self.music_drag_candidate = true;
            self.music_drag_start_x = x as f32 - self.pill_origin_x_in_surface();
            self.music_drag_start_y = (y - TOP_PAD) as f32;
            unsafe {
                SetCapture(self.hwnd);
            }
            return;
        }
        if let Some(idx) = self.hit_test(x, y) {
            if self.items.get(idx).map(|i| i.pinned).unwrap_or(false) {
                self.drag_candidate_idx = Some(idx);
                self.drag_start_x = x as f32 - self.pill_origin_x_in_surface();
                self.drag_current_x = self.drag_start_x;
                self.is_dragging = false;
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
        }
    }

    fn on_left_up(&mut self, x: i32, y: i32) {
        self.last_interaction = Instant::now();

        if self.music_drag_candidate {
            self.music_drag_candidate = false;
            unsafe {
                let _ = ReleaseCapture();
            }
            return;
        }

        let was_dragging = self.is_dragging;
        if self.drag_candidate_idx.is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
            self.drag_candidate_idx = None;
            self.is_dragging = false;
            if was_dragging {
                let _ = self.config.save();
                self.render();
                return;
            }
        }

        // Windows Start button click
        if let Some(sr) = self.start_btn_rect {
            let fx = client_x_to_pill_x(x, self.pill_origin_x_in_surface());
            let fy = (y - TOP_PAD) as f32;
            if fx >= sr.left && fx <= sr.right && fy >= sr.top && fy <= sr.bottom {
                self.tooltip.hide();
                self.preview.hide();
                self.toggle_start_menu();
                return;
            }
        }

        // Check media transport buttons first
        if let Some(btn) = self.hit_test_media(x, y) {
            let cmd = match btn {
                MediaButton::Prev => MediaCommand::Previous,
                MediaButton::PlayPause => MediaCommand::TogglePlayPause,
                MediaButton::Next => MediaCommand::Next,
            };
            self.media.send(cmd);
            return;
        }

        // Normal app icon click
        if let Some(idx) = self.hit_test(x, y) {
            if let Some(item) = self.items.get(idx).cloned() {
                if item.hwnds.is_empty() && self.config.appearance.bounce_enabled {
                    // Trigger macOS-style elastic launch bounce
                    if let Some(b) = self.bounce_anim.get_mut(idx) {
                        *b = 1.0;
                    }
                    self.ensure_anim_timer();
                }
                self.tooltip.hide();
                self.preview.hide();
                if self.config.behavior.click_action == DockClickAction::NewWindow
                    && item.is_focused
                    && !item.hwnds.is_empty()
                {
                    launch_app(&item.exe_path, &item.args);
                } else {
                    activate_or_toggle_item(&item);
                }
                self.refresh_items();
            }
        }
    }

    fn on_middle_click(&mut self, x: i32, y: i32) {
        self.last_interaction = Instant::now();
        if let Some(idx) = self.hit_test(x, y) {
            if let Some(item) = self.items.get(idx) {
                launch_app(&item.exe_path, &item.args);
            }
        }
    }

    fn on_mouse_wheel(&mut self, delta: i16) {
        self.last_interaction = Instant::now();
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_err() {
            return;
        }
        let (wx, wy) = self.current_window_pos();
        let cx = pt.x - wx;
        let cy = pt.y - wy;

        // 1. Wheel over Music Pill -> adjust system volume & show OSD
        if self.is_in_music_region(cx, cy) {
            let steps = if delta > 0 { 1 } else { -1 };
            let accent = self.config.appearance.effective_accent();
            if let Some(osd) = &mut self.osd {
                osd.adjust_volume(
                    steps,
                    self.config.appearance.show_osd,
                    accent,
                    self.monitor_rect,
                );
            }
            return;
        }

        // 2. Wheel over an open app icon -> cycle through its windows
        if let Some(idx) = self.hit_test(cx, cy) {
            if let Some(item) = self.items.get(idx).cloned() {
                if !item.hwnds.is_empty() {
                    cycle_item_window(&item, delta < 0);
                    self.refresh_items();
                }
            }
        }
    }

    fn on_drop_files(&mut self, hdrop: HDROP) {
        unsafe {
            let count = DragQueryFileW(hdrop, u32::MAX, None);
            let mut added = false;
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None);
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; (len + 1) as usize];
                let copied = DragQueryFileW(hdrop, i, Some(&mut buf));
                let raw_path = String::from_utf16_lossy(&buf[..copied as usize]);
                let p = Path::new(&raw_path);
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_lowercase())
                    .unwrap_or_default();

                let (name, target_exe) = if ext == "lnk" {
                    let stem = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("App")
                        .to_string();
                    let resolved = resolve_lnk_target(&raw_path).unwrap_or(raw_path.clone());
                    (stem, resolved)
                } else if ext == "exe" {
                    let stem = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("App")
                        .to_string();
                    (stem, raw_path)
                } else {
                    continue;
                };

                if self.config.add_pinned_if_missing(&name, &target_exe) {
                    added = true;
                }
            }
            DragFinish(hdrop);
            if added {
                self.refresh_items();
            }
        }
    }

    fn on_right_click(&mut self, x: i32, y: i32) {
        self.last_interaction = Instant::now();
        self.tooltip.hide();
        self.preview.hide();
        let hit = self.hit_test(x, y);
        let Some(idx) = hit else {
            if let Some(tray) = &self.tray {
                let cmd = tray.show_menu(
                    self.config.behavior.auto_hide_mode,
                    self.config.behavior.hide_native_taskbar,
                    self.config.appearance.magnification_enabled,
                    self.config.appearance.show_music_pill,
                );
                self.handle_tray_command(cmd);
            }
            return;
        };
        let Some(item) = self.items.get(idx).cloned() else {
            return;
        };

        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_ITEM_LAUNCH,
                w!("Apri nuova finestra"),
            );
            if item.pinned {
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    CMD_ITEM_TOGGLE_PIN,
                    w!("Rimuovi dalla dock"),
                );
            } else {
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    CMD_ITEM_TOGGLE_PIN,
                    w!("Fissa sulla dock"),
                );
            }
            if !item.hwnds.is_empty() {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let _ = AppendMenuW(menu, MF_STRING, CMD_ITEM_CLOSE, w!("Chiudi finestra"));
            }

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);

            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);

            match cmd.0 as usize {
                CMD_ITEM_LAUNCH => launch_app(&item.exe_path, &item.args),
                CMD_ITEM_TOGGLE_PIN => {
                    self.config.toggle_pin(&item.name, &item.exe_path);
                    self.refresh_items();
                }
                CMD_ITEM_CLOSE => {
                    self.preview.hide();
                    close_item_windows(&item);
                    self.refresh_items();
                }
                _ => {}
            }
        }
    }

    fn handle_tray_command(&mut self, cmd: usize) {
        match cmd {
            CMD_TRAY_SMART => {
                self.config.behavior.auto_hide_mode = AutoHideMode::Smart;
                let _ = self.config.save();
                self.update_auto_hide_state();
            }
            CMD_TRAY_ALWAYS_VISIBLE => {
                self.config.behavior.auto_hide_mode = AutoHideMode::AlwaysVisible;
                let _ = self.config.save();
                self.target_hidden = false;
                self.ensure_anim_timer();
            }
            CMD_TRAY_ALWAYS_HIDE => {
                self.config.behavior.auto_hide_mode = AutoHideMode::AlwaysHide;
                let _ = self.config.save();
                self.update_auto_hide_state();
            }
            CMD_TRAY_TOGGLE_NATIVE_TASKBAR => {
                let new_val = !self.config.behavior.hide_native_taskbar;
                self.config.behavior.hide_native_taskbar = new_val;
                self.taskbar_guard.set_hidden(new_val);
                let _ = self.config.save();
            }
            CMD_TRAY_TOGGLE_MAGNIFICATION => {
                self.config.appearance.magnification_enabled =
                    !self.config.appearance.magnification_enabled;
                let _ = self.config.save();
                self.ensure_anim_timer();
            }
            CMD_TRAY_TOGGLE_MUSIC => {
                self.config.appearance.show_music_pill = !self.config.appearance.show_music_pill;
                if !self.config.appearance.show_music_pill {
                    if let Some(mc) = &mut self.music_card {
                        mc.redock();
                    }
                }
                let _ = self.config.save();
                self.refresh_items();
            }
            CMD_TRAY_SETTINGS => {
                self.monitor_rect = primary_monitor_rect();
                if let Some(st) = &mut self.settings {
                    st.open(self.config.clone(), self.monitor_rect);
                }
            }
            CMD_TRAY_OPEN_CONFIG => {
                let path = DockConfig::config_path();
                launch_app(&path.to_string_lossy(), "");
            }
            CMD_TRAY_RELOAD => {
                self.config = DockConfig::load_or_create();
                self.sync_hook_flags();
                self.taskbar_guard
                    .set_hidden(self.config.behavior.hide_native_taskbar);
                self.bitmap_cache.clear();
                self.art_bitmap = None;
                self.refresh_items();
                self.render();
            }
            CMD_TRAY_EXIT => unsafe {
                PostQuitMessage(0);
            },
            _ => {}
        }
    }

    fn get_or_create_bitmap(
        rt: &ID2D1DCRenderTarget,
        bitmap_cache: &mut HashMap<String, ID2D1Bitmap>,
        icon_cache: &mut IconCache,
        item: &DockItem,
    ) -> Option<ID2D1Bitmap> {
        if let Some(bmp) = bitmap_cache.get(&item.key) {
            return Some(bmp.clone());
        }
        let icon = icon_cache.get_or_load(&item.key, &item.exe_path, item.hwnds.first().copied())?;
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
                Some(icon.bgra.as_ptr() as *const std::ffi::c_void),
                icon.width * 4,
                &props,
            )
            .ok()?
        };
        bitmap_cache.insert(item.key.clone(), bmp.clone());
        Some(bmp)
    }

    fn render(&mut self) {
        let anim_pw = self.display_pill_width.max(80.0);
        let is_resizing = (anim_pw - self.pill_width as f32).abs() > 0.5 || self.width_vel.abs() > 0.1;
        let needed_w = (anim_pw.ceil() as i32).max(self.pill_width) + SIDE_PAD * 2;
        let win_h = self.pill_height + TOP_PAD + BOTTOM_PAD;

        let needs_new = match &self.surface {
            Some(s) => {
                s.height != win_h
                    || s.width < needed_w
                    || (!is_resizing && s.width != self.pill_width + SIDE_PAD * 2)
            }
            None => true,
        };
        if needs_new {
            let alloc_w = if is_resizing {
                needed_w + 48 // headroom for elastic overshoot without reallocating mid-animation
            } else {
                self.pill_width + SIDE_PAD * 2
            };
            self.surface = LayeredSurface::new(alloc_w, win_h).ok();
        }
        let ox = self.pill_origin_x_in_surface();
        let (wx, wy) = self.current_window_pos();
        let Some(surf) = self.surface.as_mut() else {
            return;
        };

        surf.clear_transparent();
        if surf.bind(&self.shared_rt).is_err() {
            return;
        }

        let oy = TOP_PAD as f32;
        let pw = anim_pw;
        let ph = self.pill_height as f32;
        let radius = ph * 0.5 * self.config.appearance.corner_roundness.clamp(0.25, 1.0);
        let icon_size = self.config.appearance.icon_size;
        let bg_alpha = self.config.appearance.bg_opacity.clamp(0.75, 0.96);

        unsafe {
            let rt = &self.shared_rt;
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            // 1. Soft multi-layer outer drop shadow
            let shadow_layers: [(f32, f32, f32); 3] = [
                (4.0, 3.0, 0.14),
                (2.2, 2.0, 0.22),
                (1.0, 1.0, 0.28),
            ];
            for (spread, y_off, alpha) in shadow_layers {
                if let Ok(sh_brush) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: alpha,
                    },
                    None,
                ) {
                    let sh_h = ph + spread * 2.0;
                    let sh_rect = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: ox - spread,
                            top: oy - spread + y_off,
                            right: ox + pw + spread,
                            bottom: oy + ph + spread + y_off,
                        },
                        radiusX: sh_h * 0.5,
                        radiusY: sh_h * 0.5,
                    };
                    rt.FillRoundedRectangle(&sh_rect, &sh_brush);
                }
            }

            let pill_rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: ox + 0.5,
                    top: oy + 0.5,
                    right: ox + pw - 0.5,
                    bottom: oy + ph - 0.5,
                },
                radiusX: radius - 0.5,
                radiusY: radius - 0.5,
            };

            // 2. Dynamic background gradient (single vertical or 2-color horizontal L->R)
            let (c_top, c_mid, c_bot, b_top, b_bot, liquid_sheen, is_horiz) = self
                .config
                .appearance
                .bg_style
                .resolved_gradient(self.config.appearance.bg_style_end, bg_alpha);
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
            if let Ok(stop_col) =
                rt.CreateGradientStopCollection(&bg_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            {
                let grad_props = if is_horiz {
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
                if let Ok(bg_brush) = rt.CreateLinearGradientBrush(&grad_props, None, &stop_col) {
                    rt.FillRoundedRectangle(&pill_rect, &bg_brush);
                }
            }

            // 2b. Glossy inner top glass reflection for Liquid / Ice / Frosted styles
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
                        position: 0.45,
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
                            y: oy + ph * 0.55,
                        },
                    };
                    if let Ok(sb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                        let inner_rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: ox + 2.0,
                                top: oy + 1.5,
                                right: ox + pw - 2.0,
                                bottom: oy + ph - 2.0,
                            },
                            radiusX: (radius - 2.0).max(2.0),
                            radiusY: (radius - 2.0).max(2.0),
                        };
                        rt.FillRoundedRectangle(&inner_rr, &sb);
                    }
                }
            }

            // 3. Vertical hairline dividers (Start button + pinned/running)
            let div_brush = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.22,
                },
                None,
            );
            if let (Some(sdiv), Ok(b)) = (self.start_div_x, &div_brush) {
                rt.DrawLine(
                    D2D_POINT_2F {
                        x: ox + sdiv,
                        y: oy + ph * 0.24,
                    },
                    D2D_POINT_2F {
                        x: ox + sdiv,
                        y: oy + ph * 0.76,
                    },
                    b,
                    1.0,
                    None,
                );
            }
            if let Some(sr) = self.start_btn_rect {
                let scx = ox + (sr.left + sr.right) * 0.5;
                let base_cy = oy + ph * 0.48;
                if self.start_hover_anim > 0.01 {
                    if let Ok(hb) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 0.13 * self.start_hover_anim,
                        },
                        None,
                    ) {
                        let pill_h = ph - 12.0;
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: ox + sr.left + 3.0,
                                    top: oy + (ph - pill_h) * 0.5,
                                    right: ox + sr.right - 3.0,
                                    bottom: oy + (ph + pill_h) * 0.5,
                                },
                                radiusX: pill_h * 0.5,
                                radiusY: pill_h * 0.5,
                            },
                            &hb,
                        );
                    }
                }
                // Authentic Windows 11 Fluent diagonal blue gradient Start icon with wave scale, lift & tilt
                let eff_scale = if self.config.appearance.magnification_enabled {
                    self.start_mag_scale
                } else {
                    1.0 + 0.08 * self.start_hover_anim
                };
                let base_sz = (self.config.appearance.icon_size * 0.78).clamp(21.0, 30.0);
                let total_sz = base_sz * eff_scale;
                let lift = (eff_scale - 1.0).max(0.0) * base_sz * 0.48;
                let scy = base_cy - lift;
                let gap = (total_sz * 0.068).clamp(1.4, 2.4);
                let pane = (total_sz - gap) * 0.5;
                let half = total_sz * 0.5;
                let boost: f32 = 0.08 * self.start_hover_anim;
                let win_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F {
                            r: (0.40 + boost).min(1.0),
                            g: (0.84 + boost).min(1.0),
                            b: 1.0,
                            a: 1.0,
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.52,
                        color: D2D1_COLOR_F {
                            r: (0.14 + boost).min(1.0),
                            g: (0.64 + boost).min(1.0),
                            b: 0.96,
                            a: 1.0,
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: D2D1_COLOR_F {
                            r: (0.0 + boost * 0.6).min(1.0),
                            g: (0.45 + boost).min(1.0),
                            b: (0.84 + boost * 0.5).min(1.0),
                            a: 1.0,
                        },
                    },
                ];
                if let Ok(sc) = rt.CreateGradientStopCollection(
                    &win_stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) {
                    let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F {
                            x: scx - half,
                            y: scy - half,
                        },
                        endPoint: D2D_POINT_2F {
                            x: scx + half,
                            y: scy + half,
                        },
                    };
                    if let Ok(wb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                        let tilted = self.start_mag_tilt.abs() > 0.08;
                        if tilted {
                            let rad = self.start_mag_tilt.to_radians();
                            let (sin_a, cos_a) = rad.sin_cos();
                            let rot = Matrix3x2 {
                                M11: cos_a,
                                M12: sin_a,
                                M21: -sin_a,
                                M22: cos_a,
                                M31: scx - scx * cos_a + scy * sin_a,
                                M32: scy - scx * sin_a - scy * cos_a,
                            };
                            rt.SetTransform(&rot);
                        }
                        for (dx, dy) in [
                            (-half, -half),
                            (gap * 0.5, -half),
                            (-half, gap * 0.5),
                            (gap * 0.5, gap * 0.5),
                        ] {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: scx + dx,
                                        top: scy + dy,
                                        right: scx + dx + pane,
                                        bottom: scy + dy + pane,
                                    },
                                    radiusX: 1.1 * eff_scale.min(1.3),
                                    radiusY: 1.1 * eff_scale.min(1.3),
                                },
                                &wb,
                            );
                        }
                        if tilted {
                            rt.SetTransform(&Matrix3x2::identity());
                        }
                    }
                }
            }
            if let (Some(div_x), Ok(b)) = (self.divider_x, &div_brush) {
                rt.DrawLine(
                    D2D_POINT_2F {
                        x: ox + div_x,
                        y: oy + ph * 0.24,
                    },
                    D2D_POINT_2F {
                        x: ox + div_x,
                        y: oy + ph * 0.76,
                    },
                    b,
                    1.0,
                    None,
                );
            }

            // 4. Crisp top-lit 1px specular pill rim border (matches active BackgroundStyle!)
            let border_stops = [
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
                    position: 0.5,
                    color: D2D1_COLOR_F {
                        r: (b_top[0] + b_bot[0]) * 0.5,
                        g: (b_top[1] + b_bot[1]) * 0.5,
                        b: (b_top[2] + b_bot[2]) * 0.5,
                        a: (b_top[3] + b_bot[3]) * 0.45,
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
            if let Ok(stop_col) = rt.CreateGradientStopCollection(
                &border_stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let grad_props = if is_horiz {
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
                if let Ok(border_brush) =
                    rt.CreateLinearGradientBrush(&grad_props, None, &stop_col)
                {
                    rt.DrawRoundedRectangle(&pill_rect, &border_brush, 1.1, None);
                }
            }

            // 4b. Liquid Specular Cursor Glow (tinted with global accent color)
            let (acc_r, acc_g, acc_b) = self.config.appearance.effective_accent().rgb();
            // 4c. Subtle reactive audio beat aura along the Dock pill edge
            if self.config.appearance.audio_visualizer_enabled && self.viz_snap.active {
                let scaled_e =
                    (self.viz_snap.energy * self.config.appearance.audio_visualizer_intensity)
                        .clamp(0.0, 1.8);
                let beat_a = (scaled_e * 0.36).clamp(0.0, 0.55);
                if let Ok(bb) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: acc_r,
                        g: acc_g,
                        b: acc_b,
                        a: beat_a,
                    },
                    None,
                ) {
                    rt.DrawRoundedRectangle(&pill_rect, &bb, 1.6 + scaled_e * 1.4, None);
                }
            }
            if self.config.appearance.cursor_glow_enabled && self.glow_opacity > 0.01 {
                if let Some(gx) = self.cursor_glow_x {
                    let g_stops = [
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: D2D1_COLOR_F {
                                r: (acc_r * 0.5 + 0.5).min(1.0),
                                g: (acc_g * 0.5 + 0.5).min(1.0),
                                b: (acc_b * 0.5 + 0.5).min(1.0),
                                a: 0.65 * self.glow_opacity,
                            },
                        },
                        D2D1_GRADIENT_STOP {
                            position: 0.55,
                            color: D2D1_COLOR_F {
                                r: acc_r,
                                g: acc_g,
                                b: acc_b,
                                a: 0.25 * self.glow_opacity,
                            },
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: D2D1_COLOR_F {
                                r: acc_r,
                                g: acc_g,
                                b: acc_b,
                                a: 0.0,
                            },
                        },
                    ];
                    if let Ok(gsc) = rt.CreateGradientStopCollection(
                        &g_stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    ) {
                        let rgp = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                            center: D2D_POINT_2F { x: ox + gx, y: oy },
                            gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                            radiusX: 88.0,
                            radiusY: 28.0,
                        };
                        if let Ok(glow_b) = rt.CreateRadialGradientBrush(&rgp, None, &gsc) {
                            rt.DrawRoundedRectangle(&pill_rect, &glow_b, 1.65, None);
                        }
                    }
                }
            }

            // Clip inner content cleanly while pill is elastically expanding/shrinking
            if is_resizing {
                rt.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: ox + 6.0,
                        top: 0.0,
                        right: (ox + pw - 6.0).max(ox + 6.0),
                        bottom: oy + ph + 4.0,
                    },
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
            }

            // 5. Draw app icons (non-dragged first, then dragged on top)
            let active_brush = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: acc_r,
                    g: acc_g,
                    b: acc_b,
                    a: 0.96,
                },
                None,
            );
            let running_brush = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.80,
                    g: 0.82,
                    b: 0.86,
                    a: 0.50,
                },
                None,
            );

            let dragging_idx = if self.is_dragging {
                self.drag_candidate_idx
            } else {
                None
            };

            // Sort non-dragged slots by magnification scale so the hovered icon always renders on top
            let mut draw_order: Vec<usize> = (0..self.slots.len()).collect();
            draw_order.sort_by(|&a, &b| {
                let sa = self.mag_scales.get(self.slots[a].index).copied().unwrap_or(1.0);
                let sb = self.mag_scales.get(self.slots[b].index).copied().unwrap_or(1.0);
                sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
            });

            for pass in 0..2 {
                for &slot_pos in &draw_order {
                    let slot = &self.slots[slot_pos];
                    let is_this_dragged = dragging_idx == Some(slot.index);
                    if (pass == 0 && is_this_dragged) || (pass == 1 && !is_this_dragged) {
                        continue;
                    }

                    let item = &self.items[slot.index];
                    let hover_t = self.hover_anim.get(slot.index).copied().unwrap_or(0.0);
                    let mag_scale = self.mag_scales.get(slot.index).copied().unwrap_or(1.0);
                    let mag_tilt = self.mag_tilts.get(slot.index).copied().unwrap_or(0.0);

                    let cx = if is_this_dragged {
                        ox + self.drag_current_x.clamp(HORIZONTAL_PADDING, pw - HORIZONTAL_PADDING)
                    } else {
                        ox + (slot.left + slot.right) * 0.5
                    };
                    let cy = oy + ph * 0.47;

                    // Subtle hover pill highlight
                    if hover_t > 0.01 && !is_this_dragged {
                        if let Ok(h_brush) = rt.CreateSolidColorBrush(
                            &D2D1_COLOR_F {
                                r: 1.0,
                                g: 1.0,
                                b: 1.0,
                                a: 0.13 * hover_t,
                            },
                            None,
                        ) {
                            let pad_x = 3.0;
                            let pill_h = ph - 12.0;
                            let hover_pill = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: ox + slot.left + pad_x,
                                    top: oy + (ph - pill_h) * 0.5,
                                    right: ox + slot.right - pad_x,
                                    bottom: oy + (ph + pill_h) * 0.5,
                                },
                                radiusX: pill_h * 0.5,
                                radiusY: pill_h * 0.5,
                            };
                            rt.FillRoundedRectangle(&hover_pill, &h_brush);
                        }
                    }

                    // Scale + wave pop-out lift + playful tilt
                    let eff_scale = if is_this_dragged {
                        1.18
                    } else if self.config.appearance.magnification_enabled {
                        mag_scale
                    } else {
                        1.0 + 0.08 * hover_t
                    };
                    let sz = icon_size * eff_scale;
                    let bounce_t = self.bounce_anim.get(slot.index).copied().unwrap_or(0.0);
                    let bounce_lift = if bounce_t > 0.0 {
                        let progress = 1.0 - bounce_t;
                        (progress * 2.0 * std::f32::consts::PI).sin().abs() * bounce_t * 16.0
                    } else {
                        0.0
                    };
                    let lift = if is_this_dragged {
                        6.0
                    } else if self.config.appearance.magnification_enabled {
                        (mag_scale - 1.0) * 34.0 + bounce_lift
                    } else {
                        1.8 * hover_t + bounce_lift
                    };

                    let icon_cy = cy - lift;
                    let dst = D2D_RECT_F {
                        left: cx - sz * 0.5,
                        top: icon_cy - sz * 0.5,
                        right: cx + sz * 0.5,
                        bottom: icon_cy + sz * 0.5,
                    };

                    if let Some(bmp) = Self::get_or_create_bitmap(
                        rt,
                        &mut self.bitmap_cache,
                        &mut self.icon_cache,
                        item,
                    ) {
                        if !is_this_dragged && mag_tilt.abs() > 0.08 {
                            let rad = mag_tilt.to_radians();
                            let (sin_a, cos_a) = rad.sin_cos();
                            let rot = Matrix3x2 {
                                M11: cos_a,
                                M12: sin_a,
                                M21: -sin_a,
                                M22: cos_a,
                                M31: cx - cx * cos_a + icon_cy * sin_a,
                                M32: icon_cy - cx * sin_a - icon_cy * cos_a,
                            };
                            rt.SetTransform(&rot);
                            rt.DrawBitmap(
                                &bmp,
                                Some(&dst),
                                1.0,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                            rt.SetTransform(&Matrix3x2::identity());
                        } else {
                            rt.DrawBitmap(
                                &bmp,
                                Some(&dst),
                                if is_this_dragged { 0.92 } else { 1.0 },
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                        }
                    }

                    // Active / running indicator (Dot | Bar | Glow)
                    if !item.hwnds.is_empty() && !is_this_dragged {
                        let ind_y = oy + ph - 6.2;
                        match self.config.appearance.indicator_style {
                            IndicatorStyle::Dot => {
                                let (r, brush_opt) = if item.is_focused {
                                    (2.6, active_brush.as_ref().ok())
                                } else {
                                    (1.9, running_brush.as_ref().ok())
                                };
                                if let Some(b) = brush_opt {
                                    rt.FillEllipse(
                                        &D2D1_ELLIPSE {
                                            point: D2D_POINT_2F {
                                                x: cx,
                                                y: ind_y + 1.2,
                                            },
                                            radiusX: r,
                                            radiusY: r,
                                        },
                                        b,
                                    );
                                }
                            }
                            IndicatorStyle::Bar => {
                                let (ind_w, brush_opt) = if item.is_focused {
                                    (16.0, active_brush.as_ref().ok())
                                } else {
                                    (7.0, running_brush.as_ref().ok())
                                };
                                if let Some(b) = brush_opt {
                                    let ind_h = 2.8;
                                    let ind = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F {
                                            left: cx - ind_w * 0.5,
                                            top: ind_y,
                                            right: cx + ind_w * 0.5,
                                            bottom: ind_y + ind_h,
                                        },
                                        radiusX: ind_h * 0.5,
                                        radiusY: ind_h * 0.5,
                                    };
                                    rt.FillRoundedRectangle(&ind, b);
                                }
                            }
                            IndicatorStyle::Glow => {
                                let glow_a = if item.is_focused { 0.48 } else { 0.22 };
                                if let Ok(gb) = rt.CreateSolidColorBrush(
                                    &D2D1_COLOR_F {
                                        r: acc_r,
                                        g: acc_g,
                                        b: acc_b,
                                        a: glow_a,
                                    },
                                    None,
                                ) {
                                    rt.FillEllipse(
                                        &D2D1_ELLIPSE {
                                            point: D2D_POINT_2F {
                                                x: cx,
                                                y: ind_y + 1.0,
                                            },
                                            radiusX: if item.is_focused { 13.0 } else { 8.0 },
                                            radiusY: 3.2,
                                        },
                                        &gb,
                                    );
                                }
                            }
                        }
                    }
                }
            }

            // 6. Music Pill section (when active SMTC media session exists)
            if let (Some(ml), Some(ms)) = (&self.music_layout, &self.media_state) {
                if let Ok(b) = &div_brush {
                    rt.DrawLine(
                        D2D_POINT_2F {
                            x: ox + ml.divider_x,
                            y: oy + ph * 0.24,
                        },
                        D2D_POINT_2F {
                            x: ox + ml.divider_x,
                            y: oy + ph * 0.76,
                        },
                        b,
                        1.0,
                        None,
                    );
                }

                // Album art (rounded background + decoded bitmap)
                let art_dst = D2D_RECT_F {
                    left: ox + ml.art_rect.left,
                    top: oy + ml.art_rect.top,
                    right: ox + ml.art_rect.right,
                    bottom: oy + ml.art_rect.bottom,
                };
                if let Some(art) = &ms.album_art {
                    let needs_upload = match &self.art_bitmap {
                        Some((k, _)) => k != &ms.track_key,
                        None => true,
                    };
                    if needs_upload {
                        let props = D2D1_BITMAP_PROPERTIES {
                            pixelFormat: D2D1_PIXEL_FORMAT {
                                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                            },
                            dpiX: 96.0,
                            dpiY: 96.0,
                        };
                        if let Ok(bmp) = rt.CreateBitmap(
                            D2D_SIZE_U {
                                width: art.width,
                                height: art.height,
                            },
                            Some(art.bgra.as_ptr() as *const std::ffi::c_void),
                            art.width * 4,
                            &props,
                        ) {
                            self.art_bitmap = Some((ms.track_key.clone(), bmp));
                        }
                    }
                    if let Some((_, bmp)) = &self.art_bitmap {
                        rt.DrawBitmap(
                            bmp,
                            Some(&art_dst),
                            1.0,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                } else if let Ok(ph_brush) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.16,
                        g: 0.18,
                        b: 0.22,
                        a: 0.9,
                    },
                    None,
                ) {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: art_dst,
                        radiusX: 6.0,
                        radiusY: 6.0,
                    };
                    rt.FillRoundedRectangle(&rr, &ph_brush);
                }

                // Mini-equalizer overlay badge on bottom-right of album art
                let eq_w = 15.0;
                let eq_h = 13.0;
                let eq_r = D2D_RECT_F {
                    left: art_dst.right - eq_w - 2.0,
                    top: art_dst.bottom - eq_h - 2.0,
                    right: art_dst.right - 2.0,
                    bottom: art_dst.bottom - 2.0,
                };
                if let Ok(eq_bg) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.04,
                        g: 0.05,
                        b: 0.07,
                        a: 0.78,
                    },
                    None,
                ) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: eq_r,
                            radiusX: 4.0,
                            radiusY: 4.0,
                        },
                        &eq_bg,
                    );
                }
                let (ar, ag, ab) = ms.accent_rgb;
                if let Ok(eq_bar) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.55 + ar * 0.45,
                        g: 0.55 + ag * 0.45,
                        b: 0.55 + ab * 0.45,
                        a: 0.96,
                    },
                    None,
                ) {
                    for b_idx in 0..3 {
                        let h_frac = if self.config.appearance.audio_visualizer_enabled
                            && self.viz_snap.active
                        {
                            let band_i = match b_idx {
                                0 => 1,
                                1 => 5,
                                _ => 9,
                            };
                            (0.20 + self.viz_snap.bands[band_i] * 0.80).clamp(0.20, 1.0)
                        } else if ms.is_playing {
                            let phase = self.eq_phase * (1.0 + b_idx as f32 * 0.35)
                                + b_idx as f32 * 1.9;
                            0.28 + 0.72 * (0.5 + 0.5 * phase.sin())
                        } else {
                            0.22
                        };
                        let bh = (eq_h - 4.0) * h_frac;
                        let bx = eq_r.left + 3.0 + (b_idx as f32) * 3.8;
                        let by_bot = eq_r.bottom - 2.0;
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: bx,
                                    top: by_bot - bh,
                                    right: bx + 2.2,
                                    bottom: by_bot,
                                },
                                radiusX: 1.1,
                                radiusY: 1.1,
                            },
                            &eq_bar,
                        );
                    }
                }

                // Title & artist text
                if let Ok(tb) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.95,
                        g: 0.96,
                        b: 0.98,
                        a: 0.98,
                    },
                    None,
                ) {
                    let wide: Vec<u16> = OsStr::new(&ms.title).encode_wide().collect();
                    let tr = D2D_RECT_F {
                        left: ox + ml.title_rect.left,
                        top: oy + ml.title_rect.top,
                        right: ox + ml.title_rect.right,
                        bottom: oy + ml.title_rect.bottom,
                    };
                    rt.DrawText(
                        &wide,
                        &self.title_format,
                        &tr,
                        &tb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                if !ms.artist.is_empty() {
                    if let Ok(ab) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 0.65,
                            g: 0.68,
                            b: 0.74,
                            a: 0.90,
                        },
                        None,
                    ) {
                        let wide: Vec<u16> = OsStr::new(&ms.artist).encode_wide().collect();
                        let ar = D2D_RECT_F {
                            left: ox + ml.artist_rect.left,
                            top: oy + ml.artist_rect.top,
                            right: ox + ml.artist_rect.right,
                            bottom: oy + ml.artist_rect.bottom,
                        };
                        rt.DrawText(
                            &wide,
                            &self.artist_format,
                            &ar,
                            &ab,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                // Transport buttons: Prev, Play/Pause, Next
                let btn_hover = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.16,
                    },
                    None,
                );
                let glyph_brush = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.94,
                        g: 0.96,
                        b: 0.99,
                        a: 0.95,
                    },
                    None,
                );

                let btns = [
                    (MediaButton::Prev, ml.prev_rect),
                    (MediaButton::PlayPause, ml.play_rect),
                    (MediaButton::Next, ml.next_rect),
                ];

                for (kind, r) in btns {
                    let cx = ox + (r.left + r.right) * 0.5;
                    let cy = oy + (r.top + r.bottom) * 0.5;
                    if self.hovered_media_btn == Some(kind) {
                        if let Ok(hb) = &btn_hover {
                            rt.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: D2D_POINT_2F { x: cx, y: cy },
                                    radiusX: 10.5,
                                    radiusY: 10.5,
                                },
                                hb,
                            );
                        }
                    }

                    if let Ok(gb) = &glyph_brush {
                        match kind {
                            MediaButton::Prev => {
                                // Bar + left triangle
                                rt.DrawLine(
                                    D2D_POINT_2F {
                                        x: cx - 4.0,
                                        y: cy - 4.2,
                                    },
                                    D2D_POINT_2F {
                                        x: cx - 4.0,
                                        y: cy + 4.2,
                                    },
                                    gb,
                                    1.4,
                                    None,
                                );
                                draw_triangle(
                                    &self.d2d_factory,
                                    rt,
                                    gb,
                                    D2D_POINT_2F {
                                        x: cx - 2.5,
                                        y: cy,
                                    },
                                    D2D_POINT_2F {
                                        x: cx + 4.0,
                                        y: cy - 4.2,
                                    },
                                    D2D_POINT_2F {
                                        x: cx + 4.0,
                                        y: cy + 4.2,
                                    },
                                );
                            }
                            MediaButton::PlayPause => {
                                if ms.is_playing {
                                    // Pause bars
                                    rt.FillRectangle(
                                        &D2D_RECT_F {
                                            left: cx - 3.6,
                                            top: cy - 4.6,
                                            right: cx - 1.2,
                                            bottom: cy + 4.6,
                                        },
                                        gb,
                                    );
                                    rt.FillRectangle(
                                        &D2D_RECT_F {
                                            left: cx + 1.2,
                                            top: cy - 4.6,
                                            right: cx + 3.6,
                                            bottom: cy + 4.6,
                                        },
                                        gb,
                                    );
                                } else {
                                    // Play triangle
                                    draw_triangle(
                                        &self.d2d_factory,
                                        rt,
                                        gb,
                                        D2D_POINT_2F {
                                            x: cx - 3.2,
                                            y: cy - 4.8,
                                        },
                                        D2D_POINT_2F {
                                            x: cx + 4.8,
                                            y: cy,
                                        },
                                        D2D_POINT_2F {
                                            x: cx - 3.2,
                                            y: cy + 4.8,
                                        },
                                    );
                                }
                            }
                            MediaButton::Next => {
                                // Right triangle + bar
                                draw_triangle(
                                    &self.d2d_factory,
                                    rt,
                                    gb,
                                    D2D_POINT_2F {
                                        x: cx - 4.0,
                                        y: cy - 4.2,
                                    },
                                    D2D_POINT_2F {
                                        x: cx + 2.5,
                                        y: cy,
                                    },
                                    D2D_POINT_2F {
                                        x: cx - 4.0,
                                        y: cy + 4.2,
                                    },
                                );
                                rt.DrawLine(
                                    D2D_POINT_2F {
                                        x: cx + 4.0,
                                        y: cy - 4.2,
                                    },
                                    D2D_POINT_2F {
                                        x: cx + 4.0,
                                        y: cy + 4.2,
                                    },
                                    gb,
                                    1.4,
                                    None,
                                );
                            }
                        }
                    }
                }
            }

            if is_resizing {
                rt.PopAxisAlignedClip();
            }

            let _ = rt.EndDraw(None, None);
        }

        surf.present(self.hwnd, wx, wy);
    }
}

unsafe fn draw_triangle(
    factory: &ID2D1Factory,
    rt: &ID2D1DCRenderTarget,
    brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
    p0: D2D_POINT_2F,
    p1: D2D_POINT_2F,
    p2: D2D_POINT_2F,
) {
    if let Ok(geo) = factory.CreatePathGeometry() {
        if let Ok(sink) = geo.Open() {
            sink.BeginFigure(p0, D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(p1);
            sink.AddLine(p2);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            rt.FillGeometry(&geo, brush, None);
        }
    }
}

fn client_x_to_pill_x(client_x: i32, origin_x: f32) -> f32 {
    client_x as f32 - origin_x
}

fn resolve_lnk_target(lnk_path: &str) -> Option<String> {
    unsafe {
        let shell_link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let persist: IPersistFile = shell_link.cast().ok()?;
        let wide: Vec<u16> = OsStr::new(lnk_path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        persist.Load(PCWSTR(wide.as_ptr()), STGM(0)).ok()?;
        let mut target = [0u16; 1024];
        shell_link
            .GetPath(&mut target, std::ptr::null_mut(), 0)
            .ok()?;
        let end = target.iter().position(|&c| c == 0).unwrap_or(target.len());
        let resolved = String::from_utf16_lossy(&target[..end]);
        if resolved.is_empty() {
            None
        } else {
            Some(resolved)
        }
    }
}

fn primary_monitor_rect() -> RECT {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            info.rcMonitor
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            }
        }
    }
}

fn get_xy_lparam(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

/// Sends a `Win + <vk>` shortcut (used for 3-finger swipe up = Task View, down = Show Desktop).
fn send_win_combo(vk: u16) {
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
                    wVk: VIRTUAL_KEY(vk),
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    dwFlags: KEYEVENTF_KEYUP,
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

/// Dismisses the native Windows 11 Alt+Tab XAML overlay if the Precision Touchpad driver
/// opened it simultaneously while PillDock Glass is taking over.
fn dismiss_native_alt_tab() {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IsWindowVisible, ShowWindow, SW_HIDE};
    unsafe {
        let targets = [
            (w!("XamlExplorerHostIslandWindow"), w!("Cambio attività")),
            (w!("XamlExplorerHostIslandWindow"), w!("Task Switching")),
            (w!("MultitaskingViewFrame"), w!("Cambio attività")),
            (w!("MultitaskingViewFrame"), w!("Task Switching")),
        ];
        for (cls, title) in targets {
            if let Ok(h) = FindWindowW(cls, title) {
                if !h.0.is_null() && IsWindowVisible(h).as_bool() {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
        }
    }
}

impl DockApp {
    fn sync_hook_flags(&self) {
        HOOK_RADIAL_ENABLED.store(self.config.radial_menu.enabled, Ordering::Relaxed);
        HOOK_INTERCEPT_WIN.store(
            self.config.start_menu.use_custom_start && self.config.start_menu.intercept_win_key,
            Ordering::Relaxed,
        );
        HOOK_ALT_TAB_ENABLED.store(self.config.alt_tab.enabled, Ordering::Relaxed);
        if !self.config.alt_tab.enabled {
            ALT_TAB_OPEN.store(false, Ordering::Release);
        }
    }

    fn cleanup_hooks(&mut self) {
        unsafe {
            if let Some(mh) = self.mouse_hook.take() {
                let _ = UnhookWindowsHookEx(mh);
            }
            if let Some(kh) = self.kbd_hook.take() {
                let _ = UnhookWindowsHookEx(kh);
            }
            for h in self.win_event_hooks.drain(..) {
                let _ = UnhookWinEvent(h);
            }
            HOOK_DOCK_HWND.store(0, Ordering::Release);
            GLOBAL_DOCK_PTR = std::ptr::null_mut();
            if !self.hwnd.0.is_null() {
                let _ = UnregisterHotKey(self.hwnd, HOTKEY_RESTORE_TASKBAR);
                let _ = UnregisterHotKey(self.hwnd, HOTKEY_LAUNCHER);
            }
        }
    }
}

impl Drop for DockApp {
    fn drop(&mut self) {
        self.cleanup_hooks();
    }
}

unsafe extern "system" fn desktop_mouse_hook(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let dock_hwnd_raw = HOOK_DOCK_HWND.load(Ordering::Acquire);
    if code >= 0 && dock_hwnd_raw != 0 {
        let msg = wparam.0 as u32;
        if msg == WM_RBUTTONUP && SUPPRESS_NEXT_RBUTTONUP.swap(false, Ordering::Relaxed) {
            return LRESULT(1);
        }
        let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
        let is_note_trigger = (msg == WM_RBUTTONDOWN || msg == WM_MBUTTONDOWN) && ctrl_down;
        let is_radial_trigger = msg == WM_MBUTTONDOWN && !ctrl_down;

        if is_note_trigger || is_radial_trigger {
            let dock_hwnd = HWND(dock_hwnd_raw as *mut std::ffi::c_void);
            let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
            let pt = info.pt;
            let hit_hwnd = WindowFromPoint(pt);
            if !hit_hwnd.0.is_null() {
                let mut buf = [0u16; 64];
                let len = GetClassNameW(hit_hwnd, &mut buf);
                let cls = String::from_utf16_lossy(&buf[..len as usize]);
                let on_desktop = matches!(
                    cls.as_str(),
                    "SysListView32" | "SHELLDLL_DefView" | "Progman" | "WorkerW"
                );
                if on_desktop {
                    if is_note_trigger {
                        if msg == WM_RBUTTONDOWN {
                            SUPPRESS_NEXT_RBUTTONUP.store(true, Ordering::Relaxed);
                        }
                        let _ = PostMessageW(
                            dock_hwnd,
                            WM_TOGGLE_NOTE,
                            WPARAM(pt.x as usize),
                            LPARAM(pt.y as isize),
                        );
                        return LRESULT(1);
                    } else if is_radial_trigger && HOOK_RADIAL_ENABLED.load(Ordering::Relaxed) {
                        let _ = PostMessageW(
                            dock_hwnd,
                            WM_OPEN_RADIAL,
                            WPARAM(pt.x as usize),
                            LPARAM(pt.y as isize),
                        );
                        return LRESULT(1);
                    }
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

unsafe extern "system" fn win_key_hook(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let dock_hwnd_raw = HOOK_DOCK_HWND.load(Ordering::Acquire);
    if code >= 0 && dock_hwnd_raw != 0 {
        let dock_hwnd = HWND(dock_hwnd_raw as *mut std::ffi::c_void);
        let kbd = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let injected = (kbd.flags.0 & 0x10) != 0;
        let msg = wparam.0 as u32;
        let vk = kbd.vkCode as u16;

        // 1. Alt+Tab Glass Switcher interception (also captures injected Alt+Tab from
        //    Windows 11 Precision Touchpad 3-finger horizontal swipes; skipped in games)
        if HOOK_ALT_TAB_ENABLED.load(Ordering::Relaxed)
            && !HOOK_GAME_ACTIVE.load(Ordering::Relaxed)
        {
            let alt_down = (kbd.flags.0 & 0x20) != 0
                || (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
            let is_open = ALT_TAB_OPEN.load(Ordering::Acquire);

            if (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN) && vk == VK_TAB.0 && alt_down {
                let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                ALT_TAB_OPEN.store(true, Ordering::Release);
                let _ = PostMessageW(
                    dock_hwnd,
                    WM_ALT_TAB_STEP,
                    WPARAM(if shift { 1 } else { 0 }),
                    LPARAM(0),
                );
                return LRESULT(1);
            }

            if is_open {
                if (msg == WM_KEYUP || msg == WM_SYSKEYUP) && vk == VK_TAB.0 {
                    // Swallow orphan Tab release while switcher is open
                    return LRESULT(1);
                } else if (msg == WM_KEYUP || msg == WM_SYSKEYUP)
                    && (vk == VK_LMENU.0 || vk == VK_RMENU.0 || vk == VK_MENU.0)
                {
                    ALT_TAB_OPEN.store(false, Ordering::Release);
                    let _ = PostMessageW(dock_hwnd, WM_ALT_TAB_COMMIT, WPARAM(0), LPARAM(0));
                } else if (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN) && vk == VK_ESCAPE.0 {
                    ALT_TAB_OPEN.store(false, Ordering::Release);
                    let _ = PostMessageW(dock_hwnd, WM_ALT_TAB_CANCEL, WPARAM(0), LPARAM(0));
                    return LRESULT(1);
                } else if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                    let dir = if vk == VK_LEFT.0 {
                        Some(1usize)
                    } else if vk == VK_RIGHT.0 {
                        Some(2usize)
                    } else if vk == VK_UP.0 {
                        Some(3usize)
                    } else if vk == VK_DOWN.0 {
                        Some(4usize)
                    } else {
                        None
                    };
                    if let Some(d) = dir {
                        let _ = PostMessageW(dock_hwnd, WM_ALT_TAB_DIR, WPARAM(d), LPARAM(0));
                        return LRESULT(1);
                    }
                }
            }
        }

        // 2. Windows key interception for PillStart (physical key presses only)
        if !injected && HOOK_INTERCEPT_WIN.load(Ordering::Relaxed) {
                let is_win = vk == VK_LWIN.0 || vk == VK_RWIN.0;
                if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                    if is_win {
                        if !WIN_KEY_DOWN.load(Ordering::Relaxed) {
                            WIN_KEY_DOWN.store(true, Ordering::Relaxed);
                            WIN_COMBO_USED.store(false, Ordering::Relaxed);
                        }
                    } else if WIN_KEY_DOWN.load(Ordering::Relaxed) {
                        WIN_COMBO_USED.store(true, Ordering::Relaxed);
                    }
                } else if (msg == WM_KEYUP || msg == WM_SYSKEYUP) && is_win {
                    let trigger = WIN_KEY_DOWN.swap(false, Ordering::Relaxed)
                        && !WIN_COMBO_USED.swap(false, Ordering::Relaxed);
                    if trigger {
                        // Cancel native Windows Start activation cleanly via dummy unassigned VK
                        let dummy = [
                            INPUT {
                                r#type: INPUT_KEYBOARD,
                                Anonymous: INPUT_0 {
                                    ki: KEYBDINPUT {
                                        wVk: VIRTUAL_KEY(0xFF),
                                        ..Default::default()
                                    },
                                },
                            },
                            INPUT {
                                r#type: INPUT_KEYBOARD,
                                Anonymous: INPUT_0 {
                                    ki: KEYBDINPUT {
                                        wVk: VIRTUAL_KEY(0xFF),
                                        dwFlags: KEYEVENTF_KEYUP,
                                        ..Default::default()
                                    },
                                },
                            },
                        ];
                        let _ = SendInput(&dummy, std::mem::size_of::<INPUT>() as i32);
                        let _ = PostMessageW(dock_hwnd, WM_TOGGLE_START, WPARAM(0), LPARAM(0));
                    }
                }
            }
        }
    CallNextHookEx(None, code, wparam, lparam)
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if GLOBAL_DOCK_PTR.is_null() || hwnd.0.is_null() {
        return;
    }
    let Some(_guard) = BusyGuard::try_enter(&DOCK_BUSY) else {
        return;
    };
    let app = &mut *GLOBAL_DOCK_PTR;
    let border_on = app.config.appearance.active_window_border;
    let dimmer_on = app.config.appearance.focus_dimmer_enabled;
    if !border_on && !dimmer_on {
        return;
    }

    if event == EVENT_OBJECT_LOCATIONCHANGE {
        if !border_on || id_object != OBJID_WINDOW.0 || id_child != 0 {
            return;
        }
        if hwnd == GetForegroundWindow() {
            let accent = app.config.appearance.effective_accent();
            let mon = app.monitor_rect;
            if let Some(wb) = &mut app.window_border {
                wb.on_target_moved(hwnd, accent, mon);
            }
        }
    } else if event == EVENT_SYSTEM_FOREGROUND
        || event == EVENT_SYSTEM_MINIMIZESTART
        || event == EVENT_SYSTEM_MINIMIZEEND
    {
        let ignore = app.ignore_hwnds();
        let accent = app.config.appearance.effective_accent();
        let thick = app.config.appearance.border_thickness;
        let glow = app.config.appearance.border_glow;
        let aurora = app.config.appearance.border_aurora;
        let dim_op = app.config.appearance.focus_dimmer_opacity;
        let mon = app.monitor_rect;
        if border_on {
            if let Some(wb) = &mut app.window_border {
                wb.update(true, accent, thick, glow, aurora, &ignore, mon);
            }
        }
        if dimmer_on {
            if let Some(fd) = &mut app.focus_dimmer {
                fd.update(true, dim_op, &ignore, mon);
            }
        }
    }
}

unsafe extern "system" fn dock_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DockApp;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let Some(_guard) = BusyGuard::try_enter(&DOCK_BUSY) else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    let app = &mut *ptr;

    match msg {
        WM_TIMER => {
            match wparam.0 {
                TIMER_POLL => {
                    app.taskbar_guard.enforce();
                    app.refresh_items();
                    app.update_auto_hide_state();
                    // Poll dynamic Material You wallpaper accent (checks file mtime every ~4s)
                    if app.wallpaper_watcher.poll(
                        app.config.appearance.wallpaper_accent_enabled,
                        app.config.appearance.wallpaper_accent_auto_refresh,
                        app.config.appearance.wallpaper_accent_boost,
                    ) {
                        app.render();
                    }
                    let accent = app.config.appearance.effective_accent();
                    let ignore = app.ignore_hwnds();
                    let mon = app.monitor_rect;
                    let game_on = app.config.behavior.hide_on_fullscreen
                        && is_game_active(&ignore, mon);
                    HOOK_GAME_ACTIVE.store(game_on, Ordering::Relaxed);
                    if let Some(at) = &mut app.alt_tab {
                        at.poll_alt_released();
                        if matches!(app.touchpad.poll_timeout(), Some(TouchpadEvent::Commit)) {
                            at.commit();
                        }
                    }
                    // Poll native Windows toast notifications for the Top Island
                    if let Some(notif) = app.notif_watcher.poll(
                        app.config.top_island.enabled
                            && app.config.top_island.show_win_notifications
                            && !game_on,
                        app.config.top_island.notif_hide_native_toast,
                    ) {
                        let banner = format_notification_banner(
                            &notif,
                            app.config.top_island.notif_show_body,
                        );
                        if let Some(ti) = &mut app.top_island {
                            ti.show_notification(
                                banner,
                                app.config.top_island.notif_duration_ms,
                                accent,
                            );
                        }
                    }
                    let mut muted = false;
                    if let Some(osd) = &mut app.osd {
                        osd.poll(app.config.appearance.show_osd, accent, app.monitor_rect);
                        muted = osd.is_muted();
                    }
                    let cc_open = app
                        .control_center
                        .as_ref()
                        .map(|c| c.is_visible())
                        .unwrap_or(false)
                        || app
                            .calendar
                            .as_ref()
                            .map(|c| c.is_visible())
                            .unwrap_or(false)
                        || app
                            .weather_popup
                            .as_ref()
                            .map(|w| w.is_visible())
                            .unwrap_or(false)
                        || app
                            .timer_popup
                            .as_ref()
                            .map(|t| t.is_visible())
                            .unwrap_or(false);
                    let mut timer_finished = false;
                    let timer_snap = if let Some(tp) = &mut app.timer_popup {
                        timer_finished = tp.tick(
                            app.config.top_island.timer_presets,
                            app.config.top_island.timer_sound,
                        );
                        Some(tp.snapshot())
                    } else {
                        None
                    };
                    if app.config.appearance.audio_visualizer_enabled {
                        let snap = app.audio_viz.snapshot();
                        if snap.active {
                            app.ensure_anim_timer();
                        }
                    }
                    if let Some(ti) = &mut app.top_island {
                        ti.set_cc_open(cc_open);
                        if let Some(tsnap) = timer_snap {
                            ti.set_timer_state(tsnap, timer_finished, accent);
                        }
                        ti.poll(
                            &app.config.top_island,
                            app.config.behavior.hide_delay_ms,
                            app.config.behavior.hide_on_fullscreen,
                            app.config.appearance.island_events_enabled,
                            muted,
                            &ignore,
                            mon,
                        );
                        if let Some(wp) = &mut app.weather_popup {
                            if wp.is_visible() {
                                wp.update_data(ti.current_weather());
                            }
                        }
                    }
                    if let Some(sn) = &mut app.sticky_note {
                        sn.sync(
                            &app.config.sticky_note,
                            accent,
                            app.config.top_island.bg_style,
                            app.config.top_island.bg_style_end,
                            app.config.behavior.hide_on_fullscreen,
                            &ignore,
                            mon,
                        );
                    }
                    let enabled = app.config.appearance.active_window_border;
                    let thick = app.config.appearance.border_thickness;
                    let glow = app.config.appearance.border_glow;
                    let aurora = app.config.appearance.border_aurora;
                    if let Some(wb) = &mut app.window_border {
                        wb.update(enabled, accent, thick, glow, aurora, &ignore, mon);
                    }
                    let dim_on = app.config.appearance.focus_dimmer_enabled;
                    let dim_op = app.config.appearance.focus_dimmer_opacity;
                    if let Some(fd) = &mut app.focus_dimmer {
                        fd.update(dim_on, dim_op, &ignore, mon);
                    }
                }
                TIMER_ANIM => {
                    app.tick_animation();
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_RESTORE_TASKBAR {
                app.config.behavior.hide_native_taskbar = false;
                app.taskbar_guard.set_hidden(false);
                let _ = app.config.save();
            } else if wparam.0 as i32 == HOTKEY_LAUNCHER {
                app.monitor_rect = primary_monitor_rect();
                if let Some(ln) = &mut app.launcher {
                    ln.toggle(app.monitor_rect);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = get_xy_lparam(lparam);
            app.on_mouse_move(x, y);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            app.on_mouse_leave();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = get_xy_lparam(lparam);
            app.on_left_down(x, y);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = get_xy_lparam(lparam);
            app.on_left_up(x, y);
            LRESULT(0)
        }
        WM_MBUTTONUP => {
            let (x, y) = get_xy_lparam(lparam);
            app.on_middle_click(x, y);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (x, y) = get_xy_lparam(lparam);
            app.on_right_click(x, y);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            app.on_mouse_wheel(delta);
            LRESULT(0)
        }
        WM_DROPFILES => {
            app.on_drop_files(HDROP(wparam.0 as *mut std::ffi::c_void));
            LRESULT(0)
        }
        WM_TRAYICON => {
            let event = lparam.0 as u32;
            if event == WM_RBUTTONUP || event == WM_LBUTTONUP {
                if let Some(tray) = &app.tray {
                    let cmd = tray.show_menu(
                        app.config.behavior.auto_hide_mode,
                        app.config.behavior.hide_native_taskbar,
                        app.config.appearance.magnification_enabled,
                        app.config.appearance.show_music_pill,
                    );
                    app.handle_tray_command(cmd);
                }
            }
            LRESULT(0)
        }
        WM_MUSIC_CARD_CMD => {
            match wparam.0 {
                MUSIC_CMD_REDOCK => {
                    if let Some(mc) = &mut app.music_card {
                        mc.redock();
                    }
                    app.config.music_card.detached = false;
                    if app.config.music_card.position == MusicPosition::Floating {
                        app.config.music_card.position = MusicPosition::DockRight;
                    }
                    let _ = app.config.save();
                    app.compute_layout();
                    app.render();
                }
                MUSIC_CMD_POS_SAVED => {
                    if let Some(mc) = &app.music_card {
                        app.config.music_card.detached = mc.detached;
                        app.config.music_card.x = Some(mc.pos_x);
                        app.config.music_card.y = Some(mc.pos_y);
                        let _ = app.config.save();
                    }
                }
                MUSIC_CMD_VOL_UP => {
                    let accent = app.config.appearance.effective_accent();
                    if let Some(osd) = &mut app.osd {
                        osd.adjust_volume(
                            1,
                            app.config.appearance.show_osd,
                            accent,
                            app.monitor_rect,
                        );
                    }
                }
                MUSIC_CMD_VOL_DOWN => {
                    let accent = app.config.appearance.effective_accent();
                    if let Some(osd) = &mut app.osd {
                        osd.adjust_volume(
                            -1,
                            app.config.appearance.show_osd,
                            accent,
                            app.monitor_rect,
                        );
                    }
                }
                other => {
                    if let Some(cmd) = decode_owner_cmd(other) {
                        app.media.send(cmd);
                    }
                }
            }
            LRESULT(0)
        }
        WM_NOTE_CHANGED => {
            if let Some(sn) = &app.sticky_note {
                app.config.sticky_note = sn.config.clone();
                let _ = app.config.save();
            }
            LRESULT(0)
        }
        WM_TOGGLE_NOTE => {
            app.monitor_rect = primary_monitor_rect();
            let ignore = app.ignore_hwnds();
            if !(app.config.behavior.hide_on_fullscreen
                && is_game_active(&ignore, app.monitor_rect))
            {
                let cx = wparam.0 as i32;
                let cy = lparam.0 as i32;
                app.config.sticky_note.enabled = !app.config.sticky_note.enabled;
                if app.config.sticky_note.enabled && !app.config.sticky_note.locked {
                    let w = app.config.sticky_note.width.clamp(210, 440);
                    let h = app.config.sticky_note.height.clamp(150, 440);
                    app.config.sticky_note.x = (cx - w / 2).clamp(
                        app.monitor_rect.left + 12,
                        app.monitor_rect.right - w - 12,
                    );
                    app.config.sticky_note.y = (cy - 18).clamp(
                        app.monitor_rect.top + 12,
                        app.monitor_rect.bottom - h - 12,
                    );
                }
                let _ = app.config.save();
                let accent = app.config.appearance.effective_accent();
                if let Some(sn) = &mut app.sticky_note {
                    sn.sync(
                        &app.config.sticky_note,
                        accent,
                        app.config.top_island.bg_style,
                        app.config.top_island.bg_style_end,
                        app.config.behavior.hide_on_fullscreen,
                        &ignore,
                        app.monitor_rect,
                    );
                }
            }
            LRESULT(0)
        }
        WM_TOP_ISLAND_CMD => {
            app.monitor_rect = primary_monitor_rect();
            match wparam.0 {
                TOP_CMD_TOGGLE_CC => {
                    if let Some(cal) = &mut app.calendar {
                        cal.hide();
                    }
                    if let Some(wp) = &mut app.weather_popup {
                        wp.hide();
                    }
                    if let Some(tp) = &mut app.timer_popup {
                        tp.hide();
                    }
                    let accent = app.config.appearance.effective_accent();
                    let bg_style = app.config.top_island.bg_style;
                    let bg_style_end = app.config.top_island.bg_style_end;
                    let bg_opacity = app.config.top_island.bg_opacity;
                    let (ax, ty) = app
                        .top_island
                        .as_ref()
                        .map(|ti| (ti.anchor_center_x(), ti.bottom_y()))
                        .unwrap_or((app.monitor_rect.right / 2, 46));
                    if let Some(cc) = &mut app.control_center {
                        cc.toggle(
                            accent,
                            bg_style,
                            bg_style_end,
                            bg_opacity,
                            ax,
                            ty,
                            app.monitor_rect,
                        );
                        let open = cc.is_visible();
                        if let Some(ti) = &mut app.top_island {
                            ti.set_cc_open(open);
                        }
                    }
                }
                TOP_CMD_TOGGLE_CALENDAR => {
                    if let Some(cc) = &mut app.control_center {
                        cc.hide();
                    }
                    if let Some(wp) = &mut app.weather_popup {
                        wp.hide();
                    }
                    if let Some(tp) = &mut app.timer_popup {
                        tp.hide();
                    }
                    let accent = app.config.appearance.effective_accent();
                    let bg_style = app.config.top_island.bg_style;
                    let bg_style_end = app.config.top_island.bg_style_end;
                    let bg_opacity = app.config.top_island.bg_opacity;
                    let (ax, ty) = app
                        .top_island
                        .as_ref()
                        .map(|ti| (ti.anchor_center_x(), ti.bottom_y()))
                        .unwrap_or((app.monitor_rect.right / 2, 46));
                    if let Some(cal) = &mut app.calendar {
                        cal.toggle(
                            ax,
                            ty,
                            accent,
                            bg_style,
                            bg_style_end,
                            bg_opacity,
                            app.monitor_rect,
                        );
                        let open = cal.is_visible();
                        if let Some(ti) = &mut app.top_island {
                            ti.set_cc_open(open);
                        }
                    }
                }
                TOP_CMD_TOGGLE_WEATHER => {
                    if let Some(cc) = &mut app.control_center {
                        cc.hide();
                    }
                    if let Some(cal) = &mut app.calendar {
                        cal.hide();
                    }
                    if let Some(tp) = &mut app.timer_popup {
                        tp.hide();
                    }
                    let accent = app.config.appearance.effective_accent();
                    let bg_style = app.config.top_island.bg_style;
                    let bg_style_end = app.config.top_island.bg_style_end;
                    let bg_opacity = app.config.top_island.bg_opacity;
                    let (ax, ty, data) = app
                        .top_island
                        .as_ref()
                        .map(|ti| (ti.anchor_center_x(), ti.bottom_y(), ti.current_weather()))
                        .unwrap_or((app.monitor_rect.right / 2, 46, None));
                    if let Some(wp) = &mut app.weather_popup {
                        wp.toggle(
                            ax,
                            ty,
                            accent,
                            bg_style,
                            bg_style_end,
                            bg_opacity,
                            data,
                            app.monitor_rect,
                        );
                        let open = wp.is_visible();
                        if let Some(ti) = &mut app.top_island {
                            ti.set_cc_open(open);
                        }
                    }
                }
                TOP_CMD_REFRESH_WEATHER => {
                    if let Some(ti) = &mut app.top_island {
                        ti.refresh_weather();
                    }
                }
                TOP_CMD_TOGGLE_TIMER => {
                    if let Some(cc) = &mut app.control_center {
                        cc.hide();
                    }
                    if let Some(cal) = &mut app.calendar {
                        cal.hide();
                    }
                    if let Some(wp) = &mut app.weather_popup {
                        wp.hide();
                    }
                    let accent = app.config.appearance.effective_accent();
                    let bg_style = app.config.top_island.bg_style;
                    let bg_style_end = app.config.top_island.bg_style_end;
                    let bg_opacity = app.config.top_island.bg_opacity;
                    let presets = app.config.top_island.timer_presets;
                    let sound = app.config.top_island.timer_sound;
                    let (ax, ty) = app
                        .top_island
                        .as_ref()
                        .map(|ti| (ti.anchor_center_x(), ti.bottom_y()))
                        .unwrap_or((app.monitor_rect.right / 2, 46));
                    if let Some(tp) = &mut app.timer_popup {
                        tp.toggle(
                            ax,
                            ty,
                            accent,
                            bg_style,
                            bg_style_end,
                            bg_opacity,
                            presets,
                            sound,
                            app.monitor_rect,
                        );
                        let open = tp.is_visible();
                        if let Some(ti) = &mut app.top_island {
                            ti.set_cc_open(open);
                        }
                    }
                }
                TOP_CMD_OPEN_SETTINGS => {
                    if let Some(st) = &mut app.settings {
                        st.open(app.config.clone(), app.monitor_rect);
                    }
                }
                TOP_CMD_OPEN_LAUNCHER => {
                    if let Some(ln) = &mut app.launcher {
                        ln.toggle(app.monitor_rect);
                    }
                }
                TOP_CMD_VOL_UP => {
                    let accent = app.config.appearance.effective_accent();
                    if let Some(osd) = &mut app.osd {
                        osd.adjust_volume(1, app.config.appearance.show_osd, accent, app.monitor_rect);
                    }
                }
                TOP_CMD_VOL_DOWN => {
                    let accent = app.config.appearance.effective_accent();
                    if let Some(osd) = &mut app.osd {
                        osd.adjust_volume(-1, app.config.appearance.show_osd, accent, app.monitor_rect);
                    }
                }
                TOP_CMD_TOGGLE_MUTE => {
                    let accent = app.config.appearance.effective_accent();
                    if let Some(osd) = &mut app.osd {
                        osd.toggle_mute(app.config.appearance.show_osd, accent, app.monitor_rect);
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_SETTINGS_CHANGED => {
            if let Some(st) = &app.settings {
                let prev_music_pos = app.config.music_card.position;
                let prev_music_corner = app.config.music_card.corner;
                let mut new_cfg = st.config.clone();
                // Preserve live pinned list order & saved card coords from dock
                new_cfg.pinned = app.config.pinned.clone();
                new_cfg.music_card.x = app.config.music_card.x;
                new_cfg.music_card.y = app.config.music_card.y;
                new_cfg.music_card.detached =
                    new_cfg.music_card.position == MusicPosition::Floating;
                app.config = new_cfg;
                app.sync_hook_flags();
                app.wallpaper_watcher.poll(
                    app.config.appearance.wallpaper_accent_enabled,
                    app.config.appearance.wallpaper_accent_auto_refresh,
                    app.config.appearance.wallpaper_accent_boost,
                );
                app.taskbar_guard
                    .set_hidden(app.config.behavior.hide_native_taskbar);

                let corner_center = |corner: MusicCardCorner, mon: RECT| -> (i32, i32) {
                    match corner {
                        MusicCardCorner::TopLeft => (mon.left + 138, mon.top + 186),
                        MusicCardCorner::TopRight => (mon.right - 138, mon.top + 186),
                        MusicCardCorner::BottomLeft => (mon.left + 138, mon.bottom - 200),
                        MusicCardCorner::BottomRight => (mon.right - 138, mon.bottom - 200),
                    }
                };

                if !app.config.appearance.show_music_pill
                    || app.config.music_card.position != MusicPosition::Floating
                {
                    if let Some(mc) = &mut app.music_card {
                        mc.redock();
                    }
                    app.config.music_card.detached = false;
                } else if prev_music_pos != MusicPosition::Floating
                    || prev_music_corner != app.config.music_card.corner
                {
                    let (cx, cy) = corner_center(app.config.music_card.corner, app.monitor_rect);
                    let media = app.media_state.clone();
                    let mon = app.monitor_rect;
                    if let Some(mc) = &mut app.music_card {
                        mc.detach_at(cx, cy, mon, media, false);
                        app.config.music_card.detached = true;
                        app.config.music_card.x = Some(mc.pos_x);
                        app.config.music_card.y = Some(mc.pos_y);
                    }
                }
                if wparam.0 == 1 {
                    let _ = app.config.save();
                }
                let ignore = app.ignore_hwnds();
                let enabled = app.config.appearance.active_window_border;
                let accent = app.config.appearance.effective_accent();
                let mon = app.monitor_rect;
                let muted = app.osd.as_ref().map(|o| o.is_muted()).unwrap_or(false);
                app.audio_viz
                    .set_enabled(app.config.appearance.audio_visualizer_enabled);
                if let Some(ti) = &mut app.top_island {
                    ti.poll(
                        &app.config.top_island,
                        app.config.behavior.hide_delay_ms,
                        app.config.behavior.hide_on_fullscreen,
                        app.config.appearance.island_events_enabled,
                        muted,
                        &ignore,
                        mon,
                    );
                }
                if !app.config.top_island.enabled {
                    if let Some(cc) = &mut app.control_center {
                        cc.hide();
                    }
                }
                let thick = app.config.appearance.border_thickness;
                let glow = app.config.appearance.border_glow;
                let aurora = app.config.appearance.border_aurora;
                if let Some(wb) = &mut app.window_border {
                    wb.update(enabled, accent, thick, glow, aurora, &ignore, mon);
                }
                let dim_on = app.config.appearance.focus_dimmer_enabled;
                let dim_op = app.config.appearance.focus_dimmer_opacity;
                if let Some(fd) = &mut app.focus_dimmer {
                    fd.update(dim_on, dim_op, &ignore, mon);
                }
                app.compute_layout();
                app.render();
            }
            LRESULT(0)
        }
        WM_TOGGLE_START => {
            app.monitor_rect = primary_monitor_rect();
            let ignore = app.ignore_hwnds();
            if !(app.config.behavior.hide_on_fullscreen
                && is_game_active(&ignore, app.monitor_rect))
            {
                app.toggle_start_menu();
            }
            LRESULT(0)
        }
        WM_OPEN_RADIAL => {
            app.monitor_rect = primary_monitor_rect();
            let ignore = app.ignore_hwnds();
            if app.config.radial_menu.enabled
                && !(app.config.behavior.hide_on_fullscreen
                    && is_game_active(&ignore, app.monitor_rect))
            {
                let cx = wparam.0 as i32;
                let cy = lparam.0 as i32;
                let slices = app.config.radial_menu.slices.clone();
                let accent = app.config.appearance.effective_accent();
                let bg_style = app.config.appearance.bg_style;
                let bg_opacity = app.config.appearance.bg_opacity;
                if let Some(rm) = &mut app.radial_menu {
                    rm.open_at(cx, cy, slices, accent, bg_style, bg_opacity, app.monitor_rect);
                }
            }
            LRESULT(0)
        }
        WM_RADIAL_CMD => {
            app.monitor_rect = primary_monitor_rect();
            let idx = wparam.0;
            if let Some(slice_cfg) = app.config.radial_menu.slices.get(idx).cloned() {
                if let Some(custom_path) = slice_cfg.custom_path {
                    launch_app(&custom_path, "");
                } else {
                    match slice_cfg.action {
                        RadialAction::PlayPause => app.media.send(MediaCommand::TogglePlayPause),
                        RadialAction::NextTrack => app.media.send(MediaCommand::Next),
                        RadialAction::PrevTrack => app.media.send(MediaCommand::Previous),
                        RadialAction::MuteAudio => {
                            let accent = app.config.appearance.effective_accent();
                            if let Some(osd) = &mut app.osd {
                                osd.toggle_mute(
                                    app.config.appearance.show_osd,
                                    accent,
                                    app.monitor_rect,
                                );
                            }
                        }
                        RadialAction::ControlCenter => {
                            let accent = app.config.appearance.effective_accent();
                            let bg_style = app.config.top_island.bg_style;
                            let bg_style_end = app.config.top_island.bg_style_end;
                            let bg_opacity = app.config.top_island.bg_opacity;
                            let (ax, ty) = app
                                .top_island
                                .as_ref()
                                .map(|ti| (ti.anchor_center_x(), ti.bottom_y()))
                                .unwrap_or((app.monitor_rect.right / 2, 46));
                            if let Some(cc) = &mut app.control_center {
                                cc.toggle(
                                    accent,
                                    bg_style,
                                    bg_style_end,
                                    bg_opacity,
                                    ax,
                                    ty,
                                    app.monitor_rect,
                                );
                            }
                        }
                        RadialAction::Screenshot => launch_app("ms-screenclip:", ""),
                        RadialAction::Settings => {
                            if let Some(st) = &mut app.settings {
                                st.open(app.config.clone(), app.monitor_rect);
                            }
                        }
                        RadialAction::Explorer => launch_app("explorer.exe", ""),
                        RadialAction::Launcher => {
                            if let Some(ln) = &mut app.launcher {
                                ln.toggle(app.monitor_rect);
                            }
                        }
                        RadialAction::LockPc => {
                            launch_app("rundll32.exe", "user32.dll,LockWorkStation");
                        }
                        RadialAction::ShowDesktop => {
                            launch_app(
                                "explorer.exe",
                                "shell:::{3080F90D-D7AD-11D9-BD98-0000947B0057}",
                            );
                        }
                        RadialAction::TaskManager => launch_app("taskmgr.exe", ""),
                    }
                }
            }
            LRESULT(0)
        }
        WM_SETTINGS_TEST_NOTIF => {
            let accent = app.config.appearance.effective_accent();
            if let Some(ti) = &mut app.top_island {
                let text = if app.config.top_island.notif_show_body {
                    "PillDock · Notifica di test · Le notifiche di Windows appaiono qui!".to_string()
                } else {
                    "PillDock · Notifica di test".to_string()
                };
                ti.show_notification(text, app.config.top_island.notif_duration_ms, accent);
            }
            LRESULT(0)
        }
        WM_SETTINGS_REFRESH_WALLPAPER => {
            app.wallpaper_watcher
                .force_refresh(app.config.appearance.wallpaper_accent_boost);
            app.render();
            if let Some(st) = &mut app.settings {
                st.render_now();
            }
            LRESULT(0)
        }
        WM_INPUT => {
            let enabled = app.config.alt_tab.enabled
                && !HOOK_GAME_ACTIVE.load(Ordering::Relaxed);
            if let Some(ev) = app.touchpad.on_wm_input(lparam, enabled) {
                match ev {
                    TouchpadEvent::Step { reverse } => {
                        dismiss_native_alt_tab();
                        app.monitor_rect = primary_monitor_rect();
                        let ignore = app.ignore_hwnds();
                        let accent = app.config.appearance.effective_accent();
                        let cfg = app.config.alt_tab.clone();
                        let mon = app.monitor_rect;
                        if let Some(at) = &mut app.alt_tab {
                            at.set_touchpad_mode(true);
                            at.step(reverse, &cfg, accent, &ignore, mon);
                        }
                    }
                    TouchpadEvent::Commit => {
                        if let Some(at) = &mut app.alt_tab {
                            at.commit();
                        }
                    }
                    TouchpadEvent::SwipeUp => {
                        // 3-finger swipe up -> Windows Task View (Win + Tab)
                        send_win_combo(VK_TAB.0);
                    }
                    TouchpadEvent::SwipeDown => {
                        // 3-finger swipe down -> Show/Restore Desktop (Win + D)
                        send_win_combo(b'D' as u16);
                    }
                }
            }
            LRESULT(0)
        }
        WM_ALT_TAB_STEP => {
            let reverse = wparam.0 != 0;
            app.monitor_rect = primary_monitor_rect();
            let ignore = app.ignore_hwnds();
            let accent = app.config.appearance.effective_accent();
            let cfg = app.config.alt_tab.clone();
            let mon = app.monitor_rect;
            if let Some(at) = &mut app.alt_tab {
                at.set_touchpad_mode(false);
                at.step(reverse, &cfg, accent, &ignore, mon);
            }
            LRESULT(0)
        }
        WM_ALT_TAB_COMMIT => {
            if let Some(at) = &mut app.alt_tab {
                at.commit();
            }
            LRESULT(0)
        }
        WM_ALT_TAB_CANCEL => {
            if let Some(at) = &mut app.alt_tab {
                at.cancel();
            }
            LRESULT(0)
        }
        WM_ALT_TAB_DIR => {
            if let Some(at) = &mut app.alt_tab {
                match wparam.0 {
                    1 => at.move_selection(-1, 0),
                    2 => at.move_selection(1, 0),
                    3 => at.move_selection(0, -1),
                    4 => at.move_selection(0, 1),
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            app.cleanup_hooks();
            app.taskbar_guard.set_hidden(false);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_guard_blocks_reentrancy_and_releases_on_drop() {
        static TEST_BUSY: AtomicBool = AtomicBool::new(false);
        {
            let first = BusyGuard::try_enter(&TEST_BUSY);
            assert!(first.is_some());
            // Nested re-entrant entry must be blocked while first guard is alive
            assert!(BusyGuard::try_enter(&TEST_BUSY).is_none());
        }
        // Once dropped, entering again succeeds
        assert!(BusyGuard::try_enter(&TEST_BUSY).is_some());
    }
}
