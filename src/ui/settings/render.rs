use super::items::*;
use super::layout::*;
use super::*;
use windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush;

struct Palette {
    text: ID2D1SolidColorBrush,
    muted: ID2D1SolidColorBrush,
    disabled_text: ID2D1SolidColorBrush,
    disabled_muted: ID2D1SolidColorBrush,
    sidebar_bg: ID2D1SolidColorBrush,
    divider: ID2D1SolidColorBrush,
    card_bg: ID2D1SolidColorBrush,
    card_border: ID2D1SolidColorBrush,
    control_bg: ID2D1SolidColorBrush,
    control_hover: ID2D1SolidColorBrush,
    row_hover: ID2D1SolidColorBrush,
    accent: ID2D1SolidColorBrush,
    accent_soft: ID2D1SolidColorBrush,
    on_accent: ID2D1SolidColorBrush,
    knob: ID2D1SolidColorBrush,
    danger: ID2D1SolidColorBrush,
    danger_soft: ID2D1SolidColorBrush,
    white: ID2D1SolidColorBrush,
}

impl Palette {
    unsafe fn create(
        rt: &ID2D1DCRenderTarget,
        ar: f32,
        ag: f32,
        ab: f32,
        bg_is_light: bool,
        accent_is_light: bool,
    ) -> windows::core::Result<Self> {
        let mk = |r, g, b, a| rt.CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a }, None);
        let on_accent = if accent_is_light {
            mk(0.06, 0.07, 0.10, 0.98)?
        } else {
            mk(0.98, 0.99, 1.0, 0.98)?
        };
        if bg_is_light {
            Ok(Self {
                text: mk(0.08, 0.09, 0.12, 0.96)?,
                muted: mk(0.28, 0.31, 0.38, 0.92)?,
                disabled_text: mk(0.08, 0.09, 0.12, 0.40)?,
                disabled_muted: mk(0.28, 0.31, 0.38, 0.38)?,
                sidebar_bg: mk(0.0, 0.0, 0.0, 0.055)?,
                divider: mk(0.0, 0.0, 0.0, 0.09)?,
                card_bg: mk(1.0, 1.0, 1.0, 0.52)?,
                card_border: mk(0.0, 0.0, 0.0, 0.09)?,
                control_bg: mk(0.0, 0.0, 0.0, 0.09)?,
                control_hover: mk(0.0, 0.0, 0.0, 0.15)?,
                row_hover: mk(0.0, 0.0, 0.0, 0.04)?,
                accent: mk(ar, ag, ab, 0.98)?,
                accent_soft: mk(ar, ag, ab, 0.16)?,
                on_accent,
                knob: mk(1.0, 1.0, 1.0, 0.98)?,
                danger: mk(0.84, 0.22, 0.26, 0.96)?,
                danger_soft: mk(0.84, 0.22, 0.26, 0.16)?,
                white: mk(1.0, 1.0, 1.0, 0.98)?,
            })
        } else {
            Ok(Self {
                text: mk(0.96, 0.97, 1.0, 0.98)?,
                muted: mk(0.75, 0.79, 0.85, 0.90)?,
                disabled_text: mk(0.96, 0.97, 1.0, 0.38)?,
                disabled_muted: mk(0.75, 0.79, 0.85, 0.34)?,
                sidebar_bg: mk(0.0, 0.0, 0.0, 0.22)?,
                divider: mk(1.0, 1.0, 1.0, 0.08)?,
                card_bg: mk(1.0, 1.0, 1.0, 0.05)?,
                card_border: mk(1.0, 1.0, 1.0, 0.085)?,
                control_bg: mk(1.0, 1.0, 1.0, 0.11)?,
                control_hover: mk(1.0, 1.0, 1.0, 0.18)?,
                row_hover: mk(1.0, 1.0, 1.0, 0.04)?,
                accent: mk(ar, ag, ab, 0.96)?,
                accent_soft: mk(ar, ag, ab, 0.20)?,
                on_accent,
                knob: mk(0.98, 0.99, 1.0, 0.98)?,
                danger: mk(0.86, 0.26, 0.30, 0.95)?,
                danger_soft: mk(0.86, 0.26, 0.30, 0.22)?,
                white: mk(1.0, 1.0, 1.0, 0.98)?,
            })
        }
    }
}

impl SettingsWindow {
    pub(super) fn render(&mut self) {
        let win_w = self.panel_w + SHADOW_PAD * 2;
        let win_h = self.panel_h + SHADOW_PAD * 2;
        if self.surface.is_none() {
            self.surface = LayeredSurface::new(win_w, win_h).ok();
        }

        let layout = self.compute_layout();
        let max_s = (layout.total_height - self.viewport_h()).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, max_s);
        let scroll = self.scroll_y;

