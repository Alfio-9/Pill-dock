use super::*;

impl SettingsWindow {
    pub(super) fn on_mouse_wheel(&mut self, delta: i16) {
        let layout = self.compute_layout();
        let max_s = (layout.total_height - self.viewport_h()).max(0.0);
        if max_s <= 0.5 {
            return;
        }
        let step = (delta as f32 / 120.0) * 56.0;
        let next = (self.scroll_y - step).clamp(0.0, max_s);
        if (next - self.scroll_y).abs() > 0.5 {
            self.scroll_y = next;
            self.render();
        }
    }

    pub(super) fn on_set_cursor(&self) -> bool {
        let edges = if self.resizing_edges != 0 {
            self.resizing_edges
        } else {
            self.hover_resize_edges
        };
        let cursor_id = match edges {
            e if e == (RESIZE_L | RESIZE_T) || e == (RESIZE_R | RESIZE_B) => IDC_SIZENWSE,
            e if e == (RESIZE_R | RESIZE_T) || e == (RESIZE_L | RESIZE_B) => IDC_SIZENESW,
            e if (e & (RESIZE_L | RESIZE_R)) != 0 => IDC_SIZEWE,
            e if (e & (RESIZE_T | RESIZE_B)) != 0 => IDC_SIZENS,
            _ => IDC_ARROW,
        };
        unsafe {
            if let Ok(cur) = LoadCursorW(None, cursor_id) {
                SetCursor(cur);
                return true;
            }
        }
        false
    }

