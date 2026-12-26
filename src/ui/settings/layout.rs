use super::*;

impl SettingsWindow {
    pub(super) fn content_height(tab: SettingsTab) -> f32 {
        match tab {
            SettingsTab::Dock => 1056.0,
            SettingsTab::Pillola => 1958.0,
            SettingsTab::Start => 880.0,
            SettingsTab::Radiale => 520.0,
            SettingsTab::Effetti => 2700.0,
            SettingsTab::Sistema => 320.0,
        }
    }

    pub(super) fn max_scroll(&self) -> f32 {
        (Self::content_height(self.tab) - VIEWPORT_H).max(0.0)
    }

    pub(super) fn in_rect(r: D2D_RECT_F, fx: f32, fy: f32) -> bool {
        fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom
    }

    pub(super) fn close_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + PANEL_W as f32 - 42.0,
            top: oy + 14.0,
            right: ox + PANEL_W as f32 - 16.0,
            bottom: oy + 40.0,
        }
    }

    pub(super) fn tab_rect(idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32 + 18.0;
        let oy = SHADOW_PAD as f32 + 56.0;
        let total = PANEL_W as f32 - 36.0;
        let w = (total - 20.0) / 6.0;
        let x = ox + (idx as f32) * (w + 4.0);
        D2D_RECT_F {
            left: x,
            top: oy,
            right: x + w,
            bottom: oy + 36.0,
        }
    }

    pub(super) fn radial_prev_rect(idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let y = base_y + 114.0 + (idx as f32) * 52.0;
        D2D_RECT_F {
            left: ox + 220.0,
            top: y,
            right: ox + 252.0,
            bottom: y + 32.0,
        }
    }

    pub(super) fn radial_next_rect(idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let y = base_y + 114.0 + (idx as f32) * 52.0;
        D2D_RECT_F {
            left: ox + 498.0,
            top: y,
            right: ox + 530.0,
            bottom: y + 32.0,
        }
    }

    pub(super) fn radial_browse_rect(idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let y = base_y + 114.0 + (idx as f32) * 52.0;
        D2D_RECT_F {
            left: ox + 538.0,
            top: y,
            right: ox + PANEL_W as f32 - 34.0,
            bottom: y + 32.0,
        }
    }

    pub(super) fn radial_reset_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        D2D_RECT_F {
            left: ox + 18.0,
            top: base_y + 452.0,
            right: ox + 178.0,
            bottom: base_y + 488.0,
        }
    }

    // All content-space coordinates are relative to `base_y = SHADOW_PAD + CONTENT_TOP_OFF`
    pub(super) fn slider_track_rect(id: SliderId) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let y = base_y
            + match id {
                // Tab: Dock
                SliderId::DockHeight => 58.0,
                SliderId::DockIconSize => 106.0,
                SliderId::DockItemWidth => 154.0,
                SliderId::DockBottomMargin => 202.0,
                SliderId::DockRoundness => 250.0,
                SliderId::DockOpacity => 298.0,
                SliderId::HideDelay => 758.0,
                // Tab: Pillola
                SliderId::TopHeight => 932.0,
                SliderId::TopOpacity => 982.0,
                SliderId::NotifDuration => 1446.0,
                SliderId::PerchScale => 1782.0,
                // Tab: Effetti
                SliderId::MagScale => 552.0,
                SliderId::MagTilt => 602.0,
                SliderId::AudioVizIntensity => 652.0,
                SliderId::BorderThickness => 854.0,
                SliderId::BorderGlow => 904.0,
                SliderId::FocusDimmerOpacity => 1044.0,
                SliderId::NoteWidth => 1624.0,
                SliderId::NoteHeight => 1674.0,
                SliderId::NoteFont => 1724.0,
                SliderId::NoteOpacity => 1774.0,
                SliderId::WallpaperBoost => 1982.0,
                SliderId::AltTabCardWidth => 2412.0,
                SliderId::AltTabOpacity => 2462.0,
                // Tab: Start
                SliderId::StartWidth => 226.0,
                SliderId::StartHeight => 276.0,
                SliderId::StartOpacity => 326.0,
            };
        D2D_RECT_F {
            left: ox + 32.0,
            top: y,
            right: ox + PANEL_W as f32 - 36.0,
            bottom: y + 6.0,
        }
    }

    pub(super) fn seg_btn_rect(y_off: f32, count: usize, idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32 + 30.0;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let total = PANEL_W as f32 - 64.0;
        let gap = 6.0;
        let w = (total - gap * (count as f32 - 1.0)) / (count as f32);
        let x = ox + (idx as f32) * (w + gap);
        D2D_RECT_F {
            left: x,
            top: base_y + y_off,
            right: x + w,
            bottom: base_y + y_off + 36.0,
        }
    }

    pub(super) fn bg_style_rect(y_off: f32, idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32 + 28.0;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        let total = PANEL_W as f32 - 60.0;
        let w = (total - 25.0) / 6.0;
        let row = idx / 6;
        let col = idx % 6;
        let x = ox + (col as f32) * (w + 5.0);
        let y = base_y + y_off + (row as f32) * 64.0;
        D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + 58.0,
        }
    }

    pub(super) fn toggle_rect_at(row_y_off: f32) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;
        D2D_RECT_F {
            left: ox + PANEL_W as f32 - 78.0,
            top: base_y + row_y_off + 10.0,
            right: ox + PANEL_W as f32 - 34.0,
            bottom: base_y + row_y_off + 34.0,
        }
    }

    pub(super) fn swatch_rect(idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32 + 28.0;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF + 1144.0;
        let total = PANEL_W as f32 - 60.0;
        let w = (total - 25.0) / 6.0;
        let x = ox + (idx as f32) * (w + 5.0);
        D2D_RECT_F {
            left: x,
            top: base_y,
            right: x + w,
            bottom: base_y + 64.0,
        }
    }

    pub(super) fn reset_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + 18.0,
            top: oy + PANEL_H as f32 - 54.0,
            right: ox + 226.0,
            bottom: oy + PANEL_H as f32 - 18.0,
        }
    }

    pub(super) fn json_btn_rect() -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + PANEL_W as f32 - 186.0,
            top: oy + PANEL_H as f32 - 54.0,
            right: ox + PANEL_W as f32 - 18.0,
            bottom: oy + PANEL_H as f32 - 18.0,
        }
    }

    pub(super) fn slider_info(&self, id: SliderId) -> (&'static str, String, f32) {
        match id {
            SliderId::DockHeight => (
                "Altezza",
                format!("{} px", self.config.appearance.height),
                ((self.config.appearance.height - 42) as f32 / 30.0).clamp(0.0, 1.0),
            ),
            SliderId::DockIconSize => (
                "Icone",
                format!("{} px", self.config.appearance.icon_size.round() as i32),
                ((self.config.appearance.icon_size - 22.0) / 22.0).clamp(0.0, 1.0),
            ),
            SliderId::DockItemWidth => (
                "Spaziatura",
                format!("{} px", self.config.appearance.item_width.round() as i32),
                ((self.config.appearance.item_width - 38.0) / 26.0).clamp(0.0, 1.0),
            ),
            SliderId::DockBottomMargin => (
                "Margine",
                format!("{} px", self.config.appearance.bottom_margin),
                ((self.config.appearance.bottom_margin - 4) as f32 / 36.0).clamp(0.0, 1.0),
            ),
            SliderId::DockRoundness => (
                "Angoli",
                format!(
                    "{}%",
                    (self.config.appearance.corner_roundness * 100.0).round() as i32
                ),
                ((self.config.appearance.corner_roundness - 0.25) / 0.75).clamp(0.0, 1.0),
            ),
            SliderId::DockOpacity => (
                "Opacità",
                format!(
                    "{}%",
                    (self.config.appearance.bg_opacity * 100.0).round() as i32
                ),
                ((self.config.appearance.bg_opacity - 0.75) / 0.21).clamp(0.0, 1.0),
            ),
            SliderId::HideDelay => (
                "Ritardo",
                format!("{:.1} s", self.config.behavior.hide_delay_ms as f32 / 1000.0),
                ((self.config.behavior.hide_delay_ms as f32 - 800.0) / 2200.0).clamp(0.0, 1.0),
            ),
            SliderId::TopHeight => (
                "Altezza",
                format!("{} px", self.config.top_island.height),
                ((self.config.top_island.height - 42) as f32 / 30.0).clamp(0.0, 1.0),
            ),
            SliderId::TopOpacity => (
                "Opacità",
                format!(
                    "{}%",
                    (self.config.top_island.bg_opacity * 100.0).round() as i32
                ),
                ((self.config.top_island.bg_opacity - 0.75) / 0.21).clamp(0.0, 1.0),
            ),
            SliderId::MagScale => (
                "Ingrandimento",
                format!("{:.2}x", self.config.appearance.magnification_scale),
                ((self.config.appearance.magnification_scale - 1.0) / 0.70).clamp(0.0, 1.0),
            ),
            SliderId::MagTilt => (
                "Inclinazione icone",
                format!(
                    "{}%",
                    (self.config.appearance.magnification_tilt * 100.0).round() as i32
                ),
                (self.config.appearance.magnification_tilt / 2.0).clamp(0.0, 1.0),
            ),
            SliderId::AudioVizIntensity => (
                "Intensità Ferrofluid",
                format!(
                    "{}%",
                    (self.config.appearance.audio_visualizer_intensity * 100.0).round() as i32
                ),
                ((self.config.appearance.audio_visualizer_intensity - 0.20) / 1.80).clamp(0.0, 1.0),
            ),
            SliderId::BorderThickness => (
                "Spessore",
                format!("{:.1} px", self.config.appearance.border_thickness),
                ((self.config.appearance.border_thickness - 1.0) / 3.0).clamp(0.0, 1.0),
            ),
            SliderId::BorderGlow => (
                "Bagliore",
                format!(
                    "{}%",
                    (self.config.appearance.border_glow * 100.0).round() as i32
                ),
                self.config.appearance.border_glow.clamp(0.0, 1.0),
            ),
            SliderId::FocusDimmerOpacity => (
                "Oscuramento",
                format!(
                    "{}%",
                    (self.config.appearance.focus_dimmer_opacity * 100.0).round() as i32
                ),
                ((self.config.appearance.focus_dimmer_opacity - 0.05) / 0.45).clamp(0.0, 1.0),
            ),
            SliderId::NoteWidth => (
                "Larghezza",
                format!("{} px", self.config.sticky_note.width),
                ((self.config.sticky_note.width - 210) as f32 / 230.0).clamp(0.0, 1.0),
            ),
            SliderId::NoteHeight => (
                "Altezza",
                format!("{} px", self.config.sticky_note.height),
                ((self.config.sticky_note.height - 150) as f32 / 290.0).clamp(0.0, 1.0),
            ),
            SliderId::NoteFont => (
                "Testo",
                format!("{} px", self.config.sticky_note.font_size.round() as i32),
                ((self.config.sticky_note.font_size - 12.0) / 8.0).clamp(0.0, 1.0),
            ),
            SliderId::NoteOpacity => (
                "Opacità",
                format!("{}%", (self.config.sticky_note.opacity * 100.0).round() as i32),
                ((self.config.sticky_note.opacity - 0.55) / 0.41).clamp(0.0, 1.0),
            ),
            SliderId::StartWidth => (
                "Larghezza",
                format!("{} px", self.config.start_menu.width),
                ((self.config.start_menu.width - 440) as f32 / 280.0).clamp(0.0, 1.0),
            ),
            SliderId::StartHeight => (
                "Altezza",
                format!("{} px", self.config.start_menu.height),
                ((self.config.start_menu.height - 440) as f32 / 320.0).clamp(0.0, 1.0),
            ),
            SliderId::StartOpacity => (
                "Opacità",
                format!(
                    "{}%",
                    (self.config.start_menu.bg_opacity * 100.0).round() as i32
                ),
                ((self.config.start_menu.bg_opacity - 0.75) / 0.21).clamp(0.0, 1.0),
            ),
            SliderId::NotifDuration => (
                "Durata banner",
                format!("{:.1}s", self.config.top_island.notif_duration_ms as f32 / 1000.0),
                ((self.config.top_island.notif_duration_ms as f32 - 2500.0) / 7500.0).clamp(0.0, 1.0),
            ),
            SliderId::PerchScale => (
                "Grandezza PixelPerch",
                format!("{}%", (self.config.top_island.perch_scale * 100.0).round() as i32),
                ((self.config.top_island.perch_scale - 0.85) / 0.45).clamp(0.0, 1.0),
            ),
            SliderId::WallpaperBoost => (
                "Vivacità colore",
                format!(
                    "{}%",
                    (self.config.appearance.wallpaper_accent_boost * 100.0).round() as i32
                ),
                ((self.config.appearance.wallpaper_accent_boost - 0.80) / 1.00).clamp(0.0, 1.0),
            ),
            SliderId::AltTabCardWidth => (
                "Dimensione card",
                format!("{} px", self.config.alt_tab.card_width),
                ((self.config.alt_tab.card_width - 240) as f32 / 200.0).clamp(0.0, 1.0),
            ),
            SliderId::AltTabOpacity => (
                "Opacità",
                format!("{}%", (self.config.alt_tab.bg_opacity * 100.0).round() as i32),
                ((self.config.alt_tab.bg_opacity - 0.65) / 0.31).clamp(0.0, 1.0),
            ),
        }
    }

    pub(super) fn apply_slider_frac(&mut self, id: SliderId, t: f32) {
        let t = t.clamp(0.0, 1.0);
        match id {
            SliderId::DockHeight => self.config.appearance.height = (42.0 + t * 30.0).round() as i32,
            SliderId::DockIconSize => self.config.appearance.icon_size = (22.0 + t * 22.0).round(),
            SliderId::DockItemWidth => self.config.appearance.item_width = (38.0 + t * 26.0).round(),
            SliderId::DockBottomMargin => {
                self.config.appearance.bottom_margin = (4.0 + t * 36.0).round() as i32
            }
            SliderId::DockRoundness => self.config.appearance.corner_roundness = 0.25 + t * 0.75,
            SliderId::DockOpacity => self.config.appearance.bg_opacity = 0.75 + t * 0.21,
            SliderId::HideDelay => {
                self.config.behavior.hide_delay_ms = (800.0 + (t * 22.0).round() * 100.0) as u64
            }
            SliderId::TopHeight => self.config.top_island.height = (42.0 + t * 30.0).round() as i32,
            SliderId::TopOpacity => self.config.top_island.bg_opacity = 0.75 + t * 0.21,
            SliderId::MagScale => {
                self.config.appearance.magnification_scale = 1.0 + (t * 70.0).round() / 100.0
            }
            SliderId::MagTilt => {
                self.config.appearance.magnification_tilt = (t * 20.0).round() / 10.0
            }
            SliderId::AudioVizIntensity => {
                self.config.appearance.audio_visualizer_intensity =
                    0.20 + (t * 36.0).round() * 0.05
            }
            SliderId::BorderThickness => {
                self.config.appearance.border_thickness = 1.0 + (t * 30.0).round() / 10.0
            }
            SliderId::BorderGlow => self.config.appearance.border_glow = t,
            SliderId::FocusDimmerOpacity => {
                self.config.appearance.focus_dimmer_opacity = 0.05 + t * 0.45
            }
            SliderId::NoteWidth => {
                self.config.sticky_note.width = (210.0 + t * 230.0).round() as i32
            }
            SliderId::NoteHeight => {
                self.config.sticky_note.height = (150.0 + t * 290.0).round() as i32
            }
            SliderId::NoteFont => {
                self.config.sticky_note.font_size = 12.0 + (t * 8.0).round()
            }
            SliderId::NoteOpacity => {
                self.config.sticky_note.opacity = 0.55 + t * 0.41
            }
            SliderId::StartWidth => {
                self.config.start_menu.width = (440.0 + t * 280.0).round() as i32
            }
            SliderId::StartHeight => {
                self.config.start_menu.height = (440.0 + t * 320.0).round() as i32
            }
            SliderId::StartOpacity => {
                self.config.start_menu.bg_opacity = 0.75 + t * 0.21
            }
            SliderId::NotifDuration => {
                self.config.top_island.notif_duration_ms = (2500.0 + (t * 15.0).round() * 500.0) as u64
            }
            SliderId::PerchScale => {
                self.config.top_island.perch_scale = (0.85 + t * 0.45).clamp(0.85, 1.30)
            }
            SliderId::WallpaperBoost => {
                self.config.appearance.wallpaper_accent_boost = 0.80 + (t * 20.0).round() * 0.05
            }
            SliderId::AltTabCardWidth => {
                self.config.alt_tab.card_width = (240.0 + t * 200.0).round() as i32
            }
            SliderId::AltTabOpacity => {
                self.config.alt_tab.bg_opacity = 0.65 + t * 0.31
            }
        }
        self.notify_owner(false);
        self.render();
    }

    pub(super) fn notify_owner(&self, save: bool) {
        unsafe {
            let _ = PostMessageW(
                self.owner_hwnd,
                WM_SETTINGS_CHANGED,
                WPARAM(if save { 1 } else { 0 }),
                LPARAM(0),
            );
        }
    }

    pub(super) fn visible_sliders(&self) -> Vec<SliderId> {
        match self.tab {
            SettingsTab::Dock => vec![
                SliderId::DockHeight,
                SliderId::DockIconSize,
                SliderId::DockItemWidth,
                SliderId::DockBottomMargin,
                SliderId::DockRoundness,
                SliderId::DockOpacity,
                SliderId::HideDelay,
            ],
            SettingsTab::Pillola => vec![
                SliderId::TopHeight,
                SliderId::TopOpacity,
                SliderId::NotifDuration,
                SliderId::PerchScale,
            ],
            SettingsTab::Start => vec![
                SliderId::StartWidth,
                SliderId::StartHeight,
                SliderId::StartOpacity,
            ],
            SettingsTab::Radiale => Vec::new(),
            SettingsTab::Effetti => vec![
                SliderId::MagScale,
                SliderId::MagTilt,
                SliderId::AudioVizIntensity,
                SliderId::BorderThickness,
                SliderId::BorderGlow,
                SliderId::FocusDimmerOpacity,
                SliderId::NoteWidth,
                SliderId::NoteHeight,
                SliderId::NoteFont,
                SliderId::NoteOpacity,
                SliderId::WallpaperBoost,
                SliderId::AltTabCardWidth,
                SliderId::AltTabOpacity,
            ],
            SettingsTab::Sistema => Vec::new(),
        }
    }
}