        {
            let Some(surf) = self.surface.as_mut() else {
                return;
            };
            surf.clear_transparent();
            if surf.bind(&self.rt).is_err() {
                return;
            }
        }

        let ox = SHADOW_PAD as f32;
        let oy = SHADOW_PAD as f32;
        let pw = self.panel_w as f32;
        let ph = self.panel_h as f32;
        let radius = 20.0;

        let (ar, ag, ab) = self.config.appearance.effective_accent().rgb();
        let accent_is_light = (0.299 * ar + 0.587 * ag + 0.114 * ab) > 0.62;

        let (c_top, c_mid, c_bot, b_top, b_bot, _, is_horiz) = self
            .config
            .top_island
            .bg_style
            .resolved_gradient(self.config.top_island.bg_style_end, 0.95);
        let mid_luma = 0.299 * c_mid[0] + 0.587 * c_mid[1] + 0.114 * c_mid[2];
        let bg_is_light = mid_luma > 0.54;

        unsafe {
            let rt = &self.rt;
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            // 1. Layered soft drop shadow
            for (spread, y_off, alpha) in [(10.0, 7.0, 0.12), (5.0, 4.0, 0.20), (1.5, 1.5, 0.28)] {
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

            // 2. Main background gradient
            let bg_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: c_top[0],
                        g: c_top[1],
                        b: c_top[2],
                        a: (c_top[3] + 0.05).min(0.98),
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: D2D1_COLOR_F {
                        r: c_mid[0],
                        g: c_mid[1],
                        b: c_mid[2],
                        a: (c_mid[3] + 0.05).min(0.98),
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: c_bot[0],
                        g: c_bot[1],
                        b: c_bot[2],
                        a: (c_bot[3] + 0.05).min(0.98),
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

            let Ok(pal) = Palette::create(rt, ar, ag, ab, bg_is_light, accent_is_light) else {
                let _ = rt.EndDraw(None, None);
                return;
            };

            // 3. Left sidebar surface + vertical divider
            rt.PushAxisAlignedClip(
                &D2D_RECT_F {
                    left: ox + 0.5,
                    top: oy + 0.5,
                    right: ox + SIDEBAR_W,
                    bottom: oy + ph - 0.5,
                },
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
            rt.FillRoundedRectangle(&panel_rr, &pal.sidebar_bg);
            rt.PopAxisAlignedClip();

            rt.DrawLine(
                D2D_POINT_2F {
                    x: ox + SIDEBAR_W,
                    y: oy + 1.0,
                },
                D2D_POINT_2F {
                    x: ox + SIDEBAR_W,
                    y: oy + ph - 1.0,
                },
                &pal.divider,
                1.0,
                None,
            );

            // 4. Outer specular border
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
                let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: 0.0, y: oy },
                    endPoint: D2D_POINT_2F { x: 0.0, y: oy + ph },
                };
                if let Ok(bb) = rt.CreateLinearGradientBrush(&gp, None, &sc) {
                    rt.DrawRoundedRectangle(&panel_rr, &bb, 1.15, None);
                }
            }

            // 5. Sidebar brand + navigation items
            self.draw_sidebar(&pal, ox, oy);

            // 6. Page header + close button
            self.draw_page_header(&pal, ox, oy, pw);

            // 7. Scrollable content viewport
            let vp_top = oy + CONTENT_TOP_OFF;
            let vp_bot = oy + self.content_bot_off();
            rt.PushAxisAlignedClip(
                &D2D_RECT_F {
                    left: ox + SIDEBAR_W + 1.0,
                    top: vp_top,
                    right: ox + pw - 2.0,
                    bottom: vp_bot,
                },
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );

            for card in &layout.cards {
                let mut cr = card.rect;
                cr.top -= scroll;
                cr.bottom -= scroll;
                if cr.bottom < vp_top - 20.0 || cr.top > vp_bot + 20.0 {
                    continue;
                }

                let rr = D2D1_ROUNDED_RECT {
                    rect: cr,
                    radiusX: 14.0,
                    radiusY: 14.0,
                };
                rt.FillRoundedRectangle(&rr, &pal.card_bg);
                rt.DrawRoundedRectangle(&rr, &pal.card_border, 1.0, None);

                let mut tr = card.title_rect;
                tr.top -= scroll;
                tr.bottom -= scroll;
                draw_text(rt, card.title, &self.section_fmt, tr, &pal.muted);

                for row in &card.rows {
                    self.draw_row(&pal, row, scroll);
                }
            }

            rt.PopAxisAlignedClip();

            // 8. Interactive scrollbar
            if let Some(thumb) = self.scrollbar_thumb_rect(layout.total_height, scroll) {
                let active_sb =
                    self.dragging_scrollbar || self.hover_target == Some(HitTarget::Scrollbar);
                let sb_alpha = if active_sb { 0.44 } else { 0.22 };
                let sb_rgb = if bg_is_light { 0.1 } else { 1.0 };
                if let Ok(sb) = rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: sb_rgb,
                        g: sb_rgb,
                        b: sb_rgb,
                        a: sb_alpha,
                    },
                    None,
                ) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: thumb,
                            radiusX: 3.0,
                            radiusY: 3.0,
                        },
                        &sb,
                    );
                }
            }

            // 9. Subtle bottom-right resize grip
            let grip_active =
                (self.resizing_edges | self.hover_resize_edges) == (RESIZE_R | RESIZE_B);
            let grip_brush = if grip_active {
                &pal.accent
            } else {
                &pal.disabled_muted
            };
            let gx = ox + pw - 9.0;
            let gy = oy + ph - 9.0;
            rt.DrawLine(
                D2D_POINT_2F { x: gx - 7.0, y: gy },
                D2D_POINT_2F { x: gx, y: gy - 7.0 },
                grip_brush,
                1.2,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: gx - 3.5, y: gy },
                D2D_POINT_2F { x: gx, y: gy - 3.5 },
                grip_brush,
                1.2,
                None,
            );

            let _ = rt.EndDraw(None, None);
        }

        if let Some(surf) = &self.surface {
            surf.present(self.hwnd, self.pos_x, self.pos_y);
        }
    }

    unsafe fn draw_sidebar(&self, pal: &Palette, ox: f32, oy: f32) {
        let rt = &self.rt;

        // Pill logo mark + app name
        let mark_r = D2D_RECT_F {
            left: ox + 20.0,
            top: oy + 24.0,
            right: ox + 42.0,
            bottom: oy + 38.0,
        };
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: mark_r,
                radiusX: 7.0,
                radiusY: 7.0,
            },
            &pal.accent,
        );
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: ox + 35.0,
                    y: oy + 31.0,
                },
                radiusX: 3.0,
                radiusY: 3.0,
            },
            &pal.on_accent,
        );
        draw_text(
            rt,
            "PillDock",
            &self.brand_fmt,
            D2D_RECT_F {
                left: ox + 50.0,
                top: oy + 18.0,
                right: ox + SIDEBAR_W - 12.0,
                bottom: oy + 44.0,
            },
            &pal.text,
        );

        // Navigation entries
        for (idx, &tab) in SettingsTab::ALL.iter().enumerate() {
            let r = Self::sidebar_tab_rect(idx);
            let active = self.tab == tab;
            let hovered = self.hover_target == Some(HitTarget::SidebarTab(tab));

            if active {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: 10.0,
                        radiusY: 10.0,
                    },
                    &pal.accent_soft,
                );
                // Semantic active indicator bar
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: r.left + 2.0,
                            top: r.top + 8.0,
                            right: r.left + 5.0,
                            bottom: r.bottom - 8.0,
                        },
                        radiusX: 1.5,
                        radiusY: 1.5,
                    },
                    &pal.accent,
                );
            } else if hovered {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: 10.0,
                        radiusY: 10.0,
                    },
                    &pal.row_hover,
                );
            }

            let icon_brush = if active { &pal.accent } else { &pal.muted };
            let text_brush = if active { &pal.text } else { &pal.muted };
            draw_tab_icon(rt, tab, r.left + 21.0, (r.top + r.bottom) * 0.5, icon_brush);
            draw_text(
                rt,
                tab.label(),
                &self.sidebar_fmt,
                D2D_RECT_F {
                    left: r.left + 38.0,
                    top: r.top,
                    right: r.right - 8.0,
                    bottom: r.bottom,
                },
                text_brush,
            );
        }

        // Subtle shortcut hint at bottom of sidebar
        draw_text(
            rt,
            "ESC per chiudere",
            &self.desc_fmt,
            D2D_RECT_F {
                left: ox + 20.0,
                top: oy + self.panel_h as f32 - 34.0,
                right: ox + SIDEBAR_W - 14.0,
                bottom: oy + self.panel_h as f32 - 14.0,
            },
            &pal.disabled_muted,
        );
    }

    unsafe fn draw_page_header(&self, pal: &Palette, ox: f32, oy: f32, pw: f32) {
        let rt = &self.rt;
        let hl = ox + SIDEBAR_W + 24.0;
        let hr = ox + pw - 60.0;

        draw_text(
            rt,
            self.tab.label(),
            &self.page_title_fmt,
            D2D_RECT_F {
                left: hl,
                top: oy + 14.0,
                right: hr,
                bottom: oy + 40.0,
            },
            &pal.text,
        );
        draw_text(
            rt,
            self.tab.subtitle(),
            &self.desc_fmt,
            D2D_RECT_F {
                left: hl,
                top: oy + 40.0,
                right: hr,
                bottom: oy + 60.0,
            },
            &pal.muted,
        );

        // Close button
        let cr = self.close_btn_rect();
        let ccx = (cr.left + cr.right) * 0.5;
        let ccy = (cr.top + cr.bottom) * 0.5;
        let close_hover = self.hover_target == Some(HitTarget::CloseBtn);
        let close_bg = if close_hover {
            &pal.danger
        } else {
            &pal.control_bg
        };
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: ccx, y: ccy },
                radiusX: 13.0,
                radiusY: 13.0,
            },
            close_bg,
        );
        let x_brush = if close_hover { &pal.white } else { &pal.text };
        let d = 4.4;
        rt.DrawLine(
            D2D_POINT_2F { x: ccx - d, y: ccy - d },
            D2D_POINT_2F { x: ccx + d, y: ccy + d },
            x_brush,
            1.6,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F { x: ccx + d, y: ccy - d },
            D2D_POINT_2F { x: ccx - d, y: ccy + d },
            x_brush,
            1.6,
            None,
        );

        // Header bottom divider
        rt.DrawLine(
            D2D_POINT_2F {
                x: ox + SIDEBAR_W + 1.0,
                y: oy + PAGE_HEADER_H,
            },
            D2D_POINT_2F {
                x: ox + pw - 1.0,
                y: oy + PAGE_HEADER_H,
            },
            &pal.divider,
            1.0,
            None,
        );
    }

    unsafe fn draw_row(&self, pal: &Palette, row: &RowLayout, scroll: f32) {
        let rt = &self.rt;
        let draw_div = |row_rect: D2D_RECT_F| {
            rt.DrawLine(
                D2D_POINT_2F {
                    x: row_rect.left + 16.0,
                    y: row_rect.top - scroll,
                },
                D2D_POINT_2F {
                    x: row_rect.right - 16.0,
                    y: row_rect.top - scroll,
                },
                &pal.divider,
                1.0,
                None,
            );
        };

        match row {
            RowLayout::Toggle {
                id,
                row_rect,
                toggle_rect,
                title,
                desc,
                value,
                enabled,
                show_div,
            } => {
                if *show_div {
                    draw_div(*row_rect);
                }
                let r = shift_rect(*row_rect, scroll);
                let tr = shift_rect(*toggle_rect, scroll);
                let hovered = *enabled && self.hover_target == Some(HitTarget::Toggle(*id));
                if hovered {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: r.left + 6.0,
                                top: r.top + 3.0,
                                right: r.right - 6.0,
                                bottom: r.bottom - 3.0,
                            },
                            radiusX: 10.0,
                            radiusY: 10.0,
                        },
                        &pal.row_hover,
                    );
                }

                let t_brush = if *enabled {
                    &pal.text
                } else {
                    &pal.disabled_text
                };
                let d_brush = if *enabled {
                    &pal.muted
                } else {
                    &pal.disabled_muted
                };
                draw_text(
                    rt,
                    title,
                    &self.label_fmt,
                    D2D_RECT_F {
                        left: r.left + 16.0,
                        top: r.top + 8.0,
                        right: tr.left - 14.0,
                        bottom: r.top + 28.0,
                    },
                    t_brush,
                );
                draw_text(
                    rt,
                    desc,
                    &self.desc_fmt,
                    D2D_RECT_F {
                        left: r.left + 16.0,
                        top: r.top + 28.0,
                        right: tr.left - 14.0,
                        bottom: r.top + 46.0,
                    },
                    d_brush,
                );

                // Toggle pill
                let h = tr.bottom - tr.top;
                let pill_rr = D2D1_ROUNDED_RECT {
                    rect: tr,
                    radiusX: h * 0.5,
                    radiusY: h * 0.5,
                };
                let bg = if !*enabled {
                    if *value {
                        &pal.accent_soft
                    } else {
                        &pal.divider
                    }
                } else if *value {
                    &pal.accent
                } else if hovered {
                    &pal.control_hover
                } else {
                    &pal.control_bg
                };
                rt.FillRoundedRectangle(&pill_rr, bg);

                let kx = if *value {
                    tr.right - h * 0.5
                } else {
                    tr.left + h * 0.5
                };
                let knob_b = if !*enabled {
                    &pal.disabled_text
                } else if *value {
                    &pal.on_accent
                } else {
                    &pal.knob
                };
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: kx,
                            y: (tr.top + tr.bottom) * 0.5,
                        },
                        radiusX: h * 0.36,
                        radiusY: h * 0.36,
                    },
                    knob_b,
                );
            }
            RowLayout::Slider {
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
            } => {
                if *show_div {
                    draw_div(*row_rect);
                }
                let r = shift_rect(*row_rect, scroll);
                let tr = shift_rect(*track_rect, scroll);
                let br = shift_rect(*badge_rect, scroll);
                let active = *enabled
                    && (self.active_slider == Some(*id)
                        || self.hover_target == Some(HitTarget::Slider(*id)));

                let t_brush = if *enabled {
                    &pal.text
                } else {
                    &pal.disabled_text
                };
                let d_brush = if *enabled {
                    &pal.muted
                } else {
                    &pal.disabled_muted
                };

                draw_text(
                    rt,
                    title,
                    &self.label_fmt,
                    D2D_RECT_F {
                        left: r.left + 16.0,
                        top: r.top + 8.0,
                        right: br.left - 10.0,
                        bottom: r.top + 26.0,
                    },
                    t_brush,
                );
                draw_text(
                    rt,
                    desc,
                    &self.desc_fmt,
                    D2D_RECT_F {
                        left: r.left + 16.0,
                        top: r.top + 25.0,
                        right: br.left - 10.0,
                        bottom: r.top + 42.0,
                    },
                    d_brush,
                );

                // Value badge
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: br,
                        radiusX: 8.0,
                        radiusY: 8.0,
                    },
                    if active {
                        &pal.accent_soft
                    } else {
                        &pal.control_bg
                    },
                );
                draw_text(rt, val_str, &self.val_fmt, br, t_brush);

                // Track
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: tr,
                        radiusX: 3.0,
                        radiusY: 3.0,
                    },
                    &pal.control_bg,
                );
                let knob_x = tr.left + (tr.right - tr.left) * (*frac);
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: tr.left,
                            top: tr.top,
                            right: knob_x.max(tr.left + 4.0),
                            bottom: tr.bottom,
                        },
                        radiusX: 3.0,
                        radiusY: 3.0,
                    },
                    if *enabled {
                        &pal.accent
                    } else {
                        &pal.accent_soft
                    },
                );

                let kr = if active { 8.5 } else { 7.0 };
                let ky = (tr.top + tr.bottom) * 0.5;
                if active {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: knob_x, y: ky },
                            radiusX: kr + 3.5,
                            radiusY: kr + 3.5,
                        },
                        &pal.accent_soft,
                    );
                }
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: knob_x, y: ky },
                        radiusX: kr,
                        radiusY: kr,
                    },
                    if *enabled {
                        &pal.knob
                    } else {
                        &pal.disabled_text
                    },
                );
            }
            RowLayout::Segmented {
                id,
                row_rect,
                title,
                title_rect,
                buttons,
                hint,
                hint_rect,
                enabled,
                show_div,
            } => {
                if *show_div {
                    draw_div(*row_rect);
                }
                if let (Some(t), Some(tr)) = (title, title_rect) {
                    draw_text(
                        rt,
                        t,
                        &self.label_fmt,
                        shift_rect(*tr, scroll),
                        if *enabled {
                            &pal.text
                        } else {
                            &pal.disabled_text
                        },
                    );
                }
                for (i, (br, lbl, active)) in buttons.iter().enumerate() {
                    let r = shift_rect(*br, scroll);
                    let hovered =
                        *enabled && self.hover_target == Some(HitTarget::Segmented(*id, i));
                    let rr = D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: 10.0,
                        radiusY: 10.0,
                    };
                    let bg = if !*enabled {
                        if *active {
                            &pal.accent_soft
                        } else {
                            &pal.divider
                        }
                    } else if *active {
                        &pal.accent
                    } else if hovered {
                        &pal.control_hover
                    } else {
                        &pal.control_bg
                    };
                    rt.FillRoundedRectangle(&rr, bg);
                    let tb = if !*enabled {
                        &pal.disabled_text
                    } else if *active {
                        &pal.on_accent
                    } else {
                        &pal.text
                    };
                    draw_text(rt, lbl, &self.center_fmt, r, tb);
                }
                draw_text(
                    rt,
                    hint,
                    &self.desc_fmt,
                    shift_rect(*hint_rect, scroll),
                    if *enabled {
                        &pal.muted
                    } else {
                        &pal.disabled_muted
                    },
                );
            }
            RowLayout::BgPicker {
                target,
                row_rect,
                mode_buttons,
                swatches,
                hint,
                hint_rect,
                enabled,
                show_div,
            } => {
                if *show_div {
                    draw_div(*row_rect);
                }
                for (i, (br, lbl, active)) in mode_buttons.iter().enumerate() {
                    let r = shift_rect(*br, scroll);
                    let hovered =
                        *enabled && self.hover_target == Some(HitTarget::BgMode(*target, i));
                    let bg = if !*enabled {
                        if *active {
                            &pal.accent_soft
                        } else {
                            &pal.divider
                        }
                    } else if *active {
                        &pal.accent
                    } else if hovered {
                        &pal.control_hover
                    } else {
                        &pal.control_bg
                    };
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: r,
                            radiusX: 10.0,
                            radiusY: 10.0,
                        },
                        bg,
                    );
                    let tb = if !*enabled {
                        &pal.disabled_text
                    } else if *active {
                        &pal.on_accent
                    } else {
                        &pal.text
                    };
                    draw_text(rt, lbl, &self.center_fmt, r, tb);
                }

                for (i, (sr, style, selected)) in swatches.iter().enumerate() {
                    let r = shift_rect(*sr, scroll);
                    let hovered =
                        *enabled && self.hover_target == Some(HitTarget::BgSwatch(*target, i));
                    let rr = D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: 10.0,
                        radiusY: 10.0,
                    };
                    if *selected {
                        rt.FillRoundedRectangle(&rr, &pal.accent_soft);
                        rt.DrawRoundedRectangle(
                            &rr,
                            if *enabled {
                                &pal.accent
                            } else {
                                &pal.disabled_muted
                            },
                            1.5,
                            None,
                        );
                    } else if hovered {
                        rt.FillRoundedRectangle(&rr, &pal.row_hover);
                        rt.DrawRoundedRectangle(&rr, &pal.card_border, 1.0, None);
                    } else {
                        rt.DrawRoundedRectangle(&rr, &pal.card_border, 1.0, None);
                    }

                    let cx = (r.left + r.right) * 0.5;
                    let cy = r.top + 20.0;
                    let (cr, cg, cb) = style.swatch_rgb();
                    if let Ok(sb) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: cr,
                            g: cg,
                            b: cb,
                            a: if *enabled { 0.96 } else { 0.40 },
                        },
                        None,
                    ) {
                        let pill = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cx - 18.0,
                                top: cy - 8.0,
                                right: cx + 18.0,
                                bottom: cy + 8.0,
                            },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        rt.FillRoundedRectangle(&pill, &sb);
                        rt.DrawRoundedRectangle(&pill, &pal.card_border, 1.0, None);
                    }

                    let tb = if !*enabled {
                        &pal.disabled_muted
                    } else if *selected {
                        &pal.text
                    } else {
                        &pal.muted
                    };
                    draw_text(
                        rt,
                        style.label(),
                        &self.val_fmt,
                        D2D_RECT_F {
                            left: r.left + 2.0,
                            top: r.bottom - 20.0,
                            right: r.right - 2.0,
                            bottom: r.bottom - 3.0,
                        },
                        tb,
                    );
                }

                draw_text(
                    rt,
                    hint,
                    &self.desc_fmt,
                    shift_rect(*hint_rect, scroll),
                    if *enabled {
                        &pal.muted
                    } else {
                        &pal.disabled_muted
                    },
                );
            }
            RowLayout::AccentSwatches {
                row_rect,
                swatches,
                hint,
                hint_rect,
                show_div,
            } => {
                if *show_div {
                    draw_div(*row_rect);
                }
                for (i, (sr, color, name, selected)) in swatches.iter().enumerate() {
                    let r = shift_rect(*sr, scroll);
                    let hovered = self.hover_target == Some(HitTarget::AccentSwatch(i));
                    let rr = D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: 10.0,
                        radiusY: 10.0,
                    };
                    if *selected {
                        rt.FillRoundedRectangle(&rr, &pal.accent_soft);
                        rt.DrawRoundedRectangle(&rr, &pal.accent, 1.5, None);
                    } else if hovered {
                        rt.FillRoundedRectangle(&rr, &pal.row_hover);
                        rt.DrawRoundedRectangle(&rr, &pal.card_border, 1.0, None);
                    } else {
                        rt.DrawRoundedRectangle(&rr, &pal.card_border, 1.0, None);
                    }

                    let cx = (r.left + r.right) * 0.5;
                    let cy = r.top + 22.0;
                    let (cr, cg, cb) = color.rgb();
                    if let Ok(sb) = rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: cr,
                            g: cg,
                            b: cb,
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
                    if *selected {
                        rt.DrawEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F { x: cx, y: cy },
                                radiusX: 14.5,
                                radiusY: 14.5,
                            },
                            &pal.text,
                            1.5,
                            None,
                        );
                    }
                    draw_text(
                        rt,
                        name,
                        &self.val_fmt,
                        D2D_RECT_F {
                            left: r.left,
                            top: r.bottom - 20.0,
                            right: r.right,
                            bottom: r.bottom - 3.0,
                        },
                        if *selected { &pal.text } else { &pal.muted },
                    );
                }
                draw_text(
                    rt,
                    hint,
                    &self.desc_fmt,
                    shift_rect(*hint_rect, scroll),
                    &pal.muted,
                );
            }
            RowLayout::RadialEditor {
                row_rect,
                slices,
                enabled,
                show_div,
            } => {
                if *show_div {
                    draw_div(*row_rect);
                }
                let t_brush = if *enabled {
                    &pal.text
                } else {
                    &pal.disabled_text
                };
                for s in slices {
                    let lr = shift_rect(s.label_rect, scroll);
                    let pr = shift_rect(s.prev_rect, scroll);
                    let vr = shift_rect(s.value_rect, scroll);
                    let nr = shift_rect(s.next_rect, scroll);
                    let br = shift_rect(s.browse_rect, scroll);

                    draw_text(rt, s.pos_label, &self.desc_fmt, lr, t_brush);

                    for (r, arrow, tgt) in [
                        (pr, "‹", HitTarget::RadialPrev(s.index)),
                        (nr, "›", HitTarget::RadialNext(s.index)),
                    ] {
                        let hov = *enabled && self.hover_target == Some(tgt);
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: r,
                                radiusX: 9.0,
                                radiusY: 9.0,
                            },
                            if hov {
                                &pal.control_hover
                            } else {
                                &pal.control_bg
                            },
                        );
                        draw_text(rt, arrow, &self.center_fmt, r, t_brush);
                    }

                    let v_rr = D2D1_ROUNDED_RECT {
                        rect: vr,
                        radiusX: 9.0,
                        radiusY: 9.0,
                    };
                    rt.FillRoundedRectangle(&v_rr, &pal.card_bg);
                    if s.is_custom && *enabled {
                        rt.DrawRoundedRectangle(&v_rr, &pal.accent, 1.2, None);
                    } else {
                        rt.DrawRoundedRectangle(&v_rr, &pal.card_border, 1.0, None);
                    }
                    draw_text(rt, &s.display_label, &self.val_fmt, vr, t_brush);

                    let b_hov =
                        *enabled && self.hover_target == Some(HitTarget::RadialBrowse(s.index));
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: br,
                            radiusX: 9.0,
                            radiusY: 9.0,
                        },
                        if b_hov {
                            &pal.control_hover
                        } else {
                            &pal.control_bg
                        },
                    );
                    draw_text(rt, "Sfoglia", &self.val_fmt, br, t_brush);
                }
            }
            RowLayout::ActionButtons {
                row_rect,
                buttons,
                show_div,
            } => {
                if *show_div {
                    draw_div(*row_rect);
                }
                for (id, br, lbl, is_danger, enabled) in buttons {
                    let r = shift_rect(*br, scroll);
                    let hovered = *enabled && self.hover_target == Some(HitTarget::Action(*id));
                    let confirming = *id == ActionId::ResetAllDefaults && self.confirm_reset;

                    let (bg, tb) = if !*enabled {
                        (&pal.divider, &pal.disabled_text)
                    } else if confirming {
                        (&pal.danger, &pal.white)
                    } else if *is_danger {
                        (
                            if hovered {
                                &pal.danger
                            } else {
                                &pal.danger_soft
                            },
                            if hovered { &pal.white } else { &pal.text },
                        )
                    } else if hovered {
                        (&pal.control_hover, &pal.text)
                    } else {
                        (&pal.control_bg, &pal.text)
                    };

                    let rr = D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: 10.0,
                        radiusY: 10.0,
                    };
                    rt.FillRoundedRectangle(&rr, bg);
                    if *is_danger && !confirming && *enabled {
                        rt.DrawRoundedRectangle(&rr, &pal.danger, 1.0, None);
                    }
                    draw_text(rt, lbl, &self.center_fmt, r, tb);
                }
            }
        }
    }
}

