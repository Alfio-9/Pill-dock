use super::*;

impl DockApp {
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

    pub(super) fn on_mouse_move(&mut self, x: i32, y: i32) {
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
                self.sync_settings_window();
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

    pub(super) fn on_mouse_leave(&mut self) {
        self.tracking_mouse = false;
        self.mouse_x_in_pill = None;
        self.cursor_glow_x = None;
        self.hovered_start = false;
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

    pub(super) fn on_left_down(&mut self, x: i32, y: i32) {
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

    pub(super) fn on_left_up(&mut self, x: i32, y: i32) {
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

    pub(super) fn on_middle_click(&mut self, x: i32, y: i32) {
        self.last_interaction = Instant::now();
        if let Some(idx) = self.hit_test(x, y) {
            if let Some(item) = self.items.get(idx) {
                launch_app(&item.exe_path, &item.args);
            }
        }
    }

    pub(super) fn on_mouse_wheel(&mut self, delta: i16) {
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

    pub(super) fn on_drop_files(&mut self, hdrop: HDROP) {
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

    pub(super) fn on_right_click(&mut self, x: i32, y: i32) {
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

    pub(super) fn handle_tray_command(&mut self, cmd: usize) {
        match cmd {
            CMD_TRAY_SMART => {
                self.config.behavior.auto_hide_mode = AutoHideMode::Smart;
                let _ = self.config.save();
                self.update_auto_hide_state();
                self.sync_settings_window();
            }
            CMD_TRAY_ALWAYS_VISIBLE => {
                self.config.behavior.auto_hide_mode = AutoHideMode::AlwaysVisible;
                let _ = self.config.save();
                self.target_hidden = false;
                self.ensure_anim_timer();
                self.sync_settings_window();
            }
            CMD_TRAY_ALWAYS_HIDE => {
                self.config.behavior.auto_hide_mode = AutoHideMode::AlwaysHide;
                let _ = self.config.save();
                self.update_auto_hide_state();
                self.sync_settings_window();
            }
            CMD_TRAY_TOGGLE_NATIVE_TASKBAR => {
                let new_val = !self.config.behavior.hide_native_taskbar;
                self.config.behavior.hide_native_taskbar = new_val;
                self.taskbar_guard.set_hidden(new_val);
                let _ = self.config.save();
                self.sync_settings_window();
            }
            CMD_TRAY_TOGGLE_MAGNIFICATION => {
                let prev = self.config.clone();
                self.config.appearance.magnification_enabled =
                    !self.config.appearance.magnification_enabled;
                self.apply_live_config(&prev, true);
                self.sync_settings_window();
            }
            CMD_TRAY_TOGGLE_MUSIC => {
                let prev = self.config.clone();
                self.config.appearance.show_music_pill = !self.config.appearance.show_music_pill;
                self.apply_live_config(&prev, true);
                self.sync_settings_window();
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
                let prev = self.config.clone();
                self.config = DockConfig::load_or_create();
                self.bitmap_cache.clear();
                self.art_bitmap = None;
                self.refresh_items();
                self.apply_live_config(&prev, false);
                self.sync_settings_window();
            }
            CMD_TRAY_EXIT => unsafe {
                PostQuitMessage(0);
            },
            _ => {}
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
