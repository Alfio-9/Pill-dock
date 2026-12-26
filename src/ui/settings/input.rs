use super::*;

impl SettingsWindow {
    pub(super) fn on_mouse_wheel(&mut self, delta: i16) {
        let max_s = self.max_scroll();
        if max_s <= 0.0 {
            return;
        }
        let step = (delta as f32 / 120.0) * 52.0;
        let next = (self.scroll_y - step).clamp(0.0, max_s);
        if (next - self.scroll_y).abs() > 0.5 {
            self.scroll_y = next;
            self.render();
        }
    }

    pub(super) fn on_left_down(&mut self, x: i32, y: i32) {
        let fx = x as f32;
        let fy = y as f32;

        // Close button
        if Self::in_rect(Self::close_btn_rect(), fx, fy) {
            self.close();
            return;
        }

        // 5 Tabs: Dock | Pillola | Radiale | Effetti | Sistema
        for (i, tab) in [
            (0, SettingsTab::Dock),
            (1, SettingsTab::Pillola),
            (2, SettingsTab::Start),
            (3, SettingsTab::Radiale),
            (4, SettingsTab::Effetti),
            (5, SettingsTab::Sistema),
        ] {
            if Self::in_rect(Self::tab_rect(i), fx, fy) {
                self.tab = tab;
                self.scroll_y = 0.0;
                self.render();
                return;
            }
        }

        // Footer buttons on Sistema tab (fixed outside scroll)
        if self.tab == SettingsTab::Sistema {
            if Self::in_rect(Self::reset_btn_rect(), fx, fy) {
                self.config.appearance = AppearanceConfig::default();
                self.config.behavior = BehaviorConfig::default();
                self.config.top_island = TopIslandConfig::default();
                self.config.radial_menu = RadialMenuConfig::default();
                self.notify_owner(true);
                self.render();
                return;
            }
            if Self::in_rect(Self::json_btn_rect(), fx, fy) {
                let path = DockConfig::config_path();
                launch_app(&path.to_string_lossy(), "");
                return;
            }
        }

        // Header drag
        if fy >= SHADOW_PAD as f32 && fy <= SHADOW_PAD as f32 + 50.0 {
            let mut pt = POINT::default();
            let _ = unsafe { GetCursorPos(&mut pt) };
            self.dragging_window = true;
            self.drag_offset_x = pt.x - self.pos_x;
            self.drag_offset_y = pt.y - self.pos_y;
            unsafe {
                SetCapture(self.hwnd);
            }
            return;
        }

        // Content viewport hit-testing (translated by scroll_y)
        let vp_top = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let vp_bot = SHADOW_PAD as f32 + CONTENT_BOT_OFF;
        if fy < vp_top || fy > vp_bot {
            return;
        }
        let cy = fy + self.scroll_y;

        // Sliders on current tab
        for id in self.visible_sliders() {
            let tr = Self::slider_track_rect(id);
            if fx >= tr.left - 8.0
                && fx <= tr.right + 8.0
                && cy >= tr.top - 12.0
                && cy <= tr.bottom + 12.0
            {
                self.active_slider = Some(id);
                let frac = (fx - tr.left) / (tr.right - tr.left);
                self.apply_slider_frac(id, frac);
                unsafe {
                    SetCapture(self.hwnd);
                }
                return;
            }
        }

        let hit_toggle = |row_y_off: f32| {
            let tr = Self::toggle_rect_at(row_y_off);
            fx >= SHADOW_PAD as f32 + 24.0
                && fx <= tr.right + 8.0
                && cy >= tr.top - 10.0
                && cy <= tr.bottom + 10.0
        };

        match self.tab {
            SettingsTab::Dock => {
                // Dock gradient mode selector (y_off = 368: Tinta unita | Sinistra | Destra)
                for i in 0..3 {
                    if Self::in_rect(Self::seg_btn_rect(368.0, 3, i), fx, cy) {
                        match i {
                            0 => {
                                self.config.appearance.bg_style_end = None;
                                self.dock_bg_edit_right = false;
                            }
                            1 => {
                                if self.config.appearance.bg_style_end.is_none() {
                                    let def = if self.config.appearance.bg_style == BackgroundStyle::IceBlue {
                                        BackgroundStyle::Midnight
                                    } else {
                                        BackgroundStyle::IceBlue
                                    };
                                    self.config.appearance.bg_style_end = Some(def);
                                }
                                self.dock_bg_edit_right = false;
                            }
                            _ => {
                                if self.config.appearance.bg_style_end.is_none() {
                                    let def = if self.config.appearance.bg_style == BackgroundStyle::IceBlue {
                                        BackgroundStyle::Midnight
                                    } else {
                                        BackgroundStyle::IceBlue
                                    };
                                    self.config.appearance.bg_style_end = Some(def);
                                }
                                self.dock_bg_edit_right = true;
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Background styles (y_off = 412)
                for (i, &style) in BackgroundStyle::ALL.iter().enumerate() {
                    if Self::in_rect(Self::bg_style_rect(412.0, i), fx, cy) {
                        if self.config.appearance.bg_style_end.is_some() && self.dock_bg_edit_right {
                            self.config.appearance.bg_style_end = Some(style);
                        } else {
                            self.config.appearance.bg_style = style;
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Indicator styles (y_off = 588)
                for (i, ind) in [
                    (0, IndicatorStyle::Dot),
                    (1, IndicatorStyle::Bar),
                    (2, IndicatorStyle::Glow),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(588.0, 3, i), fx, cy) {
                        self.config.appearance.indicator_style = ind;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Auto-hide mode (y_off = 678)
                for (i, mode) in [
                    (0, AutoHideMode::AlwaysHide),
                    (1, AutoHideMode::Smart),
                    (2, AutoHideMode::AlwaysVisible),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(678.0, 3, i), fx, cy) {
                        self.config.behavior.auto_hide_mode = mode;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Click action on focused app (y_off = 814)
                for (i, act) in [
                    (0, DockClickAction::Minimize),
                    (1, DockClickAction::NewWindow),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(814.0, 2, i), fx, cy) {
                        self.config.behavior.click_action = act;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Animations toggles (886, 934, 982)
                for (i, row_y) in [(0, 886.0), (1, 934.0), (2, 982.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.appearance.bounce_enabled =
                                    !self.config.appearance.bounce_enabled
                            }
                            1 => {
                                self.config.appearance.cursor_glow_enabled =
                                    !self.config.appearance.cursor_glow_enabled
                            }
                            _ => {
                                self.config.appearance.hover_preview_enabled =
                                    !self.config.appearance.hover_preview_enabled
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
            }
            SettingsTab::Pillola => {
                // Enable top island toggle (y_off = 10)
                if hit_toggle(10.0) {
                    self.config.top_island.enabled = !self.config.top_island.enabled;
                    self.config.appearance.show_top_island = self.config.top_island.enabled;
                    self.notify_owner(true);
                    self.render();
                    return;
                }
                // Position (y_off = 86)
                for (i, pos) in [
                    (0, TopIslandPosition::Left),
                    (1, TopIslandPosition::Center),
                    (2, TopIslandPosition::Right),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(86.0, 3, i), fx, cy) {
                        self.config.top_island.position = pos;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Visibility mode (y_off = 176)
                for (i, mode) in [
                    (0, TopIslandMode::CompactClock),
                    (1, TopIslandMode::AlwaysFull),
                    (2, TopIslandMode::FullAutoHide),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(176.0, 3, i), fx, cy) {
                        self.config.top_island.mode = mode;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Clock format (y_off = 266)
                for (i, fmt) in [
                    (0, ClockFormat::Full24h),
                    (1, ClockFormat::Full12h),
                    (2, ClockFormat::TimeOnly24h),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(266.0, 3, i), fx, cy) {
                        self.config.top_island.clock_format = fmt;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Show seconds toggle (y_off = 312)
                if hit_toggle(312.0) {
                    self.config.top_island.show_seconds = !self.config.top_island.show_seconds;
                    self.notify_owner(true);
                    self.render();
                    return;
                }
                // Visible elements toggles (384..720, 48px step)
                for (i, row_y) in [
                    (0, 384.0),
                    (1, 432.0),
                    (2, 480.0),
                    (3, 528.0),
                    (4, 576.0),
                    (5, 624.0),
                    (6, 672.0),
                    (7, 720.0),
                ] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.top_island.show_battery =
                                    !self.config.top_island.show_battery
                            }
                            1 => {
                                self.config.top_island.show_battery_pct =
                                    !self.config.top_island.show_battery_pct
                            }
                            2 => {
                                self.config.top_island.show_volume =
                                    !self.config.top_island.show_volume
                            }
                            3 => {
                                self.config.top_island.show_tray_btn =
                                    !self.config.top_island.show_tray_btn
                            }
                            4 => {
                                self.config.top_island.show_sys_monitor =
                                    !self.config.top_island.show_sys_monitor
                            }
                            5 => {
                                self.config.top_island.show_weather =
                                    !self.config.top_island.show_weather
                            }
                            6 => {
                                self.config.top_island.show_collapse_btn =
                                    !self.config.top_island.show_collapse_btn
                            }
                            _ => {
                                self.config.top_island.show_timer_btn =
                                    !self.config.top_island.show_timer_btn
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Background apps expand style (y_off = 794)
                for (i, st) in [
                    (0, TrayExpandStyle::Horizontal),
                    (1, TrayExpandStyle::Vertical),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(794.0, 2, i), fx, cy) {
                        self.config.top_island.tray_expand_style = st;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Background apps position (y_off = 840)
                for (i, tp) in [(0, TrayPosition::Left), (1, TrayPosition::Right)] {
                    if Self::in_rect(Self::seg_btn_rect(840.0, 2, i), fx, cy) {
                        self.config.top_island.tray_position = tp;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Top Island gradient mode selector (y_off = 1050: Tinta unita | Sinistra | Destra)
                for i in 0..3 {
                    if Self::in_rect(Self::seg_btn_rect(1050.0, 3, i), fx, cy) {
                        match i {
                            0 => {
                                self.config.top_island.bg_style_end = None;
                                self.top_bg_edit_right = false;
                            }
                            1 => {
                                if self.config.top_island.bg_style_end.is_none() {
                                    let def = if self.config.top_island.bg_style == BackgroundStyle::IceBlue {
                                        BackgroundStyle::Midnight
                                    } else {
                                        BackgroundStyle::IceBlue
                                    };
                                    self.config.top_island.bg_style_end = Some(def);
                                }
                                self.top_bg_edit_right = false;
                            }
                            _ => {
                                if self.config.top_island.bg_style_end.is_none() {
                                    let def = if self.config.top_island.bg_style == BackgroundStyle::IceBlue {
                                        BackgroundStyle::Midnight
                                    } else {
                                        BackgroundStyle::IceBlue
                                    };
                                    self.config.top_island.bg_style_end = Some(def);
                                }
                                self.top_bg_edit_right = true;
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Top Island Background styles (y_off = 1094)
                for (i, &style) in BackgroundStyle::ALL.iter().enumerate() {
                    if Self::in_rect(Self::bg_style_rect(1094.0, i), fx, cy) {
                        if self.config.top_island.bg_style_end.is_some() && self.top_bg_edit_right {
                            self.config.top_island.bg_style_end = Some(style);
                        } else {
                            self.config.top_island.bg_style = style;
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Windows Notifications toggles (1268, 1316, 1364)
                for (i, row_y) in [(0, 1268.0), (1, 1316.0), (2, 1364.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.top_island.show_win_notifications =
                                    !self.config.top_island.show_win_notifications
                            }
                            1 => {
                                self.config.top_island.notif_show_body =
                                    !self.config.top_island.notif_show_body
                            }
                            _ => {
                                self.config.top_island.notif_hide_native_toast =
                                    !self.config.top_island.notif_hide_native_toast
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Test notification button (1476)
                if Self::in_rect(Self::seg_btn_rect(1476.0, 1, 0), fx, cy) {
                    unsafe {
                        let _ = PostMessageW(
                            self.owner_hwnd,
                            WM_SETTINGS_TEST_NOTIF,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    return;
                }
                // Live Lyrics toggles (1564, 1612)
                for (i, row_y) in [(0, 1564.0), (1, 1612.0)] {
                    if hit_toggle(row_y) {
                        if i == 0 {
                            self.config.top_island.show_live_lyrics =
                                !self.config.top_island.show_live_lyrics;
                        } else {
                            self.config.appearance.music_card_lyrics =
                                !self.config.appearance.music_card_lyrics;
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Notch Style selector (1712): Classic | PixelPerch
                for (i, style) in [NotchStyle::Classic, NotchStyle::PixelPerch]
                    .into_iter()
                    .enumerate()
                {
                    if Self::in_rect(Self::seg_btn_rect(1712.0, 2, i), fx, cy) {
                        self.config.top_island.notch_style = style;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // PixelPerch header info layout (1832): Standard | Centrato | Invertito
                for (i, hl) in [
                    PerchHeaderLayout::Standard,
                    PerchHeaderLayout::Centered,
                    PerchHeaderLayout::Reversed,
                ]
                .into_iter()
                .enumerate()
                {
                    if Self::in_rect(Self::seg_btn_rect(1832.0, 3, i), fx, cy) {
                        self.config.top_island.perch_header_layout = hl;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // PixelPerch quick action bar toggle (1880)
                if hit_toggle(1880.0) {
                    self.config.top_island.perch_show_quick_bar =
                        !self.config.top_island.perch_show_quick_bar;
                    self.notify_owner(true);
                    self.render();
                    return;
                }
            }
            SettingsTab::Start => {
                // Main Start toggles (14, 62, 110)
                for (i, row_y) in [(0, 14.0), (1, 62.0), (2, 110.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.start_menu.show_dock_button =
                                    !self.config.start_menu.show_dock_button
                            }
                            1 => {
                                self.config.start_menu.use_custom_start =
                                    !self.config.start_menu.use_custom_start
                            }
                            _ => {
                                self.config.start_menu.intercept_win_key =
                                    !self.config.start_menu.intercept_win_key
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Start gradient mode selector (392: Tinta unita | Sinistra | Destra)
                for i in 0..3 {
                    if Self::in_rect(Self::seg_btn_rect(392.0, 3, i), fx, cy) {
                        match i {
                            0 => {
                                self.config.start_menu.bg_style_end = None;
                                self.start_bg_edit_right = false;
                            }
                            1 => {
                                if self.config.start_menu.bg_style_end.is_none() {
                                    let def = if self.config.start_menu.bg_style
                                        == BackgroundStyle::IceBlue
                                    {
                                        BackgroundStyle::Midnight
                                    } else {
                                        BackgroundStyle::IceBlue
                                    };
                                    self.config.start_menu.bg_style_end = Some(def);
                                }
                                self.start_bg_edit_right = false;
                            }
                            _ => {
                                if self.config.start_menu.bg_style_end.is_none() {
                                    let def = if self.config.start_menu.bg_style
                                        == BackgroundStyle::IceBlue
                                    {
                                        BackgroundStyle::Midnight
                                    } else {
                                        BackgroundStyle::IceBlue
                                    };
                                    self.config.start_menu.bg_style_end = Some(def);
                                }
                                self.start_bg_edit_right = true;
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Start Background styles (436)
                for (i, &style) in BackgroundStyle::ALL.iter().enumerate() {
                    if Self::in_rect(Self::bg_style_rect(436.0, i), fx, cy) {
                        if self.config.start_menu.bg_style_end.is_some() && self.start_bg_edit_right
                        {
                            self.config.start_menu.bg_style_end = Some(style);
                        } else {
                            self.config.start_menu.bg_style = style;
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Pinned columns (614: 4 | 5 | 6)
                for (i, cols) in [(0, 4usize), (1, 5), (2, 6)] {
                    if Self::in_rect(Self::seg_btn_rect(614.0, 3, i), fx, cy) {
                        self.config.start_menu.pinned_cols = cols;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Layout toggles (664, 712, 760, 808)
                for (i, row_y) in [(0, 664.0), (1, 712.0), (2, 760.0), (3, 808.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.start_menu.show_search =
                                    !self.config.start_menu.show_search
                            }
                            1 => {
                                self.config.start_menu.show_pinned =
                                    !self.config.start_menu.show_pinned
                            }
                            2 => {
                                self.config.start_menu.show_all_apps =
                                    !self.config.start_menu.show_all_apps
                            }
                            _ => {
                                self.config.start_menu.show_footer =
                                    !self.config.start_menu.show_footer
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
            }
            SettingsTab::Radiale => {
                if hit_toggle(12.0) {
                    self.config.radial_menu.enabled = !self.config.radial_menu.enabled;
                    self.config.appearance.radial_menu_enabled = self.config.radial_menu.enabled;
                    self.notify_owner(true);
                    self.render();
                    return;
                }
                for i in 0..6 {
                    if Self::in_rect(Self::radial_prev_rect(i), fx, cy) {
                        self.config.radial_menu.slices[i].step_builtin(-1);
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                    if Self::in_rect(Self::radial_next_rect(i), fx, cy) {
                        self.config.radial_menu.slices[i].step_builtin(1);
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                    if Self::in_rect(Self::radial_browse_rect(i), fx, cy) {
                        if let Some(path) = pick_file_dialog(self.hwnd) {
                            self.config.radial_menu.slices[i].set_custom(path);
                            self.notify_owner(true);
                            self.render();
                        }
                        return;
                    }
                }
                if Self::in_rect(Self::radial_reset_rect(), fx, cy) {
                    self.config.radial_menu = RadialMenuConfig::default();
                    self.config.appearance.radial_menu_enabled = true;
                    self.notify_owner(true);
                    self.render();
                    return;
                }
            }
            SettingsTab::Effetti => {
                // 1-Click Theme Presets (y_off = 40)
                for (i, &preset) in ThemePreset::ALL.iter().enumerate() {
                    if Self::in_rect(Self::seg_btn_rect(40.0, 4, i), fx, cy) {
                        preset.apply(&mut self.config);
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Music module enable toggle (y_off = 126)
                if hit_toggle(126.0) {
                    self.config.appearance.show_music_pill =
                        !self.config.appearance.show_music_pill;
                    self.notify_owner(true);
                    self.render();
                    return;
                }
                // Music position (y_off = 198)
                for (i, pos) in [
                    (0, MusicPosition::DockLeft),
                    (1, MusicPosition::DockRight),
                    (2, MusicPosition::Floating),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(198.0, 3, i), fx, cy) {
                        self.config.music_card.position = pos;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Floating card corner snap presets (y_off = 244)
                for (i, corner) in [
                    (0, MusicCardCorner::TopLeft),
                    (1, MusicCardCorner::TopRight),
                    (2, MusicCardCorner::BottomLeft),
                    (3, MusicCardCorner::BottomRight),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(244.0, 4, i), fx, cy) {
                        self.config.music_card.position = MusicPosition::Floating;
                        self.config.music_card.corner = corner;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Modules toggles (316, 364, 412, 460)
                for (i, row_y) in [(0, 316.0), (1, 364.0), (2, 412.0), (3, 460.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.appearance.show_osd = !self.config.appearance.show_osd;
                            }
                            1 => {
                                self.config.appearance.magnification_enabled =
                                    !self.config.appearance.magnification_enabled;
                            }
                            2 => {
                                self.config.appearance.audio_visualizer_enabled =
                                    !self.config.appearance.audio_visualizer_enabled;
                            }
                            _ => {
                                self.config.appearance.island_events_enabled =
                                    !self.config.appearance.island_events_enabled;
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Window Border toggles (716, 764)
                for (i, row_y) in [(0, 716.0), (1, 764.0)] {
                    if hit_toggle(row_y) {
                        if i == 0 {
                            self.config.appearance.active_window_border =
                                !self.config.appearance.active_window_border;
                        } else {
                            self.config.appearance.border_aurora =
                                !self.config.appearance.border_aurora;
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Focus Dimmer toggle (968)
                if hit_toggle(968.0) {
                    self.config.appearance.focus_dimmer_enabled =
                        !self.config.appearance.focus_dimmer_enabled;
                    self.notify_owner(true);
                    self.render();
                    return;
                }
                // Accent swatches
                for (i, &color) in AccentColor::ALL.iter().enumerate() {
                    if Self::in_rect(Self::swatch_rect(i), fx, cy) {
                        self.config.appearance.accent_color = color;
                        self.config.appearance.wallpaper_accent_enabled = false;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Timer sound toggle (1272)
                if hit_toggle(1272.0) {
                    self.config.top_island.timer_sound = !self.config.top_island.timer_sound;
                    self.notify_owner(true);
                    self.render();
                    return;
                }
                // Timer presets (1346)
                for (i, presets) in [
                    (0, [5, 15, 25]),
                    (1, [10, 20, 45]),
                    (2, [15, 30, 60]),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(1346.0, 3, i), fx, cy) {
                        self.config.top_island.timer_presets = presets;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Sticky Note toggles (1444, 1492, 1540)
                for (i, row_y) in [(0, 1444.0), (1, 1492.0), (2, 1540.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => self.config.sticky_note.enabled = !self.config.sticky_note.enabled,
                            1 => {
                                self.config.sticky_note.always_on_top =
                                    !self.config.sticky_note.always_on_top
                            }
                            _ => self.config.sticky_note.locked = !self.config.sticky_note.locked,
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Wallpaper Dynamic Accent toggles (1854, 1902)
                for (i, row_y) in [(0, 1854.0), (1, 1902.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.appearance.wallpaper_accent_enabled =
                                    !self.config.appearance.wallpaper_accent_enabled
                            }
                            _ => {
                                self.config.appearance.wallpaper_accent_auto_refresh =
                                    !self.config.appearance.wallpaper_accent_auto_refresh
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Refresh wallpaper accent now button (2012)
                if Self::in_rect(Self::seg_btn_rect(2012.0, 1, 0), fx, cy) {
                    self.config.appearance.wallpaper_accent_enabled = true;
                    self.notify_owner(true);
                    unsafe {
                        let _ = PostMessageW(
                            self.owner_hwnd,
                            WM_SETTINGS_REFRESH_WALLPAPER,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    self.render();
                    return;
                }
                // Alt+Tab mode selector (2104: PillDock Glass | Windows nativo)
                for (i, use_glass) in [(0, true), (1, false)] {
                    if Self::in_rect(Self::seg_btn_rect(2104.0, 2, i), fx, cy) {
                        self.config.alt_tab.enabled = use_glass;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Alt+Tab Glass toggles (2148, 2196)
                for (i, row_y) in [(0, 2148.0), (1, 2196.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.alt_tab.live_previews =
                                    !self.config.alt_tab.live_previews
                            }
                            _ => {
                                self.config.alt_tab.show_close_btn =
                                    !self.config.alt_tab.show_close_btn
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Alt+Tab style selector (2272: Griglia | Panorama | Helix)
                for (i, st) in [
                    (0, AltTabStyle::Grid),
                    (1, AltTabStyle::Panorama),
                    (2, AltTabStyle::Helix),
                ] {
                    if Self::in_rect(Self::seg_btn_rect(2272.0, 3, i), fx, cy) {
                        self.config.alt_tab.style = st;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Alt+Tab grid columns (2336)
                for (i, cols) in [(0, 3usize), (1, 4), (2, 5)] {
                    if Self::in_rect(Self::seg_btn_rect(2336.0, 3, i), fx, cy) {
                        self.config.alt_tab.max_columns = cols;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
                // Alt+Tab background style (2526)
                for (i, &style) in BackgroundStyle::ALL.iter().enumerate() {
                    if Self::in_rect(Self::bg_style_rect(2526.0, i), fx, cy) {
                        self.config.alt_tab.bg_style = style;
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
            }
            SettingsTab::Sistema => {
                for (i, row_y) in [(0, 14.0), (1, 74.0), (2, 122.0)] {
                    if hit_toggle(row_y) {
                        match i {
                            0 => {
                                self.config.behavior.hide_native_taskbar =
                                    !self.config.behavior.hide_native_taskbar
                            }
                            1 => {
                                self.config.behavior.hide_on_fullscreen =
                                    !self.config.behavior.hide_on_fullscreen
                            }
                            _ => {
                                self.autostart = !self.autostart;
                                set_autostart_enabled(self.autostart);
                            }
                        }
                        self.notify_owner(true);
                        self.render();
                        return;
                    }
                }
            }
        }
    }

    pub(super) fn on_mouse_move(&mut self, x: i32, y: i32) {
        if self.dragging_window {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                self.pos_x = pt.x - self.drag_offset_x;
                self.pos_y = pt.y - self.drag_offset_y;
                if let Some(surf) = &self.surface {
                    surf.present(self.hwnd, self.pos_x, self.pos_y);
                }
            }
            return;
        }

        if let Some(id) = self.active_slider {
            let tr = Self::slider_track_rect(id);
            let frac = (x as f32 - tr.left) / (tr.right - tr.left);
            self.apply_slider_frac(id, frac);
            return;
        }

        let hc = Self::in_rect(Self::close_btn_rect(), x as f32, y as f32);
        if hc != self.hover_close {
            self.hover_close = hc;
            self.render();
        }
    }

    pub(super) fn on_left_up(&mut self) {
        if self.dragging_window {
            self.dragging_window = false;
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        if self.active_slider.is_some() {
            self.active_slider = None;
            unsafe {
                let _ = ReleaseCapture();
            }
            self.notify_owner(true);
        }
    }
}
