use super::*;

impl SettingsWindow {
    pub(super) fn render(&mut self) {
        let win_w = PANEL_W + SHADOW_PAD * 2;
        let win_h = PANEL_H + SHADOW_PAD * 2;
        if self.surface.is_none() {
            self.surface = LayeredSurface::new(win_w, win_h).ok();
        }

        let sliders: Vec<(SliderId, &'static str, String, f32)> = self
            .visible_sliders()
            .into_iter()
            .map(|id| {
                let (l, v, f) = self.slider_info(id);
                (id, l, v, f)
            })
            .collect();
        let max_s = self.max_scroll();
        let scroll = self.scroll_y.clamp(0.0, max_s);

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
        let ph = PANEL_H as f32;
        let radius = 22.0;
        let base_y = oy + CONTENT_TOP_OFF - scroll;

        let (ar, ag, ab) = self.config.appearance.effective_accent().rgb();
        let accent_is_light = (0.299 * ar + 0.587 * ag + 0.114 * ab) > 0.62;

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
            for (spread, y_off, alpha) in [(8.0, 6.0, 0.14), (4.0, 3.5, 0.22), (1.5, 1.5, 0.30)] {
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

            // 2. Background gradient synced with Top Island theme
            let (c_top, c_mid, c_bot, b_top, b_bot, _, is_horiz) = self
                .config
                .top_island
                .bg_style
                .resolved_gradient(self.config.top_island.bg_style_end, 0.94);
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

            // 3. Top-lit specular border synced with theme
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
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: b_bot[0],
                        g: b_bot[1],
                        b: b_bot[2],
                        a: b_bot[3],
                    },
                },
            ];
            if let Ok(sc) = rt.CreateGradientStopCollection(
                &border_stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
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
                    a: 0.98,
                },
                None,
            );
            let muted_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.65,
                    g: 0.69,
                    b: 0.76,
                    a: 0.92,
                },
                None,
            );
            let card_bg = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.055,
                },
                None,
            );
            let card_border = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.08,
                },
                None,
            );
            let track_b = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.14,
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

            // 4. Header + close button
            if let Ok(wb) = &white_b {
                let title: Vec<u16> = OsStr::new("PillDock").encode_wide().collect();
                rt.DrawText(
                    &title,
                    &self.header_fmt,
                    &D2D_RECT_F {
                        left: ox + 22.0,
                        top: oy + 12.0,
                        right: ox + pw - 56.0,
                        bottom: oy + 42.0,
                    },
                    wb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            let cr = Self::close_btn_rect();
            let ccx = (cr.left + cr.right) * 0.5;
            let ccy = (cr.top + cr.bottom) * 0.5;
            let cbg = if self.hover_close {
                D2D1_COLOR_F {
                    r: 0.85,
                    g: 0.24,
                    b: 0.26,
                    a: 0.92,
                }
            } else {
                D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.10,
                }
            };
            if let Ok(cb) = rt.CreateSolidColorBrush(&cbg, None) {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: ccx, y: ccy },
                        radiusX: 12.0,
                        radiusY: 12.0,
                    },
                    &cb,
                );
            }
            if let Ok(wb) = &white_b {
                let d = 4.2;
                rt.DrawLine(
                    D2D_POINT_2F { x: ccx - d, y: ccy - d },
                    D2D_POINT_2F { x: ccx + d, y: ccy + d },
                    wb,
                    1.6,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: ccx + d, y: ccy - d },
                    D2D_POINT_2F { x: ccx - d, y: ccy + d },
                    wb,
                    1.6,
                    None,
                );
            }

            // 5. 4 Segmented Pill Tabs (Dock | Pillola | Effetti | Sistema)
            if let Ok(cb) = &card_bg {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: ox + 16.0,
                            top: oy + 54.0,
                            right: ox + pw - 16.0,
                            bottom: oy + 94.0,
                        },
                        radiusX: 20.0,
                        radiusY: 20.0,
                    },
                    cb,
                );
            }
            for (i, tab, lbl) in [
                (0, SettingsTab::Dock, "Dock"),
                (1, SettingsTab::Pillola, "Pillola"),
                (2, SettingsTab::Start, "Start"),
                (3, SettingsTab::Radiale, "Radiale"),
                (4, SettingsTab::Effetti, "Effetti"),
                (5, SettingsTab::Sistema, "Sistema"),
            ] {
                let tr = Self::tab_rect(i);
                let active = self.tab == tab;
                if active {
                    if let Ok(ab) = &accent_b {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: tr,
                                radiusX: 16.0,
                                radiusY: 16.0,
                            },
                            ab,
                        );
                    }
                }
                let text_b = if active {
                    if accent_is_light { &dark_b } else { &white_b }
                } else {
                    &muted_b
                };
                if let Ok(tb) = text_b {
                    let lw: Vec<u16> = OsStr::new(lbl).encode_wide().collect();
                    rt.DrawText(
                        &lw,
                        &self.center_fmt,
                        &tr,
                        tb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            // 6. Scrollable Content Viewport (clipped cleanly!)
            let vp_top = oy + CONTENT_TOP_OFF;
            let vp_bot = oy + CONTENT_BOT_OFF;
            rt.PushAxisAlignedClip(
                &D2D_RECT_F {
                    left: ox + 4.0,
                    top: vp_top,
                    right: ox + pw - 4.0,
                    bottom: vp_bot,
                },
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );

            // Helper: draw grouped card (y relative to base_y)
            let draw_card = |top_off: f32, bot_off: f32| {
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: ox + 18.0,
                        top: base_y + top_off,
                        right: ox + pw - 22.0,
                        bottom: base_y + bot_off,
                    },
                    radiusX: 16.0,
                    radiusY: 16.0,
                };
                if let Ok(cb) = &card_bg {
                    rt.FillRoundedRectangle(&rr, cb);
                }
                if let Ok(bd) = &card_border {
                    rt.DrawRoundedRectangle(&rr, bd, 1.0, None);
                }
            };

            let draw_section = |text: &str, top_off: f32| {
                if let Ok(mb) = &muted_b {
                    let w: Vec<u16> = OsStr::new(text).encode_wide().collect();
                    rt.DrawText(
                        &w,
                        &self.section_fmt,
                        &D2D_RECT_F {
                            left: ox + 32.0,
                            top: base_y + top_off,
                            right: ox + pw - 36.0,
                            bottom: base_y + top_off + 20.0,
                        },
                        mb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            };

            let draw_toggle = |tr: D2D_RECT_F, on: bool| {
                let h = tr.bottom - tr.top;
                let rr = D2D1_ROUNDED_RECT {
                    rect: tr,
                    radiusX: h * 0.5,
                    radiusY: h * 0.5,
                };
                if on {
                    if let Ok(ab) = &accent_b {
                        rt.FillRoundedRectangle(&rr, ab);
                    }
                } else if let Ok(tb) = &track_b {
                    rt.FillRoundedRectangle(&rr, tb);
                }
                let kx = if on {
                    tr.right - h * 0.5
                } else {
                    tr.left + h * 0.5
                };
                let knob_b = if on && accent_is_light {
                    &dark_b
                } else {
                    &white_b
                };
                if let Ok(kb) = knob_b {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: kx,
                                y: (tr.top + tr.bottom) * 0.5,
                            },
                            radiusX: h * 0.37,
                            radiusY: h * 0.37,
                        },
                        kb,
                    );
                }
            };

            let draw_toggle_row = |show_div: bool, row_y_off: f32, title: &str, desc: &str, on: bool| {
                let mut tr = Self::toggle_rect_at(row_y_off);
                tr.top -= scroll;
                tr.bottom -= scroll;
                let row_top = tr.top - 10.0;
                let has_desc = !desc.is_empty();
                if show_div {
                    if let Ok(bd) = &card_border {
                        rt.DrawLine(
                            D2D_POINT_2F {
                                x: ox + 30.0,
                                y: row_top - 1.0,
                            },
                            D2D_POINT_2F {
                                x: ox + pw - 34.0,
                                y: row_top - 1.0,
                            },
                            bd,
                            1.0,
                            None,
                        );
                    }
                }
                if let Ok(wb) = &white_b {
                    let tw: Vec<u16> = OsStr::new(title).encode_wide().collect();
                    let (t_top, t_bot) = if has_desc {
                        (row_top + 4.0, row_top + 24.0)
                    } else {
                        (tr.top - 2.0, tr.bottom + 2.0)
                    };
                    rt.DrawText(
                        &tw,
                        &self.label_fmt,
                        &D2D_RECT_F {
                            left: ox + 32.0,
                            top: t_top,
                            right: tr.left - 12.0,
                            bottom: t_bot,
                        },
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                if has_desc {
                    if let Ok(mb) = &muted_b {
                        let dw: Vec<u16> = OsStr::new(desc).encode_wide().collect();
                        rt.DrawText(
                            &dw,
                            &self.desc_fmt,
                            &D2D_RECT_F {
                                left: ox + 32.0,
                                top: row_top + 24.0,
                                right: tr.left - 12.0,
                                bottom: row_top + 42.0,
                            },
                            mb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
                draw_toggle(tr, on);
            };

            let draw_seg_row = |y_off: f32, items: &[(&str, bool)]| {
                let n = items.len();
                for (i, (lbl, active)) in items.iter().enumerate() {
                    let mut br = Self::seg_btn_rect(y_off, n, i);
                    br.top -= scroll;
                    br.bottom -= scroll;
                    let rr = D2D1_ROUNDED_RECT {
                        rect: br,
                        radiusX: 16.0,
                        radiusY: 16.0,
                    };
                    if *active {
                        if let Ok(ab) = &accent_b {
                            rt.FillRoundedRectangle(&rr, ab);
                        }
                    } else if let Ok(tb) = &track_b {
                        rt.FillRoundedRectangle(&rr, tb);
                    }
                    let tb = if *active {
                        if accent_is_light { &dark_b } else { &white_b }
                    } else {
                        &white_b
                    };
                    if let Ok(b) = tb {
                        let lw: Vec<u16> = OsStr::new(lbl).encode_wide().collect();
                        rt.DrawText(
                            &lw,
                            &self.center_fmt,
                            &br,
                            b,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
            };

            let draw_bg_picker = |y_off: f32, current: BackgroundStyle| {
                for (i, &style) in BackgroundStyle::ALL.iter().enumerate() {
                    let mut sr = Self::bg_style_rect(y_off, i);
                    sr.top -= scroll;
                    sr.bottom -= scroll;
                    let selected = style == current;
                    let rr = D2D1_ROUNDED_RECT {
                        rect: sr,
                        radiusX: 12.0,
                        radiusY: 12.0,
                    };
                    if selected {
                        if let Ok(tb) = &track_b {
                            rt.FillRoundedRectangle(&rr, tb);
                        }
                        if let Ok(ab) = &accent_b {
                            rt.DrawRoundedRectangle(&rr, ab, 1.4, None);
                        }
                    } else if let Ok(bd) = &card_border {
                        rt.DrawRoundedRectangle(&rr, bd, 1.0, None);
                    }
                    let cx = (sr.left + sr.right) * 0.5;
                    let cy = sr.top + 22.0;
                    let (cr, cg, cb_v) = style.swatch_rgb();
                    if let Ok(sb) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: cr,
                            g: cg,
                            b: cb_v,
                            a: 0.96,
                        },
                        None,
                    ) {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: cx - 19.0,
                                    top: cy - 8.5,
                                    right: cx + 19.0,
                                    bottom: cy + 8.5,
                                },
                                radiusX: 8.5,
                                radiusY: 8.5,
                            },
                            &sb,
                        );
                    }
                    if let Ok(wb) = &white_b {
                        rt.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: cx - 19.0,
                                    top: cy - 8.5,
                                    right: cx + 19.0,
                                    bottom: cy + 8.5,
                                },
                                radiusX: 8.5,
                                radiusY: 8.5,
                            },
                            wb,
                            1.0,
                            None,
                        );
                    }
                    if let Ok(tb) = if selected { &white_b } else { &muted_b } {
                        let lw: Vec<u16> = OsStr::new(style.label()).encode_wide().collect();
                        rt.DrawText(
                            &lw,
                            &self.val_fmt,
                            &D2D_RECT_F {
                                left: sr.left + 2.0,
                                top: sr.bottom - 22.0,
                                right: sr.right - 2.0,
                                bottom: sr.bottom - 3.0,
                            },
                            tb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
            };

            match self.tab {
                SettingsTab::Dock => {
                    // Card 1: Dimensioni
                    draw_card(4.0, 322.0);
                    draw_section("Dimensioni", 12.0);

                    // Card 2: Sfondo (Tinta unita / Sfumato SX -> DX + 2x5 grid)
                    draw_card(334.0, 546.0);
                    draw_section("Sfondo", 342.0);
                    let dock_grad = self.config.appearance.bg_style_end.is_some();
                    draw_seg_row(
                        368.0,
                        &[
                            ("Tinta unita", !dock_grad),
                            ("Sinistra (SX)", dock_grad && !self.dock_bg_edit_right),
                            ("Destra (DX)", dock_grad && self.dock_bg_edit_right),
                        ],
                    );
                    let dock_active_swatch = if dock_grad && self.dock_bg_edit_right {
                        self.config
                            .appearance
                            .bg_style_end
                            .unwrap_or(self.config.appearance.bg_style)
                    } else {
                        self.config.appearance.bg_style
                    };
                    draw_bg_picker(412.0, dock_active_swatch);

                    // Card 3: Indicatore
                    draw_card(558.0, 638.0);
                    draw_section("Indicatore", 565.0);
                    let ind = self.config.appearance.indicator_style;
                    draw_seg_row(
                        588.0,
                        &[
                            ("Puntino", ind == IndicatorStyle::Dot),
                            ("Barretta", ind == IndicatorStyle::Bar),
                            ("Bagliore", ind == IndicatorStyle::Glow),
                        ],
                    );

                    // Card 4: Visibilità e Click
                    draw_card(650.0, 864.0);
                    draw_section("Visibilità", 657.0);
                    let ah = self.config.behavior.auto_hide_mode;
                    draw_seg_row(
                        678.0,
                        &[
                            ("Auto-hide", ah == AutoHideMode::AlwaysHide),
                            ("Smart", ah == AutoHideMode::Smart),
                            ("Fisso", ah == AutoHideMode::AlwaysVisible),
                        ],
                    );
                    draw_section("Click su app aperta", 790.0);
                    let ca = self.config.behavior.click_action;
                    draw_seg_row(
                        814.0,
                        &[
                            ("Minimizza", ca == DockClickAction::Minimize),
                            ("Nuova finestra", ca == DockClickAction::NewWindow),
                        ],
                    );

                    // Card 5: Effetti dock
                    draw_card(876.0, 1036.0);
                    draw_toggle_row(
                        false,
                        886.0,
                        "Rimbalzo apertura",
                        "",
                        self.config.appearance.bounce_enabled,
                    );
                    draw_toggle_row(
                        true,
                        934.0,
                        "Bagliore cursore",
                        "",
                        self.config.appearance.cursor_glow_enabled,
                    );
                    draw_toggle_row(
                        true,
                        982.0,
                        "Anteprima finestre",
                        "",
                        self.config.appearance.hover_preview_enabled,
                    );
                }
                SettingsTab::Pillola => {
                    // Card 1: Generale & Posizione
                    draw_card(4.0, 134.0);
                    draw_toggle_row(
                        false,
                        10.0,
                        "Pillola superiore",
                        "",
                        self.config.top_island.enabled,
                    );
                    draw_section("Posizione", 62.0);
                    let pos = self.config.top_island.position;
                    draw_seg_row(
                        86.0,
                        &[
                            ("Sinistra", pos == TopIslandPosition::Left),
                            ("Centro", pos == TopIslandPosition::Center),
                            ("Destra", pos == TopIslandPosition::Right),
                        ],
                    );

                    // Card 2: Visibilità
                    draw_card(146.0, 224.0);
                    draw_section("Visibilità", 153.0);
                    let tm = self.config.top_island.mode;
                    draw_seg_row(
                        176.0,
                        &[
                            ("Compatta", tm == TopIslandMode::CompactClock),
                            ("Intera", tm == TopIslandMode::AlwaysFull),
                            ("Auto-hide", tm == TopIslandMode::FullAutoHide),
                        ],
                    );

                    // Card 3: Orologio
                    draw_card(236.0, 364.0);
                    draw_section("Orologio", 243.0);
                    let cf = self.config.top_island.clock_format;
                    draw_seg_row(
                        266.0,
                        &[
                            ("24h + Data", cf == ClockFormat::Full24h),
                            ("12h + Data", cf == ClockFormat::Full12h),
                            ("Solo ora", cf == ClockFormat::TimeOnly24h),
                        ],
                    );
                    draw_toggle_row(
                        false,
                        312.0,
                        "Secondi",
                        "",
                        self.config.top_island.show_seconds,
                    );

                    // Card 4: Elementi
                    draw_card(376.0, 888.0);
                    draw_toggle_row(
                        false,
                        384.0,
                        "Batteria",
                        "",
                        self.config.top_island.show_battery,
                    );
                    draw_toggle_row(
                        true,
                        432.0,
                        "Percentuale batteria",
                        "",
                        self.config.top_island.show_battery_pct,
                    );
                    draw_toggle_row(
                        true,
                        480.0,
                        "Volume",
                        "",
                        self.config.top_island.show_volume,
                    );
                    draw_toggle_row(
                        true,
                        528.0,
                        "App in background",
                        "",
                        self.config.top_island.show_tray_btn,
                    );
                    draw_toggle_row(
                        true,
                        576.0,
                        "Monitor risorse",
                        "",
                        self.config.top_island.show_sys_monitor,
                    );
                    draw_toggle_row(
                        true,
                        624.0,
                        "Meteo",
                        "",
                        self.config.top_island.show_weather,
                    );
                    draw_toggle_row(
                        true,
                        672.0,
                        "Freccia riduci (^)",
                        "",
                        self.config.top_island.show_collapse_btn,
                    );
                    draw_toggle_row(
                        true,
                        720.0,
                        "Timer / Pomodoro",
                        "",
                        self.config.top_island.show_timer_btn,
                    );
                    draw_section("App in background", 772.0);
                    let ts = self.config.top_island.tray_expand_style;
                    draw_seg_row(
                        794.0,
                        &[
                            ("Orizzontale", ts == TrayExpandStyle::Horizontal),
                            ("Verticale", ts == TrayExpandStyle::Vertical),
                        ],
                    );
                    let tp = self.config.top_island.tray_position;
                    draw_seg_row(
                        840.0,
                        &[
                            ("Sinistra", tp == TrayPosition::Left),
                            ("Destra", tp == TrayPosition::Right),
                        ],
                    );

                    // Card 5: Aspetto (Tinta unita / Sfumato SX -> DX + 2x5 Sfondo grid)
                    draw_card(900.0, 1230.0);
                    draw_section("Aspetto", 907.0);
                    draw_section("Sfondo", 1026.0);
                    let top_grad = self.config.top_island.bg_style_end.is_some();
                    draw_seg_row(
                        1050.0,
                        &[
                            ("Tinta unita", !top_grad),
                            ("Sinistra (SX)", top_grad && !self.top_bg_edit_right),
                            ("Destra (DX)", top_grad && self.top_bg_edit_right),
                        ],
                    );
                    let top_active_swatch = if top_grad && self.top_bg_edit_right {
                        self.config
                            .top_island
                            .bg_style_end
                            .unwrap_or(self.config.top_island.bg_style)
                    } else {
                        self.config.top_island.bg_style
                    };
                    draw_bg_picker(1094.0, top_active_swatch);

                    // Card 6: Notifiche Windows nella Pillola
                    draw_card(1242.0, 1526.0);
                    draw_section("Notifiche Windows", 1250.0);
                    draw_toggle_row(
                        false,
                        1268.0,
                        "Mostra notifiche nella Pillola",
                        "Intercetta i toast di Windows 11",
                        self.config.top_island.show_win_notifications,
                    );
                    draw_toggle_row(
                        true,
                        1316.0,
                        "Mostra anteprima testo",
                        "",
                        self.config.top_island.notif_show_body,
                    );
                    draw_toggle_row(
                        true,
                        1364.0,
                        "Nascondi toast nativo Windows",
                        "",
                        self.config.top_island.notif_hide_native_toast,
                    );
                    draw_seg_row(1476.0, &[("Invia notifica di test nella Pillola", false)]);

                    // Card 7: Live Lyrics (LRCLIB)
                    draw_card(1538.0, 1664.0);
                    draw_section("Live Lyrics", 1546.0);
                    draw_toggle_row(
                        false,
                        1564.0,
                        "Testi nella Pillola superiore",
                        "Mostra la riga sincronizzata in riproduzione",
                        self.config.top_island.show_live_lyrics,
                    );
                    draw_toggle_row(
                        true,
                        1612.0,
                        "Testi nella Music Card",
                        "Vista sincronizzata a 3 righe sulla card",
                        self.config.appearance.music_card_lyrics,
                    );

                    // Card 8: Stile Notch (Classic vs PixelPerch) + dimensioni e layout info
                    draw_card(1676.0, 1938.0);
                    draw_section("Stile Notch", 1684.0);
                    let ns = self.config.top_island.notch_style;
                    draw_seg_row(
                        1712.0,
                        &[
                            ("Classic", ns == NotchStyle::Classic),
                            ("PixelPerch", ns == NotchStyle::PixelPerch),
                        ],
                    );
                    draw_section("Posizione Ora, Data e Meteo", 1804.0);
                    let hl = self.config.top_island.perch_header_layout;
                    draw_seg_row(
                        1832.0,
                        &[
                            ("Standard", hl == PerchHeaderLayout::Standard),
                            ("Centrato", hl == PerchHeaderLayout::Centered),
                            ("Invertito", hl == PerchHeaderLayout::Reversed),
                        ],
                    );
                    draw_toggle_row(
                        true,
                        1880.0,
                        "Barra azioni rapide",
                        "Controlli, Calendario, Meteo, Timer, Note",
                        self.config.top_island.perch_show_quick_bar,
                    );
                }
                SettingsTab::Start => {
                    // Card 1: Generale Start
                    draw_card(4.0, 160.0);
                    draw_toggle_row(
                        false,
                        14.0,
                        "Tasto Windows sul Dock",
                        "",
                        self.config.start_menu.show_dock_button,
                    );
                    draw_toggle_row(
                        true,
                        62.0,
                        "Usa PillStart",
                        "",
                        self.config.start_menu.use_custom_start,
                    );
                    draw_toggle_row(
                        true,
                        110.0,
                        "Intercetta tasto Win",
                        "",
                        self.config.start_menu.intercept_win_key,
                    );

                    // Card 2: Dimensioni
                    draw_card(172.0, 346.0);
                    draw_section("Dimensioni", 179.0);

                    // Card 3: Sfondo
                    draw_card(358.0, 570.0);
                    draw_section("Sfondo", 366.0);
                    let sm_grad = self.config.start_menu.bg_style_end.is_some();
                    draw_seg_row(
                        392.0,
                        &[
                            ("Tinta unita", !sm_grad),
                            ("Sinistra (SX)", sm_grad && !self.start_bg_edit_right),
                            ("Destra (DX)", sm_grad && self.start_bg_edit_right),
                        ],
                    );
                    let sm_swatch = if sm_grad && self.start_bg_edit_right {
                        self.config
                            .start_menu
                            .bg_style_end
                            .unwrap_or(self.config.start_menu.bg_style)
                    } else {
                        self.config.start_menu.bg_style
                    };
                    draw_bg_picker(436.0, sm_swatch);

                    // Card 4: Layout
                    draw_card(582.0, 860.0);
                    draw_section("Colonne Preferiti", 590.0);
                    let cols = self.config.start_menu.pinned_cols;
                    draw_seg_row(
                        614.0,
                        &[("4", cols == 4), ("5", cols == 5), ("6", cols == 6)],
                    );
                    draw_toggle_row(
                        false,
                        664.0,
                        "Barra di ricerca",
                        "",
                        self.config.start_menu.show_search,
                    );
                    draw_toggle_row(
                        true,
                        712.0,
                        "Preferiti",
                        "",
                        self.config.start_menu.show_pinned,
                    );
                    draw_toggle_row(
                        true,
                        760.0,
                        "Tutte le app",
                        "",
                        self.config.start_menu.show_all_apps,
                    );
                    draw_toggle_row(
                        true,
                        808.0,
                        "Utente & alimentazione",
                        "",
                        self.config.start_menu.show_footer,
                    );
                }
                SettingsTab::Radiale => {
                    // Card 1: Enable Radial Menu
                    draw_card(4.0, 68.0);
                    draw_toggle_row(
                        false,
                        12.0,
                        "Menu radiale",
                        "Click rotella sul desktop",
                        self.config.radial_menu.enabled,
                    );

                    // Card 2: Customize all 6 slices
                    draw_card(80.0, 440.0);
                    draw_section("Spicchi", 88.0);
                    let pos_labels = [
                        "12h",
                        "2h",
                        "4h",
                        "6h",
                        "8h",
                        "10h",
                    ];
                    for (i, pos_lbl) in pos_labels.iter().enumerate() {
                        let mut pr = Self::radial_prev_rect(i);
                        let mut nr = Self::radial_next_rect(i);
                        let mut br = Self::radial_browse_rect(i);
                        pr.top -= scroll;
                        pr.bottom -= scroll;
                        nr.top -= scroll;
                        nr.bottom -= scroll;
                        br.top -= scroll;
                        br.bottom -= scroll;
                        if i > 0 {
                            if let Ok(bd) = &card_border {
                                rt.DrawLine(
                                    D2D_POINT_2F {
                                        x: ox + 30.0,
                                        y: pr.top - 12.0,
                                    },
                                    D2D_POINT_2F {
                                        x: ox + pw - 34.0,
                                        y: pr.top - 12.0,
                                    },
                                    bd,
                                    1.0,
                                    None,
                                );
                            }
                        }
                        if let Ok(wb) = &white_b {
                            let pl: Vec<u16> = OsStr::new(pos_lbl).encode_wide().collect();
                            rt.DrawText(
                                &pl,
                                &self.label_fmt,
                                &D2D_RECT_F {
                                    left: ox + 32.0,
                                    top: pr.top,
                                    right: pr.left - 8.0,
                                    bottom: pr.bottom,
                                },
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        // Prev `‹` and Next `›` buttons
                        for (r, arrow) in [(pr, "‹"), (nr, "›")] {
                            if let Ok(tb) = &track_b {
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: r,
                                        radiusX: 11.0,
                                        radiusY: 11.0,
                                    },
                                    tb,
                                );
                            }
                            if let Ok(wb) = &white_b {
                                let aw: Vec<u16> = OsStr::new(arrow).encode_wide().collect();
                                rt.DrawText(
                                    &aw,
                                    &self.center_fmt,
                                    &r,
                                    wb,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                        }
                        // Current action / custom app label badge between ‹ and ›
                        let act_r = D2D_RECT_F {
                            left: pr.right + 4.0,
                            top: pr.top,
                            right: nr.left - 4.0,
                            bottom: pr.bottom,
                        };
                        let is_custom = self.config.radial_menu.slices[i].custom_path.is_some();
                        if let Ok(cb) = &card_bg {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: act_r,
                                    radiusX: 11.0,
                                    radiusY: 11.0,
                                },
                                cb,
                            );
                        }
                        if is_custom {
                            if let Ok(ab) = &accent_b {
                                rt.DrawRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: act_r,
                                        radiusX: 11.0,
                                        radiusY: 11.0,
                                    },
                                    ab,
                                    1.2,
                                    None,
                                );
                            }
                        }
                        if let Ok(wb) = &white_b {
                            let disp = self.config.radial_menu.slices[i].display_label();
                            let al: Vec<u16> = OsStr::new(&disp).encode_wide().collect();
                            rt.DrawText(
                                &al,
                                &self.val_fmt,
                                &act_r,
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        // `Sfoglia` button to pick any custom .exe / .lnk / file
                        if let Ok(tb) = &track_b {
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: br,
                                    radiusX: 11.0,
                                    radiusY: 11.0,
                                },
                                tb,
                            );
                        }
                        if let Ok(wb) = &white_b {
                            let sw: Vec<u16> = OsStr::new("Sfoglia").encode_wide().collect();
                            rt.DrawText(
                                &sw,
                                &self.val_fmt,
                                &br,
                                wb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }

                    // Dedicated Reset Button for Radial Menu
                    let mut rr = Self::radial_reset_rect();
                    rr.top -= scroll;
                    rr.bottom -= scroll;
                    if let Ok(tb) = &track_b {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: rr,
                                radiusX: 16.0,
                                radiusY: 16.0,
                            },
                            tb,
                        );
                    }
                    if let Ok(wb) = &white_b {
                        let rw: Vec<u16> = OsStr::new("Ripristina")
                            .encode_wide()
                            .collect();
                        rt.DrawText(
                            &rw,
                            &self.center_fmt,
                            &rr,
                            wb,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
                SettingsTab::Effetti => {
                    // Card 1: Temi
                    draw_card(4.0, 88.0);
                    draw_section("Temi rapidi", 12.0);
                    draw_seg_row(
                        40.0,
                        &[
                            (ThemePreset::ObsidianMinimal.label(), false),
                            (ThemePreset::IceNord.label(), false),
                            (ThemePreset::NeonViolet.label(), false),
                            (ThemePreset::LiquidGlass.label(), false),
                        ],
                    );

                    // Card 2: Musica
                    draw_card(100.0, 294.0);
                    draw_section("Musica", 107.0);
                    draw_toggle_row(
                        false,
                        126.0,
                        "Modulo musica",
                        "",
                        self.config.appearance.show_music_pill,
                    );
                    draw_section("Posizione", 174.0);
                    let mp = self.config.music_card.position;
                    draw_seg_row(
                        198.0,
                        &[
                            ("Dock SX", mp == MusicPosition::DockLeft),
                            ("Dock DX", mp == MusicPosition::DockRight),
                            ("Flottante", mp == MusicPosition::Floating),
                        ],
                    );
                    let mc_corner = self.config.music_card.corner;
                    let is_float = mp == MusicPosition::Floating;
                    draw_seg_row(
                        244.0,
                        &[
                            ("Alto SX", is_float && mc_corner == MusicCardCorner::TopLeft),
                            ("Alto DX", is_float && mc_corner == MusicCardCorner::TopRight),
                            (
                                "Basso SX",
                                is_float && mc_corner == MusicCardCorner::BottomLeft,
                            ),
                            (
                                "Basso DX",
                                is_float && mc_corner == MusicCardCorner::BottomRight,
                            ),
                        ],
                    );

                    // Card 3: Effetti & Moduli
                    draw_card(306.0, 684.0);
                    draw_toggle_row(
                        false,
                        316.0,
                        "OSD Volume & Luminosità",
                        "",
                        self.config.appearance.show_osd,
                    );
                    draw_toggle_row(
                        true,
                        364.0,
                        "Magnification",
                        "",
                        self.config.appearance.magnification_enabled,
                    );
                    draw_toggle_row(
                        true,
                        412.0,
                        "Ferrofluid musica",
                        "",
                        self.config.appearance.audio_visualizer_enabled,
                    );
                    draw_toggle_row(
                        true,
                        460.0,
                        "Eventi pillola",
                        "",
                        self.config.appearance.island_events_enabled,
                    );

                    // Card 4: Bordo finestra
                    draw_card(696.0, 936.0);
                    draw_section("Bordo finestra", 703.0);
                    draw_toggle_row(
                        false,
                        716.0,
                        "Bordo attivo",
                        "",
                        self.config.appearance.active_window_border,
                    );
                    draw_toggle_row(
                        true,
                        764.0,
                        "Gradiente Aurora",
                        "",
                        self.config.appearance.border_aurora,
                    );

                    // Card 5: Focus Dimmer
                    draw_card(948.0, 1076.0);
                    draw_section("Focus Dimmer", 955.0);
                    draw_toggle_row(
                        false,
                        968.0,
                        "Oscura sfondo",
                        "",
                        self.config.appearance.focus_dimmer_enabled,
                    );

                    // Card 6: Colore accento
                    draw_card(1088.0, 1234.0);
                    draw_section("Colore accento", 1104.0);
                    let names = ["Ghiaccio", "Blu", "Viola", "Smeraldo", "Ambra", "Rosa"];
                    for (i, &color) in AccentColor::ALL.iter().enumerate() {
                        let mut sr = Self::swatch_rect(i);
                        sr.top -= scroll;
                        sr.bottom -= scroll;
                        let selected = color == self.config.appearance.accent_color;
                        if selected {
                            if let Ok(tb) = &track_b {
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: sr,
                                        radiusX: 12.0,
                                        radiusY: 12.0,
                                    },
                                    tb,
                                );
                            }
                        }
                        let cx = (sr.left + sr.right) * 0.5;
                        let cy = sr.top + 22.0;
                        let (cr, cg, cb_v) = color.rgb();
                        if let Ok(sb) = rt.CreateSolidColorBrush(
                            &D2D1_COLOR_F {
                                r: cr,
                                g: cg,
                                b: cb_v,
                                a: 0.98,
                            },
                            None,
                        ) {
                            rt.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: D2D_POINT_2F { x: cx, y: cy },
                                    radiusX: 11.0,
                                    radiusY: 11.0,
                                },
                                &sb,
                            );
                        }
                        if selected {
                            if let Ok(wb) = &white_b {
                                rt.DrawEllipse(
                                    &D2D1_ELLIPSE {
                                        point: D2D_POINT_2F { x: cx, y: cy },
                                        radiusX: 14.0,
                                        radiusY: 14.0,
                                    },
                                    wb,
                                    1.6,
                                    None,
                                );
                            }
                        }
                        if let Ok(tb) = if selected { &white_b } else { &muted_b } {
                            let nw: Vec<u16> = OsStr::new(names[i]).encode_wide().collect();
                            rt.DrawText(
                                &nw,
                                &self.val_fmt,
                                &D2D_RECT_F {
                                    left: sr.left,
                                    top: sr.bottom - 20.0,
                                    right: sr.right,
                                    bottom: sr.bottom - 2.0,
                                },
                                tb,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }

                    // Card 7: Timer
                    draw_card(1246.0, 1406.0);
                    draw_section("Timer", 1254.0);
                    draw_toggle_row(
                        false,
                        1272.0,
                        "Suono fine timer",
                        "",
                        self.config.top_island.timer_sound,
                    );
                    draw_section("Preset rapidi", 1322.0);
                    let tp = self.config.top_island.timer_presets;
                    draw_seg_row(
                        1346.0,
                        &[
                            ("5 / 15 / 25m", tp == [5, 15, 25]),
                            ("10 / 20 / 45m", tp == [10, 20, 45]),
                            ("15 / 30 / 60m", tp == [15, 30, 60]),
                        ],
                    );

                    // Card 8: Note desktop
                    draw_card(1418.0, 1816.0);
                    draw_section("Note desktop", 1426.0);
                    draw_toggle_row(
                        false,
                        1444.0,
                        "Note rapide",
                        "Ctrl + click destro sul desktop",
                        self.config.sticky_note.enabled,
                    );
                    draw_toggle_row(
                        true,
                        1492.0,
                        "Sempre in primo piano",
                        "",
                        self.config.sticky_note.always_on_top,
                    );
                    draw_toggle_row(
                        true,
                        1540.0,
                        "Blocca posizione",
                        "",
                        self.config.sticky_note.locked,
                    );

                    // Card 9: Accento dinamico dal Wallpaper (Material You)
                    draw_card(1828.0, 2062.0);
                    draw_section("Accento dinamico (Wallpaper)", 1836.0);
                    draw_toggle_row(
                        false,
                        1854.0,
                        "Colore accento dallo sfondo",
                        "Estrae il colore dominante stile Material You",
                        self.config.appearance.wallpaper_accent_enabled,
                    );
                    draw_toggle_row(
                        true,
                        1902.0,
                        "Aggiornamento automatico",
                        "",
                        self.config.appearance.wallpaper_accent_auto_refresh,
                    );
                    draw_seg_row(2012.0, &[("Aggiorna colore dallo sfondo ora", false)]);

                    // Card 10: Alt+Tab in Vetro (DWM)
                    draw_card(2074.0, 2680.0);
                    draw_section("Alt+Tab (Switcher finestre)", 2082.0);
                    draw_seg_row(
                        2104.0,
                        &[
                            ("PillDock Glass", self.config.alt_tab.enabled),
                            ("Windows nativo", !self.config.alt_tab.enabled),
                        ],
                    );
                    draw_toggle_row(
                        true,
                        2148.0,
                        "Anteprime live DWM",
                        "",
                        self.config.alt_tab.live_previews,
                    );
                    draw_toggle_row(
                        true,
                        2196.0,
                        "Pulsante chiudi (×) sulle card",
                        "",
                        self.config.alt_tab.show_close_btn,
                    );
                    draw_section("Stile switcher", 2248.0);
                    let ats = self.config.alt_tab.style;
                    draw_seg_row(
                        2272.0,
                        &[
                            ("Griglia", ats == AltTabStyle::Grid),
                            ("Panorama", ats == AltTabStyle::Panorama),
                            ("Helix", ats == AltTabStyle::Helix),
                        ],
                    );
                    draw_section("Colonne griglia", 2314.0);
                    let ac = self.config.alt_tab.max_columns;
                    draw_seg_row(
                        2336.0,
                        &[
                            ("3 colonne", ac == 3),
                            ("4 colonne", ac == 4),
                            ("5 colonne", ac == 5),
                        ],
                    );
                    draw_section("Sfondo Alt+Tab", 2502.0);
                    draw_bg_picker(2526.0, self.config.alt_tab.bg_style);
                }
                SettingsTab::Sistema => {
                    draw_card(4.0, 180.0);
                    draw_toggle_row(
                        false,
                        14.0,
                        "Nascondi taskbar Windows",
                        "Ripristino: Ctrl+Alt+Shift+R",
                        self.config.behavior.hide_native_taskbar,
                    );
                    draw_toggle_row(
                        true,
                        74.0,
                        "Modalità gioco",
                        "",
                        self.config.behavior.hide_on_fullscreen,
                    );
                    draw_toggle_row(
                        true,
                        122.0,
                        "Avvia con Windows",
                        "",
                        self.autostart,
                    );
                }
            }

            // 7. Render all active sliders on the current tab (shifted by -scroll)
            for (id, label, val_str, frac) in &sliders {
                let mut tr = Self::slider_track_rect(*id);
                tr.top -= scroll;
                tr.bottom -= scroll;
                let label_top = tr.top - 29.0;

                if let Ok(wb) = &white_b {
                    let lw: Vec<u16> = OsStr::new(label).encode_wide().collect();
                    rt.DrawText(
                        &lw,
                        &self.label_fmt,
                        &D2D_RECT_F {
                            left: tr.left,
                            top: label_top,
                            right: tr.right - 74.0,
                            bottom: tr.top - 6.0,
                        },
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                let badge_r = D2D_RECT_F {
                    left: tr.right - 64.0,
                    top: label_top,
                    right: tr.right,
                    bottom: tr.top - 6.0,
                };
                if let Ok(tb) = &track_b {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: badge_r,
                            radiusX: 9.0,
                            radiusY: 9.0,
                        },
                        tb,
                    );
                }
                if let Ok(wb) = &white_b {
                    let vw: Vec<u16> = OsStr::new(val_str).encode_wide().collect();
                    rt.DrawText(
                        &vw,
                        &self.val_fmt,
                        &badge_r,
                        wb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                if let Ok(tb) = &track_b {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: tr,
                            radiusX: 3.5,
                            radiusY: 3.5,
                        },
                        tb,
                    );
                }
                let knob_x = tr.left + (tr.right - tr.left) * (*frac);
                if let Ok(ab) = &accent_b {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: tr.left,
                                top: tr.top,
                                right: knob_x.max(tr.left + 4.0),
                                bottom: tr.bottom,
                            },
                            radiusX: 3.5,
                            radiusY: 3.5,
                        },
                        ab,
                    );
                }
                if let Ok(wb) = &white_b {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: knob_x,
                                y: (tr.top + tr.bottom) * 0.5,
                            },
                            radiusX: 7.5,
                            radiusY: 7.5,
                        },
                        wb,
                    );
                }
            }

            rt.PopAxisAlignedClip();

            // 8. Sleek thin scrollbar indicator when tab is scrollable
            if max_s > 0.0 {
                let total_h = Self::content_height(self.tab);
                let track_h = VIEWPORT_H - 16.0;
                let thumb_h = (track_h * (VIEWPORT_H / total_h)).clamp(36.0, track_h);
                let thumb_y = vp_top + 8.0 + (track_h - thumb_h) * (scroll / max_s);
                if let Ok(sb) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.24,
                    },
                    None,
                ) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: ox + pw - 11.0,
                                top: thumb_y,
                                right: ox + pw - 7.0,
                                bottom: thumb_y + thumb_h,
                            },
                            radiusX: 2.0,
                            radiusY: 2.0,
                        },
                        &sb,
                    );
                }
            }

            // 9. Fixed footer buttons on Sistema tab
            if self.tab == SettingsTab::Sistema {
                for (r, lbl) in [
                    (Self::reset_btn_rect(), "Ripristina predefiniti"),
                    (Self::json_btn_rect(), "Apri config.json"),
                ] {
                    if let Ok(tb) = &track_b {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: r,
                                radiusX: 16.0,
                                radiusY: 16.0,
                            },
                            tb,
                        );
                    }
                    if let Ok(wb) = &white_b {
                        let lw: Vec<u16> = OsStr::new(lbl).encode_wide().collect();
                        rt.DrawText(
                            &lw,
                            &self.center_fmt,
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
