use crate::core::config::{AccentColor, BackgroundStyle};
use crate::core::layered::{trim_working_set, LayeredSurface};
use crate::system::gcal::{
    load_local_events, parse_time_sort_mins, save_local_events, CalendarEvent,
};
use crate::system::gcal_api::GCalApiStatus;
use crate::system::windows_tracker::launch_app;
use crate::ui::popups::control_center::{
    TOP_CMD_GCAL_LINK, TOP_CMD_GCAL_MUTATE, TOP_CMD_GCAL_OAUTH_LOGIN, TOP_CMD_GCAL_REFRESH,
    WM_TOP_ISLAND_CMD,
};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, SYSTEMTIME, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DCRenderTarget, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, LoadCursorW, PostMessageW, RegisterClassW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW,
    GWLP_USERDATA, HWND_TOPMOST, IDC_HAND, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOW, WA_INACTIVE,
    WM_ACTIVATE, WM_CHAR, WM_KEYDOWN, WM_LBUTTONUP, WM_NCCREATE, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const CAL_W: i32 = 316;
const CAL_H: i32 = 442;
const SHADOW_PAD: i32 = 14;

pub enum CalendarMutation {
    Create {
        year: i32,
        month: i32,
        day: i32,
        start_time: String,
        title: String,
    },
    Update {
        google_id: String,
        year: i32,
        month: i32,
        day: i32,
        start_time: String,
        title: String,
    },
    Delete {
        google_id: String,
    },
}

pub struct CalendarWindow {
    pub hwnd: HWND,
    owner_hwnd: HWND,
    rt: ID2D1DCRenderTarget,
    title_fmt: IDWriteTextFormat,
    dow_fmt: IDWriteTextFormat,
    day_fmt: IDWriteTextFormat,
    btn_fmt: IDWriteTextFormat,
    ev_fmt: IDWriteTextFormat,
    surface: Option<LayeredSurface>,

    visible: bool,
    view_year: i32,
    view_month: i32, // 1..=12
    sel_year: i32,
    sel_month: i32,
    sel_day: i32,
    events: Vec<CalendarEvent>,
    local_events: Vec<CalendarEvent>,
    gcal_linked: bool,
    api_status: GCalApiStatus,
    pending_mutation: Option<CalendarMutation>,
    // Inline event editor state (create / edit / delete directly inside the notch calendar)
    editing: bool,
    edit_id: Option<u64>,
    edit_google_id: Option<String>,
    edit_field: usize, // 0 = title, 1 = time
    edit_title: String,
    edit_time: String,
    accent: AccentColor,
    bg_style: BackgroundStyle,
    bg_style_end: Option<BackgroundStyle>,
    bg_opacity: f32,
    pos_x: i32,
    pos_y: i32,
}