fn shift_rect(mut r: D2D_RECT_F, scroll: f32) -> D2D_RECT_F {
    r.top -= scroll;
    r.bottom -= scroll;
    r
}

unsafe fn draw_text(
    rt: &ID2D1DCRenderTarget,
    text: &str,
    fmt: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
) {
    let w: Vec<u16> = OsStr::new(text).encode_wide().collect();
    rt.DrawText(
        &w,
        fmt,
        &rect,
        brush,
        D2D1_DRAW_TEXT_OPTIONS_CLIP,
        DWRITE_MEASURING_MODE_NATURAL,
    );
}

unsafe fn draw_tab_icon(
    rt: &ID2D1DCRenderTarget,
    tab: SettingsTab,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    match tab {
        SettingsTab::Aspetto => {
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 6.5,
                    radiusY: 6.5,
                },
                brush,
                1.4,
                None,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: cx - 2.0,
                        y: cy - 1.5,
                    },
                    radiusX: 1.5,
                    radiusY: 1.5,
                },
                brush,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: cx + 2.2,
                        y: cy - 1.0,
                    },
                    radiusX: 1.5,
                    radiusY: 1.5,
                },
                brush,
            );
        }
        SettingsTab::Dock => {
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 7.5,
                        top: cy - 2.0,
                        right: cx + 7.5,
                        bottom: cy + 5.0,
                    },
                    radiusX: 3.5,
                    radiusY: 3.5,
                },
                brush,
                1.4,
                None,
            );
            for dx in [-3.5, 0.0, 3.5] {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: cx + dx,
                            y: cy + 1.5,
                        },
                        radiusX: 1.1,
                        radiusY: 1.1,
                    },
                    brush,
                );
            }
        }
        SettingsTab::Pillola => {
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 7.5,
                        top: cy - 5.0,
                        right: cx + 7.5,
                        bottom: cy + 2.0,
                    },
                    radiusX: 3.5,
                    radiusY: 3.5,
                },
                brush,
                1.4,
                None,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: cx + 3.5,
                        y: cy - 1.5,
                    },
                    radiusX: 1.3,
                    radiusY: 1.3,
                },
                brush,
            );
        }
        SettingsTab::Start => {
            for (dx, dy) in [(-4.8, -4.8), (1.0, -4.8), (-4.8, 1.0), (1.0, 1.0)] {
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx + dx,
                            top: cy + dy,
                            right: cx + dx + 4.2,
                            bottom: cy + dy + 4.2,
                        },
                        radiusX: 1.0,
                        radiusY: 1.0,
                    },
                    brush,
                    1.3,
                    None,
                );
            }
        }
        SettingsTab::Musica => {
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 2.0,
                    y: cy + 4.0,
                },
                D2D_POINT_2F {
                    x: cx - 2.0,
                    y: cy - 5.0,
                },
                brush,
                1.4,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 2.0,
                    y: cy - 5.0,
                },
                D2D_POINT_2F {
                    x: cx + 4.5,
                    y: cy - 6.5,
                },
                brush,
                1.4,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx + 4.5,
                    y: cy - 6.5,
                },
                D2D_POINT_2F {
                    x: cx + 4.5,
                    y: cy + 2.5,
                },
                brush,
                1.4,
                None,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: cx - 4.0,
                        y: cy + 4.0,
                    },
                    radiusX: 2.2,
                    radiusY: 1.8,
                },
                brush,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: cx + 2.5,
                        y: cy + 2.5,
                    },
                    radiusX: 2.2,
                    radiusY: 1.8,
                },
                brush,
            );
        }
        SettingsTab::Effetti => {
            rt.DrawLine(
                D2D_POINT_2F { x: cx, y: cy - 6.5 },
                D2D_POINT_2F { x: cx, y: cy + 6.5 },
                brush,
                1.4,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: cx - 6.5, y: cy },
                D2D_POINT_2F { x: cx + 6.5, y: cy },
                brush,
                1.4,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 4.0,
                    y: cy - 4.0,
                },
                D2D_POINT_2F {
                    x: cx + 4.0,
                    y: cy + 4.0,
                },
                brush,
                1.2,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx + 4.0,
                    y: cy - 4.0,
                },
                D2D_POINT_2F {
                    x: cx - 4.0,
                    y: cy + 4.0,
                },
                brush,
                1.2,
                None,
            );
        }
        SettingsTab::Strumenti => {
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 6.2,
                    radiusY: 6.2,
                },
                brush,
                1.4,
                None,
            );
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 2.0,
                    radiusY: 2.0,
                },
                brush,
                1.4,
                None,
            );
        }
        SettingsTab::Sistema => {
            for dy in [-4.0, 0.0, 4.0] {
                rt.DrawLine(
                    D2D_POINT_2F {
                        x: cx - 6.5,
                        y: cy + dy,
                    },
                    D2D_POINT_2F {
                        x: cx + 6.5,
                        y: cy + dy,
                    },
                    brush,
                    1.4,
                    None,
                );
            }
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: cx - 2.0,
                        y: cy - 4.0,
                    },
                    radiusX: 1.8,
                    radiusY: 1.8,
                },
                brush,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: cx + 2.5,
                        y: cy,
                    },
                    radiusX: 1.8,
                    radiusY: 1.8,
                },
                brush,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: cx - 1.0,
                        y: cy + 4.0,
                    },
                    radiusX: 1.8,
                    radiusY: 1.8,
                },
                brush,
            );
        }
    }
}