    pub(super) fn on_left_down(&mut self, x: i32, y: i32) {
        let fx = x as f32;
        let fy = y as f32;

        // 0. Edge / corner resize
        let edges = self.hit_resize_edges(fx, fy);
        if edges != 0 {
            let mut pt = POINT::default();
            let _ = unsafe { GetCursorPos(&mut pt) };
            self.resizing_edges = edges;
            self.resize_start_mouse = pt;
            self.resize_start_x = self.pos_x;
            self.resize_start_y = self.pos_y;
            self.resize_start_w = self.panel_w;
            self.resize_start_h = self.panel_h;
            unsafe {
                SetCapture(self.hwnd);
            }
            return;
        }

        // 1. Close button
        if Self::in_rect(self.close_btn_rect(), fx, fy) {
            self.close();
            return;
        }

        // 2. Sidebar navigation
        for (idx, &tab) in SettingsTab::ALL.iter().enumerate() {
            if Self::in_rect(Self::sidebar_tab_rect(idx), fx, fy) {
                if self.tab != tab {
                    self.tab = tab;
                    self.scroll_y = 0.0;
                    self.confirm_reset = false;
                    self.render();
                }
                return;
            }
        }

        let layout = self.compute_layout();

        // 3. Scrollbar drag
        if let Some(thumb) = self.scrollbar_thumb_rect(layout.total_height, self.scroll_y) {
            let expanded = D2D_RECT_F {
                left: thumb.left - 6.0,
                top: thumb.top,
                right: thumb.right + 4.0,
                bottom: thumb.bottom,
            };
            if Self::in_rect(expanded, fx, fy) {
                self.dragging_scrollbar = true;
                self.scrollbar_grab_offset = fy - thumb.top;
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.render();
                return;
            }
        }

        // 4. Header or sidebar empty area drag to move window
        let in_header = fy >= SHADOW_PAD as f32 && fy <= SHADOW_PAD as f32 + PAGE_HEADER_H;
        let in_sidebar = fx >= SHADOW_PAD as f32 && fx <= SHADOW_PAD as f32 + SIDEBAR_W;
        if in_header || in_sidebar {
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

        // 5. Viewport hit-testing
        let vp_top = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let vp_bot = SHADOW_PAD as f32 + self.content_bot_off();
        if fy < vp_top || fy > vp_bot {
            return;
        }
        let cy = fy + self.scroll_y;

        for region in &layout.hits {
            if !region.enabled || !Self::in_rect(region.rect, fx, cy) {
                continue;
            }
            match region.target {
                HitTarget::Slider(id) => {
                    self.confirm_reset = false;
                    self.active_slider = Some(id);
                    let track_l = region.rect.left + 8.0;
                    let track_r = region.rect.right - 8.0;
                    let frac = (fx - track_l) / (track_r - track_l).max(1.0);
                    self.apply_slider_frac(id, frac);
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    return;
                }
                HitTarget::Toggle(id) => {
                    self.apply_toggle(id);
                    return;
                }
                HitTarget::Segmented(id, idx) => {
                    self.apply_segmented(id, idx);
                    return;
                }
                HitTarget::BgMode(target, mode_idx) => {
                    self.apply_bg_mode(target, mode_idx);
                    return;
                }
                HitTarget::BgSwatch(target, idx) => {
                    self.apply_bg_swatch(target, idx);
                    return;
                }
                HitTarget::AccentSwatch(idx) => {
                    self.apply_accent(idx);
                    return;
                }
                HitTarget::RadialPrev(idx) => {
                    self.confirm_reset = false;
                    self.config.radial_menu.slices[idx].step_builtin(-1);
                    self.notify_owner(true);
                    self.render();
                    return;
                }
                HitTarget::RadialNext(idx) => {
                    self.confirm_reset = false;
                    self.config.radial_menu.slices[idx].step_builtin(1);
                    self.notify_owner(true);
                    self.render();
                    return;
                }
                HitTarget::RadialBrowse(idx) => {
                    self.confirm_reset = false;
                    if let Some(path) = pick_file_dialog(self.hwnd) {
                        self.config.radial_menu.slices[idx].set_custom(path);
                        self.notify_owner(true);
                        self.render();
                    }
                    return;
                }
                HitTarget::Action(id) => {
                    self.apply_action(id);
                    return;
                }
                HitTarget::CloseBtn | HitTarget::SidebarTab(_) | HitTarget::Scrollbar => {}
            }
        }

        // Clicking empty space cancels pending reset confirmation
        if self.confirm_reset {
            self.confirm_reset = false;
            self.render();
        }
    }

    pub(super) fn on_mouse_move(&mut self, x: i32, y: i32) {
        self.ensure_mouse_leave_tracking();

        if self.resizing_edges != 0 {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                let dx = pt.x - self.resize_start_mouse.x;
                let dy = pt.y - self.resize_start_mouse.y;

                let mut new_x = self.resize_start_x;
                let mut new_y = self.resize_start_y;
                let mut new_w = self.resize_start_w;
                let mut new_h = self.resize_start_h;

                if (self.resizing_edges & RESIZE_R) != 0 {
                    new_w = (self.resize_start_w + dx).clamp(MIN_PANEL_W, MAX_PANEL_W);
                } else if (self.resizing_edges & RESIZE_L) != 0 {
                    new_w = (self.resize_start_w - dx).clamp(MIN_PANEL_W, MAX_PANEL_W);
                    new_x = self.resize_start_x + (self.resize_start_w - new_w);
                }

                if (self.resizing_edges & RESIZE_B) != 0 {
                    new_h = (self.resize_start_h + dy).clamp(MIN_PANEL_H, MAX_PANEL_H);
                } else if (self.resizing_edges & RESIZE_T) != 0 {
                    new_h = (self.resize_start_h - dy).clamp(MIN_PANEL_H, MAX_PANEL_H);
                    new_y = self.resize_start_y + (self.resize_start_h - new_h);
                }

                if new_w != self.panel_w
                    || new_h != self.panel_h
                    || new_x != self.pos_x
                    || new_y != self.pos_y
                {
                    if new_w != self.panel_w || new_h != self.panel_h {
                        self.surface = None;
                    }
                    self.panel_w = new_w;
                    self.panel_h = new_h;
                    self.pos_x = new_x;
                    self.pos_y = new_y;
                    self.render();
                }
            }
            return;
        }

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

        if self.dragging_scrollbar {
            let layout = self.compute_layout();
            let max_s = (layout.total_height - self.viewport_h()).max(0.0);
            if let Some(thumb) = self.scrollbar_thumb_rect(layout.total_height, self.scroll_y) {
                let track = self.scrollbar_track_rect();
                let thumb_h = thumb.bottom - thumb.top;
                let travel = (track.bottom - track.top - thumb_h).max(1.0);
                let frac = ((y as f32 - self.scrollbar_grab_offset) - track.top) / travel;
                let next = (frac.clamp(0.0, 1.0)) * max_s;
                if (next - self.scroll_y).abs() > 0.5 {
                    self.scroll_y = next;
                    self.render();
                }
            }
            return;
        }

        if let Some(id) = self.active_slider {
            let layout = self.compute_layout();
            if let Some(region) = layout.hits.iter().find(|h| h.target == HitTarget::Slider(id)) {
                let track_l = region.rect.left + 8.0;
                let track_r = region.rect.right - 8.0;
                let frac = (x as f32 - track_l) / (track_r - track_l).max(1.0);
                self.apply_slider_frac(id, frac);
            }
            return;
        }

        let next_edges = self.hit_resize_edges(x as f32, y as f32);
        let next_hover = if next_edges != 0 {
            None
        } else {
            self.hit_test_hover(x as f32, y as f32)
        };
        let prev_cursor = self.cursor_local;
        self.cursor_local = Some((x as f32, y as f32));
        let scfg = crate::ui::chrome::global_surface_cfg();
        let specular_moved = scfg.mode == SurfaceMode::LiquidGlass
            && scfg.cursor_specular
            && prev_cursor
                .map(|(px, py)| (px - x as f32).abs() + (py - y as f32).abs() >= 4.0)
                .unwrap_or(true);
        if next_edges != self.hover_resize_edges || next_hover != self.hover_target || specular_moved
        {
            self.hover_resize_edges = next_edges;
            self.hover_target = next_hover;
            self.on_set_cursor();
            self.render();
        }
    }

