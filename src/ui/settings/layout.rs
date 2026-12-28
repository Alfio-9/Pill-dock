use super::items::*;
use super::*;

pub(super) struct HitRegion {
    pub rect: D2D_RECT_F,
    pub target: HitTarget,
    pub enabled: bool,
}

pub(super) struct CardLayout {
    pub rect: D2D_RECT_F,
    pub title: &'static str,
    pub title_rect: D2D_RECT_F,
    pub rows: Vec<RowLayout>,
}

pub(super) enum RowLayout {
    Toggle {
        id: ToggleId,
        row_rect: D2D_RECT_F,
        toggle_rect: D2D_RECT_F,
        title: &'static str,
        desc: &'static str,
        value: bool,
        enabled: bool,
        show_div: bool,
    },
    Slider {
        id: SliderId,
        row_rect: D2D_RECT_F,
        track_rect: D2D_RECT_F,
        badge_rect: D2D_RECT_F,
        title: &'static str,
        desc: &'static str,
        val_str: String,
        frac: f32,
        enabled: bool,
        show_div: bool,
    },
    Segmented {
        id: SegId,
        row_rect: D2D_RECT_F,
        title: Option<&'static str>,
        title_rect: Option<D2D_RECT_F>,
        buttons: Vec<(D2D_RECT_F, &'static str, bool)>,
        hint: &'static str,
        hint_rect: D2D_RECT_F,
        enabled: bool,
        show_div: bool,
    },
    BgPicker {
        target: BgTarget,
        row_rect: D2D_RECT_F,
        mode_buttons: Vec<(D2D_RECT_F, &'static str, bool)>,
        swatches: Vec<(D2D_RECT_F, BackgroundStyle, bool)>,
        hint: &'static str,
        hint_rect: D2D_RECT_F,
        enabled: bool,
        show_div: bool,
    },
    AccentSwatches {
        row_rect: D2D_RECT_F,
        swatches: Vec<(D2D_RECT_F, AccentColor, &'static str, bool)>,
        hint: &'static str,
        hint_rect: D2D_RECT_F,
        show_div: bool,
    },
    RadialEditor {
        row_rect: D2D_RECT_F,
        slices: Vec<RadialSliceLayout>,
        enabled: bool,
        show_div: bool,
    },
    ActionButtons {
        row_rect: D2D_RECT_F,
        buttons: Vec<(ActionId, D2D_RECT_F, &'static str, bool, bool)>,
        show_div: bool,
    },
}

pub(super) struct RadialSliceLayout {
    pub index: usize,
    pub pos_label: &'static str,
    pub label_rect: D2D_RECT_F,
    pub prev_rect: D2D_RECT_F,
    pub value_rect: D2D_RECT_F,
    pub next_rect: D2D_RECT_F,
    pub browse_rect: D2D_RECT_F,
    pub display_label: String,
    pub is_custom: bool,
}

pub(super) struct ComputedLayout {
    pub cards: Vec<CardLayout>,
    pub hits: Vec<HitRegion>,
    pub total_height: f32,
}

impl SettingsWindow {
    pub(super) fn in_rect(r: D2D_RECT_F, fx: f32, fy: f32) -> bool {
        fx >= r.left && fx <= r.right && fy >= r.top && fy <= r.bottom
    }

    pub(super) fn content_left() -> f32 {
        SHADOW_PAD as f32 + SIDEBAR_W
    }

    pub(super) fn content_right(&self) -> f32 {
        SHADOW_PAD as f32 + self.panel_w as f32
    }

    pub(super) fn close_btn_rect(&self) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + self.panel_w as f32 - 44.0,
            top: oy + 18.0,
            right: ox + self.panel_w as f32 - 16.0,
            bottom: oy + 46.0,
        }
    }

    pub(super) fn hit_resize_edges(&self, fx: f32, fy: f32) -> u8 {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let r = ox + self.panel_w as f32;
        let b = oy + self.panel_h as f32;
        let pad = RESIZE_GRAB;

        // Outside outer panel tolerance
        if fx < ox - pad || fx > r + pad || fy < oy - pad || fy > b + pad {
            return 0;
        }

        // Generous bottom-right corner grip
        if fx >= r - 16.0 && fy >= b - 16.0 {
            return RESIZE_R | RESIZE_B;
        }

        let mut edges = 0u8;
        if fx <= ox + pad {
            edges |= RESIZE_L;
        } else if fx >= r - pad {
            edges |= RESIZE_R;
        }
        if fy <= oy + pad {
            edges |= RESIZE_T;
        } else if fy >= b - pad {
            edges |= RESIZE_B;
        }
        edges
    }

    pub(super) fn sidebar_tab_rect(idx: usize) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let y = oy + 72.0 + (idx as f32) * 42.0;
        D2D_RECT_F {
            left: ox + 12.0,
            top: y,
            right: ox + SIDEBAR_W - 12.0,
            bottom: y + 36.0,
        }
    }

    pub(super) fn scrollbar_track_rect(&self) -> D2D_RECT_F {
        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        D2D_RECT_F {
            left: ox + self.panel_w as f32 - 12.0,
            top: oy + CONTENT_TOP_OFF + 8.0,
            right: ox + self.panel_w as f32 - 6.0,
            bottom: oy + self.content_bot_off() - 8.0,
        }
    }

    pub(super) fn scrollbar_thumb_rect(&self, total_h: f32, scroll: f32) -> Option<D2D_RECT_F> {
        let vp_h = self.viewport_h();
        let max_s = (total_h - vp_h).max(0.0);
        if max_s <= 0.5 {
            return None;
        }
        let track = self.scrollbar_track_rect();
        let track_h = track.bottom - track.top;
        let thumb_h = (track_h * (vp_h / total_h)).clamp(36.0, track_h);
        let thumb_y = track.top + (track_h - thumb_h) * (scroll / max_s).clamp(0.0, 1.0);
        Some(D2D_RECT_F {
            left: track.left,
            top: thumb_y,
            right: track.right,
            bottom: thumb_y + thumb_h,
        })
    }

    pub(super) fn compute_layout(&self) -> ComputedLayout {
        let cards_def = self.build_cards();
        let card_l = Self::content_left() + 20.0;
        let card_r = self.content_right() - 24.0;
        let inner_l = card_l + 16.0;
        let inner_r = card_r - 16.0;
        let inner_w = inner_r - inner_l;
        let base_y = SHADOW_PAD as f32 + CONTENT_TOP_OFF;

        let mut y = 12.0_f32;
        let mut cards = Vec::with_capacity(cards_def.len());
        let mut hits = Vec::new();

        for card in cards_def {
            let card_top = y;
            let title_rect = D2D_RECT_F {
                left: inner_l,
                top: base_y + y + 10.0,
                right: inner_r,
                bottom: base_y + y + 30.0,
            };
            y += 34.0;

            let mut rows = Vec::with_capacity(card.rows.len());
            for (r_idx, row) in card.rows.into_iter().enumerate() {
                let show_div = r_idx > 0;
                match row {
                    RowDef::Toggle {
                        id,
                        title,
                        desc,
                        value,
                        enabled,
                    } => {
                        let row_h = 54.0;
                        let row_rect = D2D_RECT_F {
                            left: card_l,
                            top: base_y + y,
                            right: card_r,
                            bottom: base_y + y + row_h,
                        };
                        let toggle_rect = D2D_RECT_F {
                            left: inner_r - 42.0,
                            top: base_y + y + 15.0,
                            right: inner_r,
                            bottom: base_y + y + 39.0,
                        };
                        hits.push(HitRegion {
                            rect: row_rect,
                            target: HitTarget::Toggle(id),
                            enabled,
                        });
                        rows.push(RowLayout::Toggle {
                            id,
                            row_rect,
                            toggle_rect,
                            title,
                            desc,
                            value,
                            enabled,
                            show_div,
                        });
                        y += row_h;
                    }
                    RowDef::Slider { id, enabled } => {
                        let (title, desc, val_str, frac) = self.slider_info(id);
                        let row_h = 66.0;
                        let row_rect = D2D_RECT_F {
                            left: card_l,
                            top: base_y + y,
                            right: card_r,
                            bottom: base_y + y + row_h,
                        };
                        let badge_rect = D2D_RECT_F {
                            left: inner_r - 64.0,
                            top: base_y + y + 10.0,
                            right: inner_r,
                            bottom: base_y + y + 30.0,
                        };
                        let track_rect = D2D_RECT_F {
                            left: inner_l,
                            top: base_y + y + 48.0,
                            right: inner_r,
                            bottom: base_y + y + 54.0,
                        };
                        hits.push(HitRegion {
                            rect: D2D_RECT_F {
                                left: track_rect.left - 8.0,
                                top: track_rect.top - 12.0,
                                right: track_rect.right + 8.0,
                                bottom: track_rect.bottom + 12.0,
                            },
                            target: HitTarget::Slider(id),
                            enabled,
                        });
                        rows.push(RowLayout::Slider {
                            id,
                            row_rect,
                            track_rect,
                            badge_rect,
                            title,
                            desc,
                            val_str,
                            frac,
                            enabled,
                            show_div,
                        });
                        y += row_h;
                    }
                    RowDef::Segmented {
                        id,
                        title,
                        options,
                        hint,
                        enabled,
                    } => {
                        let row_top = y;
                        let title_rect = if title.is_some() {
                            let tr = D2D_RECT_F {
                                left: inner_l,
                                top: base_y + y + 8.0,
                                right: inner_r,
                                bottom: base_y + y + 28.0,
                            };
                            y += 30.0;
                            Some(tr)
                        } else {
                            y += 8.0;
                            None
                        };

                        let n = options.len().max(1);
                        let gap = 6.0;
                        let btn_w = (inner_w - gap * (n as f32 - 1.0)) / (n as f32);
                        let mut buttons = Vec::with_capacity(n);
                        for (i, (lbl, active)) in options.into_iter().enumerate() {
                            let x = inner_l + (i as f32) * (btn_w + gap);
                            let br = D2D_RECT_F {
                                left: x,
                                top: base_y + y,
                                right: x + btn_w,
                                bottom: base_y + y + 34.0,
                            };
                            hits.push(HitRegion {
                                rect: br,
                                target: HitTarget::Segmented(id, i),
                                enabled,
                            });
                            buttons.push((br, lbl, active));
                        }
                        y += 40.0;

                        let hint_rect = D2D_RECT_F {
                            left: inner_l + 2.0,
                            top: base_y + y,
                            right: inner_r,
                            bottom: base_y + y + 20.0,
                        };
                        y += 26.0;

                        rows.push(RowLayout::Segmented {
                            id,
                            row_rect: D2D_RECT_F {
                                left: card_l,
                                top: base_y + row_top,
                                right: card_r,
                                bottom: base_y + y,
                            },
                            title,
                            title_rect,
                            buttons,
                            hint,
                            hint_rect,
                            enabled,
                            show_div,
                        });
                    }
                    RowDef::BgPicker {
                        target,
                        supports_gradient,
                        gradient_on,
                        editing_right,
                        selected,
                        enabled,
                    } => {
                        let row_top = y;
                        y += 8.0;
                        let mut mode_buttons = Vec::new();
                        if supports_gradient {
                            let gap = 6.0;
                            let btn_w = (inner_w - gap * 2.0) / 3.0;
                            let items = [
                                ("Tinta unita", !gradient_on),
                                ("Sfumato · Sinistra", gradient_on && !editing_right),
                                ("Sfumato · Destra", gradient_on && editing_right),
                            ];
                            for (i, (lbl, active)) in items.into_iter().enumerate() {
                                let x = inner_l + (i as f32) * (btn_w + gap);
                                let br = D2D_RECT_F {
                                    left: x,
                                    top: base_y + y,
                                    right: x + btn_w,
                                    bottom: base_y + y + 32.0,
                                };
                                hits.push(HitRegion {
                                    rect: br,
                                    target: HitTarget::BgMode(target, i),
                                    enabled,
                                });
                                mode_buttons.push((br, lbl, active));
                            }
                            y += 42.0;
                        }

                        let cols = 6;
                        let gap = 6.0;
                        let sw_w = (inner_w - gap * (cols as f32 - 1.0)) / (cols as f32);
                        let sw_h = 54.0;
                        let mut swatches = Vec::with_capacity(BackgroundStyle::ALL.len());
                        for (i, &style) in BackgroundStyle::ALL.iter().enumerate() {
                            let row_i = i / cols;
                            let col_i = i % cols;
                            let x = inner_l + (col_i as f32) * (sw_w + gap);
                            let sy = base_y + y + (row_i as f32) * (sw_h + gap);
                            let sr = D2D_RECT_F {
                                left: x,
                                top: sy,
                                right: x + sw_w,
                                bottom: sy + sw_h,
                            };
                            hits.push(HitRegion {
                                rect: sr,
                                target: HitTarget::BgSwatch(target, i),
                                enabled,
                            });
                            swatches.push((sr, style, style == selected));
                        }
                        let total_rows = (BackgroundStyle::ALL.len() + cols - 1) / cols;
                        y += (total_rows as f32) * (sw_h + gap);

                        let hint = if supports_gradient && gradient_on {
                            if editing_right {
                                "Stai scegliendo il colore sul lato destro della sfumatura."
                            } else {
                                "Stai scegliendo il colore sul lato sinistro della sfumatura."
                            }
                        } else {
                            "Scegli il materiale di sfondo: i temi Liquid aggiungono riflessi vetro."
                        };
                        let hint_rect = D2D_RECT_F {
                            left: inner_l + 2.0,
                            top: base_y + y,
                            right: inner_r,
                            bottom: base_y + y + 20.0,
                        };
                        y += 26.0;

                        rows.push(RowLayout::BgPicker {
                            target,
                            row_rect: D2D_RECT_F {
                                left: card_l,
                                top: base_y + row_top,
                                right: card_r,
                                bottom: base_y + y,
                            },
                            mode_buttons,
                            swatches,
                            hint,
                            hint_rect,
                            enabled,
                            show_div,
                        });
                    }
                    RowDef::AccentSwatches {
                        selected,
                        wallpaper_override,
                    } => {
                        let row_top = y;
                        y += 8.0;
                        let names = ["Ghiaccio", "Blu", "Viola", "Smeraldo", "Ambra", "Rosa"];
                        let cols = AccentColor::ALL.len();
                        let gap = 6.0;
                        let sw_w = (inner_w - gap * (cols as f32 - 1.0)) / (cols as f32);
                        let sw_h = 60.0;
                        let mut swatches = Vec::with_capacity(cols);
                        for (i, &color) in AccentColor::ALL.iter().enumerate() {
                            let x = inner_l + (i as f32) * (sw_w + gap);
                            let sr = D2D_RECT_F {
                                left: x,
                                top: base_y + y,
                                right: x + sw_w,
                                bottom: base_y + y + sw_h,
                            };
                            hits.push(HitRegion {
                                rect: sr,
                                target: HitTarget::AccentSwatch(i),
                                enabled: true,
                            });
                            let is_sel = !wallpaper_override && color == selected;
                            swatches.push((sr, color, names[i], is_sel));
                        }
                        y += sw_h + 6.0;

                        let hint = if wallpaper_override {
                            "Attualmente sovrascritto dal colore estratto dallo sfondo. Clicca un colore per usarlo fisso."
                        } else {
                            "Usato per indicatori, selezioni, slider e bordi attivi in tutto PillDock."
                        };
                        let hint_rect = D2D_RECT_F {
                            left: inner_l + 2.0,
                            top: base_y + y,
                            right: inner_r,
                            bottom: base_y + y + 20.0,
                        };
                        y += 26.0;

                        rows.push(RowLayout::AccentSwatches {
                            row_rect: D2D_RECT_F {
                                left: card_l,
                                top: base_y + row_top,
                                right: card_r,
                                bottom: base_y + y,
                            },
                            swatches,
                            hint,
                            hint_rect,
                            show_div,
                        });
                    }
                    RowDef::RadialEditor { enabled } => {
                        let row_top = y;
                        y += 8.0;
                        let pos_labels = [
                            "12h · Alto",
                            "2h · Alto DX",
                            "4h · Basso DX",
                            "6h · Basso",
                            "8h · Basso SX",
                            "10h · Alto SX",
                        ];
                        let mut slices = Vec::with_capacity(6);
                        for (i, &pos_label) in pos_labels.iter().enumerate() {
                            let sy = base_y + y;
                            let h = 34.0;
                            let label_rect = D2D_RECT_F {
                                left: inner_l,
                                top: sy,
                                right: inner_l + 116.0,
                                bottom: sy + h,
                            };
                            let browse_rect = D2D_RECT_F {
                                left: inner_r - 78.0,
                                top: sy,
                                right: inner_r,
                                bottom: sy + h,
                            };
                            let next_rect = D2D_RECT_F {
                                left: browse_rect.left - 36.0,
                                top: sy,
                                right: browse_rect.left - 6.0,
                                bottom: sy + h,
                            };
                            let prev_rect = D2D_RECT_F {
                                left: inner_l + 120.0,
                                top: sy,
                                right: inner_l + 150.0,
                                bottom: sy + h,
                            };
                            let value_rect = D2D_RECT_F {
                                left: prev_rect.right + 6.0,
                                top: sy,
                                right: next_rect.left - 6.0,
                                bottom: sy + h,
                            };
                            hits.push(HitRegion {
                                rect: prev_rect,
                                target: HitTarget::RadialPrev(i),
                                enabled,
                            });
                            hits.push(HitRegion {
                                rect: next_rect,
                                target: HitTarget::RadialNext(i),
                                enabled,
                            });
                            hits.push(HitRegion {
                                rect: browse_rect,
                                target: HitTarget::RadialBrowse(i),
                                enabled,
                            });
                            slices.push(RadialSliceLayout {
                                index: i,
                                pos_label,
                                label_rect,
                                prev_rect,
                                value_rect,
                                next_rect,
                                browse_rect,
                                display_label: self.config.radial_menu.slices[i].display_label(),
                                is_custom: self.config.radial_menu.slices[i].custom_path.is_some(),
                            });
                            y += 42.0;
                        }
                        y += 4.0;

                        rows.push(RowLayout::RadialEditor {
                            row_rect: D2D_RECT_F {
                                left: card_l,
                                top: base_y + row_top,
                                right: card_r,
                                bottom: base_y + y,
                            },
                            slices,
                            enabled,
                            show_div,
                        });
                    }
                    RowDef::ActionButtons { buttons } => {
                        let row_top = y;
                        y += 10.0;
                        let n = buttons.len().max(1);
                        let gap = 8.0;
                        let btn_w = (inner_w - gap * (n as f32 - 1.0)) / (n as f32);
                        let mut laid = Vec::with_capacity(n);
                        for (i, (id, lbl, is_danger, enabled)) in buttons.into_iter().enumerate() {
                            let x = inner_l + (i as f32) * (btn_w + gap);
                            let br = D2D_RECT_F {
                                left: x,
                                top: base_y + y,
                                right: x + btn_w,
                                bottom: base_y + y + 36.0,
                            };
                            hits.push(HitRegion {
                                rect: br,
                                target: HitTarget::Action(id),
                                enabled,
                            });
                            laid.push((id, br, lbl, is_danger, enabled));
                        }
                        y += 46.0;
                        rows.push(RowLayout::ActionButtons {
                            row_rect: D2D_RECT_F {
                                left: card_l,
                                top: base_y + row_top,
                                right: card_r,
                                bottom: base_y + y,
                            },
                            buttons: laid,
                            show_div,
                        });
                    }
                }
            }

            y += 8.0;
            let card_bot = y;
            cards.push(CardLayout {
                rect: D2D_RECT_F {
                    left: card_l,
                    top: base_y + card_top,
                    right: card_r,
                    bottom: base_y + card_bot,
                },
                title: card.title,
                title_rect,
                rows,
            });
            y += 12.0;
        }

        ComputedLayout {
            cards,
            hits,
            total_height: y + 8.0,
        }
    }

    pub(super) fn slider_info(
        &self,
        id: SliderId,
    ) -> (&'static str, &'static str, String, f32) {
        match id {
            SliderId::DockHeight => (
                "Altezza barra",
                "Spessore verticale complessivo del Dock.",
                format!("{} px", self.config.appearance.height),
                ((self.config.appearance.height - 42) as f32 / 30.0).clamp(0.0, 1.0),
            ),
            SliderId::DockIconSize => (
                "Dimensione icone",
                "Grandezza delle icone delle app all'interno del Dock.",
                format!("{} px", self.config.appearance.icon_size.round() as i32),
                ((self.config.appearance.icon_size - 22.0) / 22.0).clamp(0.0, 1.0),
            ),
            SliderId::DockItemWidth => (
                "Spaziatura icone",
                "Distanza orizzontale riservata a ciascuna icona.",
                format!("{} px", self.config.appearance.item_width.round() as i32),
                ((self.config.appearance.item_width - 38.0) / 26.0).clamp(0.0, 1.0),
            ),
            SliderId::DockBottomMargin => (
                "Distanza dal bordo",
                "Spazio libero tra il fondo dello schermo e il Dock.",
                format!("{} px", self.config.appearance.bottom_margin),
                ((self.config.appearance.bottom_margin - 4) as f32 / 36.0).clamp(0.0, 1.0),
            ),
            SliderId::DockRoundness => (
                "Arrotondamento angoli",
                "Da rettangolare morbido fino a forma pillola completa.",
                format!(
                    "{}%",
                    (self.config.appearance.corner_roundness * 100.0).round() as i32
                ),
                ((self.config.appearance.corner_roundness - 0.25) / 0.75).clamp(0.0, 1.0),
            ),
            SliderId::DockOpacity => (
                "Opacità sfondo",
                "Livello di copertura del vetro dietro le icone.",
                format!(
                    "{}%",
                    (self.config.appearance.bg_opacity * 100.0).round() as i32
                ),
                ((self.config.appearance.bg_opacity - 0.75) / 0.21).clamp(0.0, 1.0),
            ),
            SliderId::HideDelay => (
                "Ritardo scomparsa",
                "Attesa prima che il Dock si ritiri dopo che allontani il mouse.",
                format!("{:.1} s", self.config.behavior.hide_delay_ms as f32 / 1000.0),
                ((self.config.behavior.hide_delay_ms as f32 - 800.0) / 2200.0).clamp(0.0, 1.0),
            ),
            SliderId::TopHeight => (
                "Altezza Pillola",
                "Spessore verticale della barra superiore.",
                format!("{} px", self.config.top_island.height),
                ((self.config.top_island.height - 42) as f32 / 30.0).clamp(0.0, 1.0),
            ),
            SliderId::TopOpacity => (
                "Opacità Pillola",
                "Livello di copertura dello sfondo della barra superiore.",
                format!(
                    "{}%",
                    (self.config.top_island.bg_opacity * 100.0).round() as i32
                ),
                ((self.config.top_island.bg_opacity - 0.75) / 0.21).clamp(0.0, 1.0),
            ),
            SliderId::MagScale => (
                "Fattore ingrandimento",
                "Quanto si ingrandisce l'icona direttamente sotto il cursore.",
                format!("{:.2}x", self.config.appearance.magnification_scale),
                ((self.config.appearance.magnification_scale - 1.0) / 0.70).clamp(0.0, 1.0),
            ),
            SliderId::MagTilt => (
                "Inclinazione dinamica",
                "Leggera inclinazione laterale delle icone vicine al puntatore.",
                format!(
                    "{}%",
                    (self.config.appearance.magnification_tilt * 100.0).round() as i32
                ),
                (self.config.appearance.magnification_tilt / 2.0).clamp(0.0, 1.0),
            ),
            SliderId::AudioVizIntensity => (
                "Intensità Ferrofluid",
                "Ampiezza della reazione delle onde al volume della musica.",
                format!(
                    "{}%",
                    (self.config.appearance.audio_visualizer_intensity * 100.0).round() as i32
                ),
                ((self.config.appearance.audio_visualizer_intensity - 0.20) / 1.80).clamp(0.0, 1.0),
            ),
            SliderId::BorderThickness => (
                "Spessore bordo",
                "Larghezza in pixel della cornice attorno alla finestra attiva.",
                format!("{:.1} px", self.config.appearance.border_thickness),
                ((self.config.appearance.border_thickness - 1.0) / 3.0).clamp(0.0, 1.0),
            ),
            SliderId::BorderGlow => (
                "Intensità bagliore",
                "Alone luminoso esterno attorno al bordo della finestra attiva.",
                format!(
                    "{}%",
                    (self.config.appearance.border_glow * 100.0).round() as i32
                ),
                self.config.appearance.border_glow.clamp(0.0, 1.0),
            ),
            SliderId::FocusDimmerOpacity => (
                "Intensità oscuramento",
                "Quanto vengono scurite le finestre in secondo piano.",
                format!(
                    "{}%",
                    (self.config.appearance.focus_dimmer_opacity * 100.0).round() as i32
                ),
                ((self.config.appearance.focus_dimmer_opacity - 0.05) / 0.45).clamp(0.0, 1.0),
            ),
            SliderId::NoteWidth => (
                "Larghezza nota",
                "Dimensione orizzontale della finestra delle note rapide.",
                format!("{} px", self.config.sticky_note.width),
                ((self.config.sticky_note.width - 210) as f32 / 230.0).clamp(0.0, 1.0),
            ),
            SliderId::NoteHeight => (
                "Altezza nota",
                "Dimensione verticale della finestra delle note rapide.",
                format!("{} px", self.config.sticky_note.height),
                ((self.config.sticky_note.height - 150) as f32 / 290.0).clamp(0.0, 1.0),
            ),
            SliderId::NoteFont => (
                "Dimensione testo",
                "Grandezza del carattere dentro le note desktop.",
                format!("{} px", self.config.sticky_note.font_size.round() as i32),
                ((self.config.sticky_note.font_size - 12.0) / 8.0).clamp(0.0, 1.0),
            ),
            SliderId::NoteOpacity => (
                "Opacità nota",
                "Trasparenza dello sfondo delle note desktop.",
                format!("{}%", (self.config.sticky_note.opacity * 100.0).round() as i32),
                ((self.config.sticky_note.opacity - 0.55) / 0.41).clamp(0.0, 1.0),
            ),
            SliderId::StartWidth => (
                "Larghezza PillStart",
                "Ampiezza orizzontale del pannello Start.",
                format!("{} px", self.config.start_menu.width),
                ((self.config.start_menu.width - 440) as f32 / 280.0).clamp(0.0, 1.0),
            ),
            SliderId::StartHeight => (
                "Altezza PillStart",
                "Altezza massima del pannello Start.",
                format!("{} px", self.config.start_menu.height),
                ((self.config.start_menu.height - 440) as f32 / 320.0).clamp(0.0, 1.0),
            ),
            SliderId::StartOpacity => (
                "Opacità PillStart",
                "Livello di copertura del vetro del menu Start.",
                format!(
                    "{}%",
                    (self.config.start_menu.bg_opacity * 100.0).round() as i32
                ),
                ((self.config.start_menu.bg_opacity - 0.75) / 0.21).clamp(0.0, 1.0),
            ),
            SliderId::NotifDuration => (
                "Durata banner notifica",
                "Per quanti secondi la notifica resta aperta nella Pillola.",
                format!(
                    "{:.1} s",
                    self.config.top_island.notif_duration_ms as f32 / 1000.0
                ),
                ((self.config.top_island.notif_duration_ms as f32 - 2500.0) / 7500.0)
                    .clamp(0.0, 1.0),
            ),
            SliderId::PerchScale => (
                "Scala PixelPerch",
                "Ridimensiona proporzionalmente il pannello Notch espanso.",
                format!(
                    "{}%",
                    (self.config.top_island.perch_scale * 100.0).round() as i32
                ),
                ((self.config.top_island.perch_scale - 0.85) / 0.45).clamp(0.0, 1.0),
            ),
            SliderId::LiquidRefraction => (
                "Riflesso vetro",
                "Intensità di rifrazione e bordo speculare.",
                format!(
                    "{}%",
                    (self.config.appearance.liquid_refraction * 100.0).round() as i32
                ),
                self.config.appearance.liquid_refraction.clamp(0.0, 1.0),
            ),
            SliderId::WallpaperBoost => (
                "Vivacità colore estratto",
                "Aumenta o attenua la saturazione della tinta ricavata dallo sfondo.",
                format!(
                    "{}%",
                    (self.config.appearance.wallpaper_accent_boost * 100.0).round() as i32
                ),
                ((self.config.appearance.wallpaper_accent_boost - 0.80) / 1.00).clamp(0.0, 1.0),
            ),
            SliderId::AltTabCardWidth => (
                "Larghezza anteprime",
                "Dimensione delle singole card nello switcher Alt+Tab.",
                format!("{} px", self.config.alt_tab.card_width),
                ((self.config.alt_tab.card_width - 240) as f32 / 200.0).clamp(0.0, 1.0),
            ),
            SliderId::AltTabOpacity => (
                "Opacità pannello Alt+Tab",
                "Livello di copertura dello sfondo in vetro dello switcher.",
                format!(
                    "{}%",
                    (self.config.alt_tab.bg_opacity * 100.0).round() as i32
                ),
                ((self.config.alt_tab.bg_opacity - 0.65) / 0.31).clamp(0.0, 1.0),
            ),
            SliderId::RadialOpacity => (
                "Opacità menu radiale",
                "Livello di copertura dello sfondo circolare del menu radiale.",
                format!(
                    "{}%",
                    (self.config.radial_menu.bg_opacity * 100.0).round() as i32
                ),
                ((self.config.radial_menu.bg_opacity - 0.65) / 0.31).clamp(0.0, 1.0),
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
                self.config.top_island.notif_duration_ms =
                    (2500.0 + (t * 15.0).round() * 500.0) as u64
            }
            SliderId::PerchScale => {
                self.config.top_island.perch_scale = (0.85 + t * 0.45).clamp(0.85, 1.30)
            }
            SliderId::LiquidRefraction => {
                self.config.appearance.liquid_refraction = t.clamp(0.0, 1.0)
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
            SliderId::RadialOpacity => {
                self.config.radial_menu.bg_opacity = 0.65 + t * 0.31
            }
        }
        self.notify_owner(false);
        self.render();
    }
}