impl CalendarWindow {
    pub fn new(
        hinstance: HINSTANCE,
        owner_hwnd: HWND,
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

        let title_fmt =
            make_fmt(17.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let dow_fmt =
            make_fmt(12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let day_fmt =
            make_fmt(14.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let btn_fmt =
            make_fmt(13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let ev_fmt =
            make_fmt(12.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;

        let st: SYSTEMTIME = unsafe { GetLocalTime() };
        let mut cal = Box::new(Self {
            hwnd: HWND(std::ptr::null_mut()),
            owner_hwnd,
            rt,
            title_fmt,
            dow_fmt,
            day_fmt,
            btn_fmt,
            ev_fmt,
            surface: None,
            visible: false,
            view_year: st.wYear as i32,
            view_month: st.wMonth as i32,
            sel_year: st.wYear as i32,
            sel_month: st.wMonth as i32,
            sel_day: st.wDay as i32,
            events: Vec::new(),
            local_events: load_local_events(),
            gcal_linked: false,
            api_status: GCalApiStatus::NoCredentials,
            pending_mutation: None,
            editing: false,
            edit_id: None,
            edit_google_id: None,
            edit_field: 0,
            edit_title: String::new(),
            edit_time: String::new(),
            accent: AccentColor::Ice,
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            bg_opacity: 0.90,
            pos_x: 0,
            pos_y: 0,
        });

        unsafe {
            let class_name = w!("PillDockCalendarClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(cal_wnd_proc),
                hInstance: hinstance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let ptr = &mut *cal as *mut CalendarWindow as *mut std::ffi::c_void;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class_name,
                w!("Calendario PillDock"),
                WS_POPUP,
                0,
                0,
                CAL_W + SHADOW_PAD * 2,
                CAL_H + SHADOW_PAD * 2,
                None,
                None,
                hinstance,
                Some(ptr),
            )?;
            cal.hwnd = hwnd;
        }

        Ok(cal)
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn toggle(
        &mut self,
        anchor_cx: i32,
        anchor_bottom_y: i32,
        accent: AccentColor,
        bg_style: BackgroundStyle,
        bg_style_end: Option<BackgroundStyle>,
        bg_opacity: f32,
        monitor_rect: RECT,
    ) {
        if self.visible {
            self.hide();
            return;
        }
        let st: SYSTEMTIME = unsafe { GetLocalTime() };
        self.view_year = st.wYear as i32;
        self.view_month = st.wMonth as i32;
        self.sel_year = st.wYear as i32;
        self.sel_month = st.wMonth as i32;
        self.sel_day = st.wDay as i32;
        self.accent = accent;
        self.bg_style = bg_style;
        self.bg_style_end = bg_style_end;
        self.bg_opacity = bg_opacity;

        let win_w = CAL_W + SHADOW_PAD * 2;
        let x = (anchor_cx - win_w / 2).clamp(
            monitor_rect.left + 8 - SHADOW_PAD,
            monitor_rect.right - 8 - win_w + SHADOW_PAD,
        );
        self.pos_x = x;
        self.pos_y = anchor_bottom_y + 8 - SHADOW_PAD;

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

    pub fn update_events(
        &mut self,
        events: Vec<CalendarEvent>,
        linked: bool,
        api_status: GCalApiStatus,
    ) {
        if self.events != events || self.gcal_linked != linked || self.api_status != api_status {
            self.events = events;
            self.gcal_linked = linked;
            self.api_status = api_status;
            if self.visible {
                self.render();
            }
        }
    }

    pub fn take_mutation(&mut self) -> Option<CalendarMutation> {
        self.pending_mutation.take()
    }

    pub fn hide(&mut self) {
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            self.editing = false;
            self.surface = None;
            trim_working_set();
        }
    }

    fn all_events_for_day(&self, y: i32, m: i32, d: i32) -> Vec<CalendarEvent> {
        let mut out: Vec<CalendarEvent> = self
            .events
            .iter()
            .chain(self.local_events.iter())
            .filter(|e| e.year == y && e.month == m && e.day == d)
            .cloned()
            .collect();
        out.sort_by(|a, b| (a.sort_mins, &a.title).cmp(&(b.sort_mins, &b.title)));
        out
    }

    fn has_any_event(&self, y: i32, m: i32, d: i32) -> bool {
        self.events
            .iter()
            .chain(self.local_events.iter())
            .any(|e| e.year == y && e.month == m && e.day == d)
    }

    fn start_new_event(&mut self) {
        self.editing = true;
        self.edit_id = None;
        self.edit_google_id = None;
        self.edit_field = 0;
        self.edit_title.clear();
        self.edit_time = "09:00".to_string();
        self.render();
    }

    fn start_edit_event(&mut self, ev: &CalendarEvent) {
        if ev.local_id.is_none() && ev.google_id.is_none() {
            return;
        }
        self.editing = true;
        self.edit_id = ev.local_id;
        self.edit_google_id = ev.google_id.clone();
        self.edit_field = 0;
        self.edit_title = ev.title.clone();
        self.edit_time = if ev.start_time == "Tutto il giorno" {
            String::new()
        } else {
            ev.start_time.clone()
        };
        self.render();
    }

    fn save_edited_event(&mut self) {
        let title = self.edit_title.trim().to_string();
        if title.is_empty() {
            self.editing = false;
            self.render();
            return;
        }
        let (start_time, sort_mins) = parse_time_sort_mins(&self.edit_time);
        if let Some(gid) = self.edit_google_id.take() {
            // Two-way Google Calendar API PATCH
            if let Some(ev) = self.events.iter_mut().find(|e| e.google_id.as_deref() == Some(gid.as_str())) {
                ev.title = title.clone();
                ev.start_time = start_time.clone();
                ev.sort_mins = sort_mins;
            }
            self.pending_mutation = Some(CalendarMutation::Update {
                google_id: gid,
                year: self.sel_year,
                month: self.sel_month,
                day: self.sel_day,
                start_time: self.edit_time.trim().to_string(),
                title,
            });
            unsafe {
                let _ = PostMessageW(self.owner_hwnd, WM_TOP_ISLAND_CMD, WPARAM(TOP_CMD_GCAL_MUTATE), LPARAM(0));
            }
        } else if self.edit_id.is_none() && self.api_status == GCalApiStatus::Connected {
            // Two-way Google Calendar API POST (plus optimistic UI entry)
            self.events.push(CalendarEvent {
                local_id: None,
                google_id: Some("pending".to_string()),
                year: self.sel_year,
                month: self.sel_month,
                day: self.sel_day,
                start_time,
                sort_mins,
                title: title.clone(),
            });
            self.pending_mutation = Some(CalendarMutation::Create {
                year: self.sel_year,
                month: self.sel_month,
                day: self.sel_day,
                start_time: self.edit_time.trim().to_string(),
                title,
            });
            unsafe {
                let _ = PostMessageW(self.owner_hwnd, WM_TOP_ISLAND_CMD, WPARAM(TOP_CMD_GCAL_MUTATE), LPARAM(0));
            }
        } else if let Some(id) = self.edit_id {
            if let Some(ev) = self.local_events.iter_mut().find(|e| e.local_id == Some(id)) {
                ev.title = title;
                ev.start_time = start_time;
                ev.sort_mins = sort_mins;
            }
            save_local_events(&self.local_events);
        } else {
            let next_id = self
                .local_events
                .iter()
                .filter_map(|e| e.local_id)
                .max()
                .unwrap_or(0)
                + 1;
            self.local_events.push(CalendarEvent {
                local_id: Some(next_id),
                google_id: None,
                year: self.sel_year,
                month: self.sel_month,
                day: self.sel_day,
                start_time,
                sort_mins,
                title,
            });
            save_local_events(&self.local_events);
        }
        self.editing = false;
        self.edit_id = None;
        self.render();
    }

    fn delete_edited_event(&mut self) {
        if let Some(gid) = self.edit_google_id.take() {
            self.events.retain(|e| e.google_id.as_deref() != Some(gid.as_str()));
            self.pending_mutation = Some(CalendarMutation::Delete { google_id: gid });
            unsafe {
                let _ = PostMessageW(self.owner_hwnd, WM_TOP_ISLAND_CMD, WPARAM(TOP_CMD_GCAL_MUTATE), LPARAM(0));
            }
        } else if let Some(id) = self.edit_id.take() {
            self.local_events.retain(|e| e.local_id != Some(id));
            save_local_events(&self.local_events);
        }
        self.editing = false;
        self.render();
    }

    fn edit_time_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + 22.0,
            top: oy + 334.0,
            right: ox + 88.0,
            bottom: oy + 362.0,
        }
    }

    fn edit_title_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + 94.0,
            top: oy + 334.0,
            right: ox + CAL_W as f32 - 22.0,
            bottom: oy + 362.0,
        }
    }

    fn edit_save_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + 16.0,
            top: oy + CAL_H as f32 - 38.0,
            right: ox + 126.0,
            bottom: oy + CAL_H as f32 - 12.0,
        }
    }