    pub(super) fn on_mouse_leave(&mut self) {
        self.tracking_mouse = false;
        let had_cursor = self.cursor_local.take().is_some();
        if self.hover_target.is_some() || self.hover_resize_edges != 0 || had_cursor {
            self.hover_target = None;
            self.hover_resize_edges = 0;
            self.render();
        }
    }

    pub(super) fn on_left_up(&mut self) {
        if self.resizing_edges != 0 {
            self.resizing_edges = 0;
            unsafe {
                let _ = ReleaseCapture();
            }
            self.render();
        }
        if self.dragging_window {
            self.dragging_window = false;
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        if self.dragging_scrollbar {
            self.dragging_scrollbar = false;
            unsafe {
                let _ = ReleaseCapture();
            }
            self.render();
        }
        if self.active_slider.is_some() {
            self.active_slider = None;
            unsafe {
                let _ = ReleaseCapture();
            }
            self.notify_owner(true);
            self.render();
        }
    }

    fn hit_test_hover(&self, fx: f32, fy: f32) -> Option<HitTarget> {
        if Self::in_rect(self.close_btn_rect(), fx, fy) {
            return Some(HitTarget::CloseBtn);
        }
        for (idx, &tab) in SettingsTab::ALL.iter().enumerate() {
            if Self::in_rect(Self::sidebar_tab_rect(idx), fx, fy) {
                return Some(HitTarget::SidebarTab(tab));
            }
        }
        let layout = self.compute_layout();
        if let Some(thumb) = self.scrollbar_thumb_rect(layout.total_height, self.scroll_y) {
            let expanded = D2D_RECT_F {
                left: thumb.left - 6.0,
                top: thumb.top,
                right: thumb.right + 4.0,
                bottom: thumb.bottom,
            };
            if Self::in_rect(expanded, fx, fy) {
                return Some(HitTarget::Scrollbar);
            }
        }
        let vp_top = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let vp_bot = SHADOW_PAD as f32 + self.content_bot_off();
        if fy >= vp_top && fy <= vp_bot {
            let cy = fy + self.scroll_y;
            for region in &layout.hits {
                if region.enabled && Self::in_rect(region.rect, fx, cy) {
                    return Some(region.target);
                }
            }
        }
        None
    }
}
