mod input;
mod render;
mod wndproc;
use wndproc::{dock_wnd_proc, win_event_proc};

use crate::system::explorer_selection::{is_explorer_or_desktop_hwnd, query_selected_file};
use crate::ui::popups::alt_tab::{
    AltTabWindow, WM_ALT_TAB_CANCEL, WM_ALT_TAB_COMMIT, WM_ALT_TAB_DIR, WM_ALT_TAB_STEP,
};
use crate::ui::popups::quicklook::{
    QuickLookWindow, QUICKLOOK_OPEN, WM_QUICKLOOK_CLOSE, WM_QUICKLOOK_LOADED,
    WM_QUICKLOOK_OPEN_DEFAULT, WM_QUICKLOOK_REFRESH, WM_QUICKLOOK_TOGGLE,
};
use crate::system::apps_catalog::{normalize_app_id, SharedAppsCatalog};
use crate::system::audio_viz::{AudioVisualizer, AudioVizSnapshot};
use crate::ui::popups::calendar::{CalendarMutation, CalendarWindow};
use crate::core::config::{
    AutoHideMode, DockClickAction, DockConfig, IndicatorStyle, MusicCardCorner, MusicPosition,
    NotchStyle, RadialAction,
};
use crate::core::hooks::{
    clear_dock_hwnd, desktop_mouse_hook, is_game_active as is_hook_game_active, set_dock_hwnd,
    set_game_active as set_hook_game_active, sync_flags as sync_hook_flags_atomic, win_key_hook,
    WM_OPEN_TASKMGR,
};
use crate::core::win_utils::{
    dismiss_native_alt_tab, get_xy_lparam, primary_monitor_rect, read_clipboard_text,
    send_win_combo, BusyGuard,
};
use crate::system::taskmgr_engine::launch_pill_taskmgr;
use crate::ui::popups::control_center::{
    ControlCenterWindow, TOP_CMD_GCAL_LINK, TOP_CMD_GCAL_MUTATE, TOP_CMD_GCAL_OAUTH_LOGIN,
    TOP_CMD_GCAL_REFRESH, TOP_CMD_MEDIA_NEXT, TOP_CMD_MEDIA_PLAY_PAUSE, TOP_CMD_MEDIA_PREV,
    TOP_CMD_OPEN_LAUNCHER, TOP_CMD_OPEN_SETTINGS, TOP_CMD_OPEN_TASKMGR, TOP_CMD_REFRESH_WEATHER,
    TOP_CMD_SET_WEATHER_CITY, TOP_CMD_TOGGLE_CALENDAR, TOP_CMD_TOGGLE_CC, TOP_CMD_TOGGLE_MUTE,
    TOP_CMD_TOGGLE_NOTE, TOP_CMD_TOGGLE_TIMER, TOP_CMD_TOGGLE_WEATHER, TOP_CMD_VOL_DOWN,
    TOP_CMD_VOL_UP, WM_TOP_ISLAND_CMD,
};
use crate::ui::popups::sticky_note::{StickyNoteWindow, WM_NOTE_CHANGED, WM_TOGGLE_NOTE};
use crate::ui::popups::timer_popup::TimerPopupWindow;
use crate::ui::popups::weather_popup::WeatherPopupWindow;
use crate::ui::chrome::{draw_surface, set_global_surface_cfg, SurfaceSpec};
use crate::ui::overlays::focus_dimmer::FocusDimmer;
use crate::core::icons::IconCache;
use crate::ui::popups::launcher::LauncherWindow;
use crate::core::layered::{create_shared_dc_rt, trim_working_set, LayeredSurface};
use crate::system::gcal::GoogleCalendarService;
use crate::system::gcal_api::GoogleCalendarApiService;
use crate::system::lyrics::LyricsService;
use crate::system::media::{MediaCommand, MediaController, MediaState};
use crate::ui::popups::music_card::{
    decode_owner_cmd, MusicCardWindow, MUSIC_CMD_POS_SAVED, MUSIC_CMD_REDOCK, MUSIC_CMD_VOL_DOWN,
    MUSIC_CMD_VOL_UP, WM_MUSIC_CARD_CMD,
};
use crate::ui::overlays::osd::OsdWindow;
use crate::ui::overlays::preview::PreviewWindow;
use crate::ui::popups::radial_menu::{RadialMenuWindow, WM_OPEN_RADIAL, WM_RADIAL_CMD};
use crate::ui::settings::{
    SettingsWindow, WM_SETTINGS_CHANGED, WM_SETTINGS_REFRESH_WALLPAPER, WM_SETTINGS_TEST_NOTIF,
};
use crate::ui::popups::start_menu::{
    open_native_windows_start, StartMenuAction, StartMenuWindow, WM_START_CATALOG_READY,
    WM_START_MENU_ACTION, WM_TOGGLE_START,
};
use crate::system::taskbar::TaskbarGuard;
use crate::ui::overlays::tooltip::TooltipWindow;
use crate::ui::popups::pixel_perch::PixelPerchNotch;
use crate::ui::popups::top_island::TopIslandWindow;
use crate::system::touchpad::{register_touchpad_raw_input, TouchpadEvent, TouchpadGestureTracker};
use crate::system::tray::{
    TrayIcon, CMD_TRAY_ALWAYS_HIDE, CMD_TRAY_ALWAYS_VISIBLE, CMD_TRAY_EXIT, CMD_TRAY_OPEN_CONFIG,
    CMD_TRAY_RELOAD, CMD_TRAY_SETTINGS, CMD_TRAY_SMART, CMD_TRAY_TOGGLE_MAGNIFICATION,
    CMD_TRAY_TOGGLE_MUSIC, CMD_TRAY_TOGGLE_NATIVE_TASKBAR, WM_TRAYICON,
};
use crate::system::wallpaper_accent::WallpaperAccentWatcher;
use crate::system::win_notifications::{format_notification_banner, WinNotificationWatcher};
use crate::ui::overlays::window_border::WindowBorder;
use crate::system::windows_tracker::{
    activate_or_toggle_item, build_dock_items, close_item_windows, cycle_item_window,
    is_any_window_overlapping, is_fullscreen_active, is_game_active, launch_app, DockItem,
};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::AtomicBool;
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
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, TrackMouseEvent, UnregisterHotKey, MOD_ALT,
    MOD_CONTROL, MOD_SHIFT, TME_LEAVE, TRACKMOUSEEVENT, VK_SPACE, VK_TAB,
};
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, IShellLinkW, ShellLink, HDROP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, GetCursorPos,
    GetForegroundWindow, GetWindowLongPtrW, KillTimer, LoadCursorW, PostQuitMessage,
    RegisterClassW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
    SetWindowsHookExW, TrackPopupMenu, UnhookWindowsHookEx, CREATESTRUCTW,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
    EVENT_SYSTEM_MINIMIZESTART, GWLP_USERDATA, HHOOK, HWND_TOPMOST, IDC_HAND, MF_SEPARATOR,
    MF_STRING, OBJID_WINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TPM_RETURNCMD, WH_KEYBOARD_LL, WH_MOUSE_LL, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_DESTROY, WM_DROPFILES, WM_HOTKEY, WM_INPUT, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_RBUTTONUP, WM_TIMER,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WS_VISIBLE,
};