    fn edit_delete_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + 132.0,
            top: oy + CAL_H as f32 - 38.0,
            right: ox + 216.0,
            bottom: oy + CAL_H as f32 - 12.0,
        }
    }

    fn edit_cancel_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + 222.0,
            top: oy + CAL_H as f32 - 38.0,
            right: ox + CAL_W as f32 - 16.0,
            bottom: oy + CAL_H as f32 - 12.0,
        }
    }

    fn on_char(&mut self, ch: char) {
        if !self.editing {
            return;
        }
        if ch == '\r' || ch == '\n' {
            self.save_edited_event();
        } else if ch == '\t' {
            self.edit_field = 1 - self.edit_field;
            self.render();
        } else if ch == '\x1b' {
            self.editing = false;
            self.render();
        } else if ch == '\x08' {
            if self.edit_field == 0 {
                self.edit_title.pop();
            } else {
                self.edit_time.pop();
            }
            self.render();
        } else if !ch.is_control() {
            if self.edit_field == 0 {
                if self.edit_title.chars().count() < 42 {
                    self.edit_title.push(ch);
                    self.render();
                }
            } else if (ch.is_ascii_digit() || ch == ':') && self.edit_time.len() < 5 {
                self.edit_time.push(ch);
                self.render();
            }
        }
    }

    fn prev_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + CAL_W as f32 - 118.0,
            top: oy + 16.0,
            right: ox + CAL_W as f32 - 90.0,
            bottom: oy + 42.0,
        }
    }

    fn today_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + CAL_W as f32 - 86.0,
            top: oy + 16.0,
            right: ox + CAL_W as f32 - 44.0,
            bottom: oy + 42.0,
        }
    }

    fn next_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + CAL_W as f32 - 40.0,
            top: oy + 16.0,
            right: ox + CAL_W as f32 - 12.0,
            bottom: oy + 42.0,
        }
    }

    fn in_rect(r: D2D_RECT_F, fx: f32, fy: f32) -> bool {
        fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom
    }

    fn gcal_add_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + 16.0,
            top: oy + CAL_H as f32 - 38.0,
            right: ox + 130.0,
            bottom: oy + CAL_H as f32 - 12.0,
        }
    }

    fn gcal_open_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + 136.0,
            top: oy + CAL_H as f32 - 38.0,
            right: ox + CAL_W as f32 - 54.0,
            bottom: oy + CAL_H as f32 - 12.0,
        }
    }

    fn gcal_refresh_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + CAL_W as f32 - 48.0,
            top: oy + CAL_H as f32 - 38.0,
            right: ox + CAL_W as f32 - 16.0,
            bottom: oy + CAL_H as f32 - 12.0,
        }
    }

    fn on_left_up(&mut self, x: i32, y: i32) {
        let fx = x as f32;
        let fy = y as f32;
        if Self::in_rect(Self::prev_btn_rect(), fx, fy) {
            self.view_month -= 1;
            if self.view_month < 1 {
                self.view_month = 12;
                self.view_year -= 1;
            }
            self.render();
            return;
        } else if Self::in_rect(Self::next_btn_rect(), fx, fy) {
            self.view_month += 1;
            if self.view_month > 12 {
                self.view_month = 1;
                self.view_year += 1;
            }
            self.render();
            return;
        } else if Self::in_rect(Self::today_btn_rect(), fx, fy) {
            let st: SYSTEMTIME = unsafe { GetLocalTime() };
            self.view_year = st.wYear as i32;
            self.view_month = st.wMonth as i32;
            self.sel_year = st.wYear as i32;
            self.sel_month = st.wMonth as i32;
            self.sel_day = st.wDay as i32;
            self.render();
            return;
        }

        // Inline editor mode click handling
        if self.editing {
            if Self::in_rect(Self::edit_time_rect(), fx, fy) {
                self.edit_field = 1;
                self.render();
                return;
            }
            if Self::in_rect(Self::edit_title_rect(), fx, fy) {
                self.edit_field = 0;
                self.render();
                return;
            }
            if Self::in_rect(Self::edit_save_rect(), fx, fy) {
                self.save_edited_event();
                return;
            }
            if (self.edit_id.is_some() || self.edit_google_id.is_some())
                && Self::in_rect(Self::edit_delete_rect(), fx, fy)
            {
                self.delete_edited_event();
                return;
            }
            if Self::in_rect(Self::edit_cancel_rect(), fx, fy) {
                self.editing = false;
                self.render();
                return;
            }
            return;
        }

        // Click on an existing local event row inside the Agenda box to edit/delete it
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let agenda_top = oy + 306.0;
        if fx >= ox + 16.0 && fx <= ox + CAL_W as f32 - 16.0 && fy >= agenda_top + 6.0 && fy <= oy + CAL_H as f32 - 46.0 {
            let idx = ((fy - (agenda_top + 8.0)) / 24.0) as usize;
            let day_events = self.all_events_for_day(self.sel_year, self.sel_month, self.sel_day);
            if let Some(ev) = day_events.get(idx) {
                if ev.local_id.is_some() || ev.google_id.is_some() {
                    self.start_edit_event(ev);
                    return;
                }
            }
        }

        // Footer buttons (+ Evento opens inline editor directly inside the notch calendar!)
        if Self::in_rect(Self::gcal_add_btn_rect(), fx, fy) {
            self.start_new_event();
            return;
        }
        if Self::in_rect(Self::gcal_open_btn_rect(), fx, fy) {
            match self.api_status {
                GCalApiStatus::NeedsLogin => unsafe {
                    let _ = PostMessageW(
                        self.owner_hwnd,
                        WM_TOP_ISLAND_CMD,
                        WPARAM(TOP_CMD_GCAL_OAUTH_LOGIN),
                        LPARAM(0),
                    );
                },
                GCalApiStatus::Authorizing => {}
                GCalApiStatus::Connected => {
                    launch_app("https://calendar.google.com", "");
                    self.hide();
                }
                GCalApiStatus::NoCredentials => {
                    if self.gcal_linked {
                        launch_app("https://calendar.google.com", "");
                        self.hide();
                    } else {
                        unsafe {
                            let _ = PostMessageW(
                                self.owner_hwnd,
                                WM_TOP_ISLAND_CMD,
                                WPARAM(TOP_CMD_GCAL_LINK),
                                LPARAM(0),
                            );
                        }
                    }
                }
            }
            return;
        }
        if Self::in_rect(Self::gcal_refresh_btn_rect(), fx, fy) {
            unsafe {
                let _ = PostMessageW(
                    self.owner_hwnd,
                    WM_TOP_ISLAND_CMD,
                    WPARAM(TOP_CMD_GCAL_REFRESH),
                    LPARAM(0),
                );
            }
            return;
        }

        // Day cell click to inspect events on that day
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let grid_l = ox + 16.0;
        let cell_w = (CAL_W as f32 - 32.0) / 7.0;
        let grid_top = oy + 82.0;
        let cell_h = 36.0;
        if fx >= grid_l && fx < grid_l + cell_w * 7.0 && fy >= grid_top && fy < grid_top + cell_h * 6.0 {
            let col = ((fx - grid_l) / cell_w) as i32;
            let row = ((fy - grid_top) / cell_h) as i32;
            let cell = row * 7 + col;
            let first_wd = weekday_monday_first(self.view_year, self.view_month, 1);
            let days_cur = days_in_month(self.view_year, self.view_month);
            if cell >= first_wd && cell < first_wd + days_cur {
                self.sel_year = self.view_year;
                self.sel_month = self.view_month;
                self.sel_day = cell - first_wd + 1;
                self.render();
            }
        }
    }

    fn render(&mut self) {
        let win_w = CAL_W + SHADOW_PAD * 2;
        let win_h = CAL_H + SHADOW_PAD * 2;
        if self.surface.is_none() {
            self.surface = LayeredSurface::new(win_w, win_h).ok();
        }
        if let Some(surf) = self.surface.as_mut() {
            surf.clear_transparent();
            if surf.bind(&self.rt).is_err() {
                return;
            }
        } else {
            return;
        }

        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = CAL_W as f32;
        let ph = CAL_H as f32;
        let radius = 20.0;

        let st: SYSTEMTIME = unsafe { GetLocalTime() };
        let today_y = st.wYear as i32;
        let today_m = st.wMonth as i32;
        let today_d = st.wDay as i32;

        let (ar, ag, ab) = self.accent.rgb();
        let accent_is_light = (0.299 * ar + 0.587 * ag + 0.114 * ab) > 0.62;
        let (c_top, c_mid, c_bot, b_top, b_bot, _, is_horiz) = self
            .bg_style
            .resolved_gradient(self.bg_style_end, self.bg_opacity.max(0.86));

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
            for (spread, y_off, alpha) in [(6.0, 5.0, 0.16), (2.5, 2.5, 0.26)] {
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

            // 2. Background gradient matching Top Island style
            let bg_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: c_top[0],
                        g: c_top[1],
                        b: c_top[2],
                        a: (c_top[3] + 0.08).min(0.97),
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 0.55,
                    color: D2D1_COLOR_F {
                        r: c_mid[0],
                        g: c_mid[1],
                        b: c_mid[2],
                        a: (c_mid[3] + 0.08).min(0.97),
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: c_bot[0],
                        g: c_bot[1],
                        b: c_bot[2],
                        a: (c_bot[3] + 0.08).min(0.98),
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
                    rt.DrawRoundedRectangle(&panel_rr, &bb, 1.1, None);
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
                    r: 0.65,
                    g: 0.70,
                    b: 0.78,
                    a: 0.85,
                },
                None,
            );
            let dim_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.55,
                    g: 0.60,
                    b: 0.68,
                    a: 0.40,
                },
                None,
            );
            let btn_bg = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.11,
                },
                None,
            );
            let accent_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: ar,
                    g: ag,
                    b: ab,
                    a: 0.96,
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

            // 4. Month & Year Header + ‹ | Oggi | › buttons
            let month_name = match self.view_month {
                1 => "Gennaio",
                2 => "Febbraio",
                3 => "Marzo",
                4 => "Aprile",
                5 => "Maggio",
                6 => "Giugno",
                7 => "Luglio",
                8 => "Agosto",
                9 => "Settembre",
                10 => "Ottobre",
                11 => "Novembre",
                _ => "Dicembre",
            };
            let header_str = format!("{} {}", month_name, self.view_year);
            if let Ok(wb) = &white_b {
                let hw: Vec<u16> = OsStr::new(&header_str).encode_wide().collect();
                rt.DrawText(
                    &hw,
                    &self.title_fmt,
                    &D2D_RECT_F {
                        left: ox + 18.0,
                        top: oy + 14.0,
                        right: ox + pw - 122.0,
                        bottom: oy + 44.0,
                    },
                    wb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            for (r, lbl) in [
                (Self::prev_btn_rect(), "‹"),
                (Self::today_btn_rect(), "Oggi"),
                (Self::next_btn_rect(), "›"),
            ] {
                if let Ok(bb) = &btn_bg {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: r,
                            radiusX: 11.0,
                            radiusY: 11.0,
                        },
                        bb,
                    );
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

            // 5. Weekday header (Mon..Sun)
            let grid_l = ox + 16.0;
            let cell_w = (pw - 32.0) / 7.0;
            let dow_top = oy + 54.0;
            for (i, d) in ["L", "M", "M", "G", "V", "S", "D"].iter().enumerate() {
                if let Ok(mb) = &muted_b {
                    let dw: Vec<u16> = OsStr::new(d).encode_wide().collect();
                    let x = grid_l + (i as f32) * cell_w;
                    rt.DrawText(
                        &dw,
                        &self.dow_fmt,
                        &D2D_RECT_F {
                            left: x,
                            top: dow_top,
                            right: x + cell_w,
                            bottom: dow_top + 22.0,
                        },
                        mb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            // 6. 6x7 Days Grid (Monday-first)
            let first_wd = weekday_monday_first(self.view_year, self.view_month, 1);
            let days_cur = days_in_month(self.view_year, self.view_month);
            let (prev_y, prev_m) = if self.view_month == 1 {
                (self.view_year - 1, 12)
            } else {
                (self.view_year, self.view_month - 1)
            };
            let days_prev = days_in_month(prev_y, prev_m);

            let grid_top = oy + 82.0;
            let cell_h = 36.0;

            for cell in 0..42 {
                let row = cell / 7;
                let col = cell % 7;
                let x = grid_l + (col as f32) * cell_w;
                let y = grid_top + (row as f32) * cell_h;

                let (day_num, in_month) = if cell < first_wd {
                    (days_prev - first_wd + cell + 1, false)
                } else if cell < first_wd + days_cur {
                    (cell - first_wd + 1, true)
                } else {
                    (cell - first_wd - days_cur + 1, false)
                };

                let is_today = in_month
                    && self.view_year == today_y
                    && self.view_month == today_m
                    && day_num == today_d;
                let is_selected = in_month
                    && self.view_year == self.sel_year
                    && self.view_month == self.sel_month
                    && day_num == self.sel_day;
                let has_event = in_month && self.has_any_event(self.view_year, self.view_month, day_num);

                if is_today {
                    if let Ok(ab) = &accent_b {
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F {
                                    x: x + cell_w * 0.5,
                                    y: y + cell_h * 0.5,
                                },
                                radiusX: 15.0,
                                radiusY: 15.0,
                            },
                            ab,
                        );
                    }
                } else if is_selected {
                    if let Ok(ab) = &accent_b {
                        rt.DrawEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F {
                                    x: x + cell_w * 0.5,
                                    y: y + cell_h * 0.5,
                                },
                                radiusX: 14.5,
                                radiusY: 14.5,
                            },
                            ab,
                            1.5,
                            None,
                        );
                    }
                }

                let text_b = if is_today {
                    if accent_is_light { &dark_b } else { &white_b }
                } else if in_month {
                    &white_b
                } else {
                    &dim_b
                };

                if let Ok(tb) = text_b {
                    let s = format!("{}", day_num);
                    let sw: Vec<u16> = OsStr::new(&s).encode_wide().collect();
                    rt.DrawText(
                        &sw,
                        &self.day_fmt,
                        &D2D_RECT_F {
                            left: x,
                            top: y,
                            right: x + cell_w,
                            bottom: y + cell_h,
                        },
                        tb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                // Accent dot beneath days that have Google Calendar events
                if has_event {
                    let dot_b = if is_today {
                        if accent_is_light { &dark_b } else { &white_b }
                    } else {
                        &accent_b
                    };
                    if let Ok(db) = dot_b {
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F {
                                    x: x + cell_w * 0.5,
                                    y: y + cell_h - 4.0,
                                },
                                radiusX: 2.2,
                                radiusY: 2.2,
                            },
                            db,
                        );
                    }
                }
            }

            // 7. Google Calendar Agenda for the selected day
            let agenda_top = oy + 306.0;
            if let Ok(bb) = &btn_bg {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: ox + 16.0,
                            top: agenda_top,
                            right: ox + pw - 16.0,
                            bottom: oy + ph - 46.0,
                        },
                        radiusX: 12.0,
                        radiusY: 12.0,
                    },
                    bb,
                );
            }

            let day_events = self.all_events_for_day(self.sel_year, self.sel_month, self.sel_day);

            if self.editing {
                // Inline event editor (create / edit directly inside the notch!)
                if let Ok(mb) = &muted_b {
                    let hdr = if self.edit_id.is_some() || self.edit_google_id.is_some() {
                        format!("Modifica evento · {}/{} (Tab cambia campo)", self.sel_day, self.sel_month)
                    } else if self.api_status == GCalApiStatus::Connected {
                        format!("Nuovo su Google · {}/{} (Tab cambia campo)", self.sel_day, self.sel_month)
                    } else {
                        format!("Nuovo evento · {}/{} (Tab cambia campo)", self.sel_day, self.sel_month)
                    };
                    let hw: Vec<u16> = OsStr::new(&hdr).encode_wide().collect();
                    rt.DrawText(
                        &hw,
                        &self.ev_fmt,
                        &D2D_RECT_F {
                            left: ox + 24.0,
                            top: agenda_top + 4.0,
                            right: ox + pw - 22.0,
                            bottom: agenda_top + 24.0,
                        },
                        mb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                // Time field + Title field
                for (idx, r, val, placeholder) in [
                    (1usize, Self::edit_time_rect(), self.edit_time.as_str(), "Ora"),
                    (0usize, Self::edit_title_rect(), self.edit_title.as_str(), "Titolo evento…"),
                ] {
                    let active = self.edit_field == idx;
                    if let Ok(bb) = &btn_bg {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: r, radiusX: 8.0, radiusY: 8.0 },
                            bb,
                        );
                    }
                    if active {
                        if let Ok(ab) = &accent_b {
                            rt.DrawRoundedRectangle(
                                &D2D1_ROUNDED_RECT { rect: r, radiusX: 8.0, radiusY: 8.0 },
                                ab,
                                1.4,
                                None,
                            );
                        }
                    }
                    let disp = if val.is_empty() {
                        if active { "|".to_string() } else { placeholder.to_string() }
                    } else if active {
                        format!("{}|", val)
                    } else {
                        val.to_string()
                    };
                    let br = if val.is_empty() && !active { &muted_b } else { &white_b };
                    if let Ok(b) = br {
                        let dw: Vec<u16> = OsStr::new(&disp).encode_wide().collect();
                        rt.DrawText(
                            &dw,
                            &self.ev_fmt,
                            &D2D_RECT_F {
                                left: r.left + 8.0,
                                top: r.top,
                                right: r.right - 6.0,
                                bottom: r.bottom,
                            },
                            b,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
            } else if day_events.is_empty() {
                if let Ok(mb) = &muted_b {
                    let msg = format!(
                        "Nessun evento per il {}/{} · Clicca + Evento",
                        self.sel_day, self.sel_month
                    );
                    let mw: Vec<u16> = OsStr::new(&msg).encode_wide().collect();
                    rt.DrawText(
                        &mw,
                        &self.ev_fmt,
                        &D2D_RECT_F {
                            left: ox + 26.0,
                            top: agenda_top + 6.0,
                            right: ox + pw - 26.0,
                            bottom: oy + ph - 52.0,
                        },
                        mb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            } else {
                for (i, ev) in day_events.iter().take(3).enumerate() {
                    let ey = agenda_top + 8.0 + (i as f32) * 24.0;
                    if let Ok(ab) = &accent_b {
                        let tw: Vec<u16> = OsStr::new(&ev.start_time).encode_wide().collect();
                        rt.DrawText(
                            &tw,
                            &self.ev_fmt,
                            &D2D_RECT_F {
                                left: ox + 24.0,
                                top: ey,
                                right: ox + 104.0,
                                bottom: ey + 22.0,
                            },
                            ab,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    if let Ok(wb) = &white_b {
                        let suffix = if ev.local_id.is_some() || ev.google_id.is_some() {
                            "  ✎"
                        } else {
                            ""
                        };
                        let label = format!("{}{}", ev.title, suffix);
                        let ew: Vec<u16> = OsStr::new(&label).encode_wide().collect();
                        rt.DrawText(
                            &ew,
                            &self.ev_fmt,
                            &D2D_RECT_F {
                                left: ox + 106.0,
                                top: ey,
                                right: ox + pw - 24.0,
                                bottom: ey + 22.0,
                            },
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
            }

            // 8. Footer action pills
            if self.editing {
                let sr = Self::edit_save_rect();
                if let Ok(ab) = &accent_b {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: sr, radiusX: 11.0, radiusY: 11.0 },
                        ab,
                    );
                }
                let stb = if accent_is_light { &dark_b } else { &white_b };
                if let Ok(b) = stb {
                    let lw: Vec<u16> = OsStr::new("Salva").encode_wide().collect();
                    rt.DrawText(&lw, &self.btn_fmt, &sr, b, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                }
                if self.edit_id.is_some() || self.edit_google_id.is_some() {
                    let dr = Self::edit_delete_rect();
                    if let Ok(bb) = &btn_bg {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: dr, radiusX: 11.0, radiusY: 11.0 },
                            bb,
                        );
                    }
                    if let Ok(wb) = &white_b {
                        let lw: Vec<u16> = OsStr::new("Elimina").encode_wide().collect();
                        rt.DrawText(&lw, &self.btn_fmt, &dr, wb, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    }
                }
                let cr = Self::edit_cancel_rect();
                if let Ok(bb) = &btn_bg {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: cr, radiusX: 11.0, radiusY: 11.0 },
                        bb,
                    );
                }
                if let Ok(wb) = &white_b {
                    let lw: Vec<u16> = OsStr::new("Annulla").encode_wide().collect();
                    rt.DrawText(&lw, &self.btn_fmt, &cr, wb, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                }
            } else {
                // Accent `+ Evento` pill (creates event inline inside the calendar!)
                let add_r = Self::gcal_add_btn_rect();
                if let Ok(ab) = &accent_b {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: add_r, radiusX: 11.0, radiusY: 11.0 },
                        ab,
                    );
                }
                let add_tb = if accent_is_light { &dark_b } else { &white_b };
                if let Ok(b) = add_tb {
                    let lw: Vec<u16> = OsStr::new("+ Evento").encode_wide().collect();
                    rt.DrawText(
                        &lw,
                        &self.btn_fmt,
                        &add_r,
                        b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                let mid_lbl = match self.api_status {
                    GCalApiStatus::Connected => "Google API ✓",
                    GCalApiStatus::NeedsLogin => "Accedi Google API",
                    GCalApiStatus::Authorizing => "Accesso…",
                    GCalApiStatus::NoCredentials => {
                        if self.gcal_linked {
                            "Google Calendar"
                        } else {
                            "Collega Google"
                        }
                    }
                };
                for (r, lbl) in [
                    (Self::gcal_open_btn_rect(), mid_lbl),
                    (Self::gcal_refresh_btn_rect(), "↻"),
                ] {
                    if let Ok(bb) = &btn_bg {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: r, radiusX: 11.0, radiusY: 11.0 },
                            bb,
                        );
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

        if let Some(surf) = &self.surface {
            surf.present(self.hwnd, self.pos_x, self.pos_y);
        }
    }
}

fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

fn days_in_month(y: i32, m: i32) -> i32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(y) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Returns 0 for Monday .. 6 for Sunday (Sakamoto's algorithm).
fn weekday_monday_first(y: i32, m: i32, d: i32) -> i32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    let sun0 = (y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + d) % 7;
    (sun0 + 6) % 7
}

unsafe extern "system" fn cal_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut CalendarWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cal = &mut *ptr;

    match msg {
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                cal.hide();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            cal.on_left_up(x, y);
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam.0 as u32) {
                cal.on_char(ch);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u32 == 0x1B && cal.editing {
                cal.editing = false;
                cal.render();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
