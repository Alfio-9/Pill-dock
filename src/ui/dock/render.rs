use super::*;

impl DockApp {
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

    pub(super) fn render(&mut self) {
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