const TIMER_POLL: usize = 1;
const TIMER_ANIM: usize = 2;
const TIMER_QUICKLOOK_REFRESH: usize = 3;

static mut GLOBAL_DOCK_PTR: *mut DockApp = std::ptr::null_mut();
static DOCK_BUSY: AtomicBool = AtomicBool::new(false);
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
    pixel_perch: Option<Box<PixelPerchNotch>>,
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
    quicklook: Option<Box<QuickLookWindow>>,
    touchpad: TouchpadGestureTracker,
    wallpaper_watcher: WallpaperAccentWatcher,
    notif_watcher: WinNotificationWatcher,
    win_event_hooks: Vec<HWINEVENTHOOK>,
    mouse_hook: Option<HHOOK>,
    kbd_hook: Option<HHOOK>,
    media: MediaController,
    media_state: Option<MediaState>,
    lyrics: LyricsService,
    gcal: GoogleCalendarService,
    gcal_api: GoogleCalendarApiService,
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
        let media_needed = Self::media_polling_needed(&config);
        let media = MediaController::start(media_needed);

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
            pixel_perch: None,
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
            quicklook: None,
            touchpad: TouchpadGestureTracker::new(),
            wallpaper_watcher: WallpaperAccentWatcher::new(),
            notif_watcher: WinNotificationWatcher::new(),
            win_event_hooks: Vec::new(),
            mouse_hook: None,
            kbd_hook: None,
            media,
            media_state: None,
            lyrics: LyricsService::start(),
            gcal: GoogleCalendarService::new(),
            gcal_api: GoogleCalendarApiService::new(),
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
                        app.config.music_card.width,
                        app.config.music_card.height,
                        app.monitor_rect,
                    );
                }
            } else if let Some(mc) = &mut app.music_card {
                mc.set_saved_size(app.config.music_card.width, app.config.music_card.height);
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
            app.pixel_perch = PixelPerchNotch::new(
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
            app.calendar = CalendarWindow::new(hinstance, hwnd, shared_rt.clone(), &dwrite).ok();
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
            let apps_catalog = SharedAppsCatalog::start(hwnd, WM_START_CATALOG_READY);
            app.start_menu = StartMenuWindow::new(
                hinstance,
                hwnd,
                shared_rt.clone(),
                &dwrite,
                apps_catalog.clone(),
            )
            .ok();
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
            app.quicklook = QuickLookWindow::new(
                hinstance,
                hwnd,
                app.d2d_factory.clone(),
                shared_rt.clone(),
                &dwrite,
            )
            .ok();
            app.launcher = LauncherWindow::new(
                hinstance,
                app.d2d_factory.clone(),
                shared_rt,
                dwrite,
                apps_catalog,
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
            set_dock_hwnd(hwnd);
            app.sync_hook_flags();
            set_global_surface_cfg(app.config.appearance.surface_cfg());
            let init_accent = app.config.appearance.effective_accent();
            if let Some(mc) = &mut app.music_card {
                mc.set_theme(
                    app.config.appearance.bg_style,
                    app.config.appearance.bg_style_end,
                    app.config.appearance.bg_opacity,
                    init_accent,
                    app.monitor_rect,
                );
            }
            if let Some(osd) = &mut app.osd {
                osd.set_theme(
                    app.config.top_island.bg_style,
                    app.config.top_island.bg_style_end,
                    app.config.top_island.bg_opacity,
                    init_accent,
                );
            }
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
        if let Some(pp) = &self.pixel_perch {
            v.push(pp.hwnd);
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
            v.extend_from_slice(&wb.hwnds);
        }
        if let Some(fd) = &self.focus_dimmer {
            v.push(fd.hwnd);
        }
        if let Some(at) = &self.alt_tab {
            v.push(at.hwnd);
        }
        if let Some(ql) = &self.quicklook {
            v.push(ql.hwnd);
        }
        v
    }

    pub(super) fn active_top_anchor(&self) -> (i32, i32) {
        match self.config.top_island.notch_style {
            NotchStyle::Classic => self
                .top_island
                .as_ref()
                .map(|ti| (ti.anchor_center_x(), ti.bottom_y()))
                .unwrap_or((self.monitor_rect.right / 2, 46)),
            NotchStyle::PixelPerch => self
                .pixel_perch
                .as_ref()
                .map(|pp| (pp.anchor_center_x(), pp.bottom_y()))
                .unwrap_or((self.monitor_rect.right / 2, 42)),
        }
    }

    pub(super) fn set_active_top_popup_open(&mut self, open: bool) {
        if let Some(ti) = &mut self.top_island {
            ti.set_cc_open(open);
        }
        if let Some(pp) = &mut self.pixel_perch {
            pp.set_popup_open(open);
        }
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

        let new_media = if Self::media_polling_needed(&self.config) {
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
}

impl DockApp {
    pub(super) fn sync_settings_window(&mut self) {
        if let Some(st) = &mut self.settings {
            st.sync_external_config(&self.config);
        }
    }

    pub(super) fn refresh_all_module_themes(&mut self) {
        let accent = self.config.appearance.effective_accent();
        let mon = self.monitor_rect;
        let ignore = self.ignore_hwnds();
        let muted = self.osd.as_ref().map(|o| o.is_muted()).unwrap_or(false);
        let top_bg = self.config.top_island.bg_style;
        let top_bg_end = self.config.top_island.bg_style_end;
        let top_op = self.config.top_island.bg_opacity;
        let dock_top_y =
            mon.bottom - self.pill_height - self.config.appearance.bottom_margin - 14;

        if let Some(mc) = &mut self.music_card {
            mc.set_theme(
                self.config.appearance.bg_style,
                self.config.appearance.bg_style_end,
                self.config.appearance.bg_opacity,
                accent,
                mon,
            );
        }
        if let Some(osd) = &mut self.osd {
            osd.set_theme(top_bg, top_bg_end, top_op, accent);
        }
        if let Some(ql) = &mut self.quicklook {
            ql.update_theme(top_bg, top_bg_end, top_op.max(0.86), accent);
        }
        if let Some(sm) = &mut self.start_menu {
            sm.sync_from_config(
                &self.config.start_menu,
                accent,
                &self.config.pinned,
                dock_top_y,
                mon,
            );
        }
        if let Some(cc) = &mut self.control_center {
            cc.update_theme(accent, top_bg, top_bg_end, top_op);
        }
        if let Some(cal) = &mut self.calendar {
            cal.update_theme(accent, top_bg, top_bg_end, top_op);
        }
        if let Some(wp) = &mut self.weather_popup {
            wp.update_theme(accent, top_bg, top_bg_end, top_op);
        }
        if let Some(tp) = &mut self.timer_popup {
            tp.update_theme_and_cfg(
                accent,
                top_bg,
                top_bg_end,
                top_op,
                self.config.top_island.timer_presets,
                self.config.top_island.timer_sound,
            );
        }
        if self.config.top_island.enabled {
            match self.config.top_island.notch_style {
                NotchStyle::Classic => {
                    if let Some(ti) = &mut self.top_island {
                        ti.poll(
                            &self.config.top_island,
                            accent,
                            self.config.behavior.hide_delay_ms,
                            self.config.behavior.hide_on_fullscreen,
                            self.config.appearance.island_events_enabled,
                            muted,
                            &ignore,
                            mon,
                        );
                    }
                }
                NotchStyle::PixelPerch => {
                    let weather_now = self
                        .top_island
                        .as_ref()
                        .and_then(|ti| ti.current_weather());
                    if let Some(pp) = &mut self.pixel_perch {
                        pp.poll(
                            &self.config.top_island,
                            self.config.behavior.hide_delay_ms,
                            self.config.behavior.hide_on_fullscreen,
                            muted,
                            weather_now,
                            accent,
                            &ignore,
                            mon,
                        );
                    }
                }
            }
        }
        if let Some(sn) = &mut self.sticky_note {
            sn.sync(
                &self.config.sticky_note,
                accent,
                top_bg,
                top_bg_end,
                self.config.behavior.hide_on_fullscreen,
                &ignore,
                mon,
            );
        }
        if let Some(wb) = &mut self.window_border {
            wb.update(
                self.config.appearance.active_window_border,
                accent,
                self.config.appearance.border_thickness,
                self.config.appearance.border_glow,
                self.config.appearance.border_aurora,
                &ignore,
                mon,
            );
        }
        self.render();
        if let Some(st) = &mut self.settings {
            st.render_now();
        }
        crate::ui::taskmgr::notify_taskmgr_theme_changed();
    }

    fn media_polling_needed(cfg: &DockConfig) -> bool {
        cfg.appearance.show_music_pill
            || (cfg.top_island.enabled
                && (cfg.top_island.show_live_lyrics
                    || cfg.top_island.notch_style == NotchStyle::PixelPerch))
    }

    pub(super) fn apply_live_config(&mut self, prev: &DockConfig, save: bool) {
        self.monitor_rect = primary_monitor_rect();
        set_global_surface_cfg(self.config.appearance.surface_cfg());
        self.wallpaper_watcher.poll(
            self.config.appearance.wallpaper_accent_enabled,
            self.config.appearance.wallpaper_accent_auto_refresh,
            self.config.appearance.wallpaper_accent_boost,
        );
        self.taskbar_guard
            .set_hidden(self.config.behavior.hide_native_taskbar);
        self.sync_hook_flags();

        let ignore = self.ignore_hwnds();
        let mon = self.monitor_rect;
        let accent = self.config.appearance.effective_accent();
        let muted = self.osd.as_ref().map(|o| o.is_muted()).unwrap_or(false);
        let game_on = self.config.behavior.hide_on_fullscreen && is_game_active(&ignore, mon);
        set_hook_game_active(game_on);

        // 1. Dock interaction flags (immediate cleanup when toggled OFF)
        if !self.config.appearance.hover_preview_enabled {
            self.preview.hide();
        }
        if !self.config.appearance.magnification_enabled {
            self.start_mag_scale = 1.0;
            self.start_mag_tilt = 0.0;
            for s in &mut self.mag_scales {
                *s = 1.0;
            }
            for t in &mut self.mag_tilts {
                *t = 0.0;
            }
        }
        if !self.config.appearance.bounce_enabled {
            for b in &mut self.bounce_anim {
                *b = 0.0;
            }
        }

        // 2. Audio Visualizer & Media SMTC worker (stop background polling when disabled)
        self.media.set_enabled(Self::media_polling_needed(&self.config));
        self.audio_viz
            .set_enabled(self.config.appearance.audio_visualizer_enabled);
        let viz_intensity = self.config.appearance.audio_visualizer_intensity;
        if !self.config.appearance.audio_visualizer_enabled {
            self.viz_snap = AudioVizSnapshot::default();
            if let Some(mc) = &mut self.music_card {
                mc.update_viz(self.viz_snap, viz_intensity);
            }
        } else if let Some(mc) = &mut self.music_card {
            mc.update_viz(self.viz_snap, viz_intensity);
        }

        // 3. Music Pill & Floating Music Card (including OFF -> ON in Floating mode!)
        let corner_center = |corner: MusicCardCorner, m: RECT| -> (i32, i32) {
            match corner {
                MusicCardCorner::TopLeft => (m.left + 138, m.top + 186),
                MusicCardCorner::TopRight => (m.right - 138, m.top + 186),
                MusicCardCorner::BottomLeft => (m.left + 138, m.bottom - 200),
                MusicCardCorner::BottomRight => (m.right - 138, m.bottom - 200),
            }
        };

        if !self.config.appearance.show_music_pill {
            self.media_state = None;
            self.art_bitmap = None;
            if let Some(mc) = &mut self.music_card {
                mc.redock();
                mc.update_media(None, mon);
            }
            self.config.music_card.detached = false;
        } else {
            if self.media_state.is_none() {
                self.media_state = self.media.snapshot();
            }
            if self.config.music_card.position != MusicPosition::Floating {
                if let Some(mc) = &mut self.music_card {
                    mc.redock();
                }
                self.config.music_card.detached = false;
            } else {
                let need_detach = !prev.appearance.show_music_pill
                    || prev.music_card.position != MusicPosition::Floating
                    || prev.music_card.corner != self.config.music_card.corner
                    || !self.is_music_detached();
                if need_detach {
                    let (cx, cy) = corner_center(self.config.music_card.corner, mon);
                    let media = self.media_state.clone();
                    if let Some(mc) = &mut self.music_card {
                        mc.detach_at(cx, cy, mon, media, false);
                        self.config.music_card.detached = true;
                        self.config.music_card.x = Some(mc.pos_x);
                        self.config.music_card.y = Some(mc.pos_y);
                    }
                }
            }
        }

        // 4. Live Lyrics sync across TopIsland, PixelPerch, and MusicCard
        let want_top_lyrics =
            self.config.top_island.enabled && self.config.top_island.show_live_lyrics;
        let want_card_lyrics =
            self.config.appearance.show_music_pill && self.config.appearance.music_card_lyrics;
        let is_playing = self
            .media_state
            .as_ref()
            .map(|m| m.is_playing)
            .unwrap_or(false);
        let lyric_snap = if want_top_lyrics || want_card_lyrics {
            self.lyrics.resolve(self.media_state.as_ref())
        } else {
            None
        };
        if let Some(mc) = &mut self.music_card {
            mc.set_theme(
                self.config.appearance.bg_style,
                self.config.appearance.bg_style_end,
                self.config.appearance.bg_opacity,
                accent,
                mon,
            );
            mc.update_lyrics(want_card_lyrics, lyric_snap.as_ref());
        }

        // 5. Top Island / PixelPerch dispatch (never wake Classic when PixelPerch is selected!)
        if !self.config.top_island.enabled {
            if let Some(ti) = &mut self.top_island {
                ti.force_hide();
            }
            if let Some(pp) = &mut self.pixel_perch {
                pp.force_hide();
            }
            if let Some(cc) = &mut self.control_center {
                cc.hide();
            }
            if let Some(cal) = &mut self.calendar {
                cal.hide();
            }
            if let Some(wp) = &mut self.weather_popup {
                wp.hide();
            }
            if let Some(tp) = &mut self.timer_popup {
                tp.hide();
            }
        } else {
            if !self.config.top_island.show_weather {
                if let Some(wp) = &mut self.weather_popup {
                    wp.hide();
                }
            }
            match self.config.top_island.notch_style {
                NotchStyle::Classic => {
                    if let Some(pp) = &mut self.pixel_perch {
                        pp.force_hide();
                    }
                    if let Some(ti) = &mut self.top_island {
                        if !self.config.top_island.show_win_notifications {
                            ti.dismiss_win_notification();
                        }
                        ti.set_live_lyrics(want_top_lyrics, is_playing, lyric_snap.as_ref(), accent);
                        ti.poll(
                            &self.config.top_island,
                            accent,
                            self.config.behavior.hide_delay_ms,
                            self.config.behavior.hide_on_fullscreen,
                            self.config.appearance.island_events_enabled,
                            muted,
                            &ignore,
                            mon,
                        );
                    }
                }
                NotchStyle::PixelPerch => {
                    let weather_now = if let Some(ti) = &mut self.top_island {
                        ti.force_hide();
                        if self.config.top_island.show_weather {
                            ti.poll_weather_only(true, &self.config.top_island.weather_city);
                            ti.current_weather()
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(pp) = &mut self.pixel_perch {
                        if !self.config.top_island.show_win_notifications
                            && !self.config.appearance.island_events_enabled
                        {
                            pp.dismiss_banner();
                        }
                        pp.set_media_and_lyrics(
                            self.media_state.clone(),
                            lyric_snap.as_ref(),
                            want_top_lyrics,
                        );
                        pp.poll(
                            &self.config.top_island,
                            self.config.behavior.hide_delay_ms,
                            self.config.behavior.hide_on_fullscreen,
                            muted,
                            weather_now,
                            accent,
                            &ignore,
                            mon,
                        );
                    }
                }
            }
        }

        // 6. Start Menu, Popups, Tools & Hooks cleanup
        let top_bg = self.config.top_island.bg_style;
        let top_bg_end = self.config.top_island.bg_style_end;
        let top_op = self.config.top_island.bg_opacity;
        let dock_top_y =
            mon.bottom - self.pill_height - self.config.appearance.bottom_margin - 14;

        if let Some(sm) = &mut self.start_menu {
            if !self.config.start_menu.use_custom_start {
                sm.hide();
            } else {
                sm.sync_from_config(
                    &self.config.start_menu,
                    accent,
                    &self.config.pinned,
                    dock_top_y,
                    mon,
                );
            }
        }
        if let Some(rm) = &mut self.radial_menu {
            if !self.config.radial_menu.enabled {
                rm.hide();
            }
        }
        if !self.config.alt_tab.enabled {
            self.touchpad.reset();
            if let Some(at) = &mut self.alt_tab {
                at.cancel();
            }
        }
        if let Some(ql) = &mut self.quicklook {
            if !self.config.quicklook.enabled {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_QUICKLOOK_REFRESH);
                }
                ql.hide();
            } else {
                ql.update_theme(top_bg, top_bg_end, top_op.max(0.86), accent);
            }
        }
        if let Some(osd) = &mut self.osd {
            osd.set_theme(top_bg, top_bg_end, top_op, accent);
            if !self.config.appearance.show_osd {
                osd.hide();
            }
        }
        if let Some(cc) = &mut self.control_center {
            cc.update_theme(accent, top_bg, top_bg_end, top_op);
        }
        if let Some(cal) = &mut self.calendar {
            cal.update_theme(accent, top_bg, top_bg_end, top_op);
        }
        if let Some(wp) = &mut self.weather_popup {
            wp.update_theme(accent, top_bg, top_bg_end, top_op);
        }
        if let Some(tp) = &mut self.timer_popup {
            tp.update_theme_and_cfg(
                accent,
                top_bg,
                top_bg_end,
                top_op,
                self.config.top_island.timer_presets,
                self.config.top_island.timer_sound,
            );
        }
        if let Some(sn) = &mut self.sticky_note {
            sn.sync(
                &self.config.sticky_note,
                accent,
                top_bg,
                top_bg_end,
                self.config.behavior.hide_on_fullscreen,
                &ignore,
                mon,
            );
        }
        if let Some(wb) = &mut self.window_border {
            wb.update(
                self.config.appearance.active_window_border,
                accent,
                self.config.appearance.border_thickness,
                self.config.appearance.border_glow,
                self.config.appearance.border_aurora,
                &ignore,
                mon,
            );
        }
        if let Some(fd) = &mut self.focus_dimmer {
            fd.update(
                self.config.appearance.focus_dimmer_enabled,
                self.config.appearance.focus_dimmer_opacity,
                &ignore,
                mon,
            );
        }

        if save {
            let _ = self.config.save();
            crate::ui::taskmgr::notify_taskmgr_theme_changed();
        }
        self.compute_layout();
        self.update_auto_hide_state();
        self.render();
        if let Some(st) = &mut self.settings {
            st.render_now();
        }
    }

    fn sync_hook_flags(&self) {
        sync_hook_flags_atomic(
            self.config.radial_menu.enabled,
            self.config.start_menu.use_custom_start && self.config.start_menu.intercept_win_key,
            self.config.alt_tab.enabled,
            self.config.quicklook.enabled,
            self.config.taskmgr.intercept_ctrl_shift_esc,
        );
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
            clear_dock_hwnd();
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
