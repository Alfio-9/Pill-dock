use super::*;

pub(super) unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if GLOBAL_DOCK_PTR.is_null() || hwnd.0.is_null() {
        return;
    }
    let Some(_guard) = BusyGuard::try_enter(&DOCK_BUSY) else {
        return;
    };
    let app = &mut *GLOBAL_DOCK_PTR;

    // Auto-close QuickLook if user switches foreground away from Explorer/Desktop
    if event == EVENT_SYSTEM_FOREGROUND && QUICKLOOK_OPEN.load(std::sync::atomic::Ordering::Acquire)
    {
        let ql_hwnd = app.quicklook.as_ref().map(|q| q.hwnd);
        if Some(hwnd) != ql_hwnd && !is_explorer_or_desktop_hwnd(hwnd) {
            if let Some(ql) = &mut app.quicklook {
                ql.hide();
            }
        }
    }

    let border_on = app.config.appearance.active_window_border;
    let dimmer_on = app.config.appearance.focus_dimmer_enabled;
    if !border_on && !dimmer_on {
        return;
    }

    if event == EVENT_OBJECT_LOCATIONCHANGE {
        if !border_on || id_object != OBJID_WINDOW.0 || id_child != 0 {
            return;
        }
        if hwnd == GetForegroundWindow() {
            let accent = app.config.appearance.effective_accent();
            let mon = app.monitor_rect;
            if let Some(wb) = &mut app.window_border {
                wb.on_target_moved(hwnd, accent, mon);
            }
        }
    } else if event == EVENT_SYSTEM_FOREGROUND
        || event == EVENT_SYSTEM_MINIMIZESTART
        || event == EVENT_SYSTEM_MINIMIZEEND
    {
        let ignore = app.ignore_hwnds();
        let accent = app.config.appearance.effective_accent();
        let thick = app.config.appearance.border_thickness;
        let glow = app.config.appearance.border_glow;
        let aurora = app.config.appearance.border_aurora;
        let dim_op = app.config.appearance.focus_dimmer_opacity;
        let mon = app.monitor_rect;
        if border_on {
            if let Some(wb) = &mut app.window_border {
                wb.update(true, accent, thick, glow, aurora, &ignore, mon);
            }
        }
        if dimmer_on {
            if let Some(fd) = &mut app.focus_dimmer {
                fd.update(true, dim_op, &ignore, mon);
            }
        }
    }
}

pub(super) unsafe extern "system" fn dock_wnd_proc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DockApp;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let Some(_guard) = BusyGuard::try_enter(&DOCK_BUSY) else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    let app = &mut *ptr;

    match msg {
        WM_TIMER => {
            match wparam.0 {
                TIMER_POLL => {
                    app.taskbar_guard.enforce();
                    app.refresh_items();
                    app.update_auto_hide_state();
                    // Poll dynamic Material You wallpaper accent (checks file mtime every ~4s)
                    if app.wallpaper_watcher.poll(
                        app.config.appearance.wallpaper_accent_enabled,
                        app.config.appearance.wallpaper_accent_auto_refresh,
                        app.config.appearance.wallpaper_accent_boost,
                    ) {
                        app.render();
                    }
                    let accent = app.config.appearance.effective_accent();
                    let ignore = app.ignore_hwnds();
                    let mon = app.monitor_rect;
                    let game_on = app.config.behavior.hide_on_fullscreen
                        && is_game_active(&ignore, mon);
                    set_hook_game_active(game_on);
                    if let Some(at) = &mut app.alt_tab {
                        at.poll_alt_released();
                        if matches!(app.touchpad.poll_timeout(), Some(TouchpadEvent::Commit)) {
                            at.commit();
                        }
                    }
                    // Poll native Windows toast notifications for the Top Island
                    if let Some(notif) = app.notif_watcher.poll(
                        app.config.top_island.enabled
                            && app.config.top_island.show_win_notifications
                            && !game_on,
                        app.config.top_island.notif_hide_native_toast,
                    ) {
                        let banner = format_notification_banner(
                            &notif,
                            app.config.top_island.notif_show_body,
                        );
                        match app.config.top_island.notch_style {
                            NotchStyle::Classic => {
                                if let Some(ti) = &mut app.top_island {
                                    ti.show_notification(
                                        banner,
                                        app.config.top_island.notif_duration_ms,
                                        accent,
                                    );
                                }
                            }
                            NotchStyle::PixelPerch => {
                                if let Some(pp) = &mut app.pixel_perch {
                                    pp.show_notification(
                                        banner,
                                        app.config.top_island.notif_duration_ms,
                                        accent,
                                    );
                                }
                            }
                        }
                    }
                    let mut muted = false;
                    if let Some(osd) = &mut app.osd {
                        osd.poll(app.config.appearance.show_osd, accent, app.monitor_rect);
                        muted = osd.is_muted();
                    }
                    let cc_open = app
                        .control_center
                        .as_ref()
                        .map(|c| c.is_visible())
                        .unwrap_or(false)
                        || app
                            .calendar
                            .as_ref()
                            .map(|c| c.is_visible())
                            .unwrap_or(false)
                        || app
                            .weather_popup
                            .as_ref()
                            .map(|w| w.is_visible())
                            .unwrap_or(false)
                        || app
                            .timer_popup
                            .as_ref()
                            .map(|t| t.is_visible())
                            .unwrap_or(false);
                    let mut timer_finished = false;
                    let timer_snap = if let Some(tp) = &mut app.timer_popup {
                        timer_finished = tp.tick(
                            app.config.top_island.timer_presets,
                            app.config.top_island.timer_sound,
                        );
                        Some(tp.snapshot())
                    } else {
                        None
                    };
                    if app.config.appearance.audio_visualizer_enabled {
                        let snap = app.audio_viz.snapshot();
                        if snap.active {
                            app.ensure_anim_timer();
                        }
                    }
                    // Poll Google Calendar (prefer two-way OAuth API v3 when connected, fallback to .ics)
                    let api_status = app.gcal_api.status();
                    if app.gcal_api.is_connected() {
                        app.gcal_api.poll();
                    } else {
                        app.gcal.poll(&app.config.top_island.google_calendar_ics_url);
                    }
                    if let Some(cal) = &mut app.calendar {
                        if cal.is_visible() {
                            let evs = if app.gcal_api.is_connected() {
                                app.gcal_api.snapshot()
                            } else {
                                app.gcal.snapshot()
                            };
                            cal.update_events(
                                evs,
                                !app.config.top_island.google_calendar_ics_url.trim().is_empty(),
                                api_status,
                            );
                        }
                    }

                    // Resolve Live Lyrics using smoothly interpolated SMTC playback position
                    let want_top_lyrics = app.config.top_island.show_live_lyrics;
                    let want_card_lyrics = app.config.appearance.music_card_lyrics;
                    let is_playing = app
                        .media_state
                        .as_ref()
                        .map(|m| m.is_playing)
                        .unwrap_or(false);
                    let lyric_snap = if want_top_lyrics || want_card_lyrics {
                        app.lyrics.resolve(app.media_state.as_ref())
                    } else {
                        None
                    };
                    if let Some(mc) = &mut app.music_card {
                        mc.update_lyrics(want_card_lyrics, lyric_snap.as_ref());
                    }
                    match app.config.top_island.notch_style {
                        NotchStyle::Classic => {
                            if let Some(pp) = &mut app.pixel_perch {
                                pp.force_hide();
                            }
                            if let Some(ti) = &mut app.top_island {
                                ti.set_cc_open(cc_open);
                                ti.set_live_lyrics(
                                    want_top_lyrics,
                                    is_playing,
                                    lyric_snap.as_ref(),
                                    accent,
                                );
                                if let Some(tsnap) = timer_snap {
                                    ti.set_timer_state(tsnap, timer_finished, accent);
                                }
                                ti.poll(
                                    &app.config.top_island,
                                    app.config.behavior.hide_delay_ms,
                                    app.config.behavior.hide_on_fullscreen,
                                    app.config.appearance.island_events_enabled,
                                    muted,
                                    &ignore,
                                    mon,
                                );
                                if let Some(wp) = &mut app.weather_popup {
                                    if wp.is_visible() {
                                        wp.update_data(ti.current_weather());
                                    }
                                }
                            }
                        }
                        NotchStyle::PixelPerch => {
                            let weather_now = if let Some(ti) = &mut app.top_island {
                                ti.force_hide();
                                ti.poll_weather_only(
                                    app.config.top_island.show_weather,
                                    &app.config.top_island.weather_city,
                                );
                                ti.current_weather()
                            } else {
                                None
                            };
                            if let Some(wp) = &mut app.weather_popup {
                                if wp.is_visible() {
                                    wp.update_data(weather_now.clone());
                                }
                            }
                            if let Some(pp) = &mut app.pixel_perch {
                                pp.set_popup_open(cc_open);
                                if let Some(tsnap) = timer_snap {
                                    pp.set_timer_state(tsnap, timer_finished, accent);
                                }
                                pp.set_media_and_lyrics(
                                    app.media_state.clone(),
                                    lyric_snap.as_ref(),
                                    want_top_lyrics,
                                );
                                pp.poll(
                                    &app.config.top_island,
                                    app.config.behavior.hide_on_fullscreen,
                                    muted,
                                    weather_now,
                                    accent,
                                    &ignore,
                                    mon,
                                );
                            }
                        }
                    }
                    if let Some(sn) = &mut app.sticky_note {
                        sn.sync(
                            &app.config.sticky_note,
                            accent,
                            app.config.top_island.bg_style,
                            app.config.top_island.bg_style_end,
                            app.config.behavior.hide_on_fullscreen,
                            &ignore,
                            mon,
                        );
                    }
                    let enabled = app.config.appearance.active_window_border;
                    let thick = app.config.appearance.border_thickness;
                    let glow = app.config.appearance.border_glow;
                    let aurora = app.config.appearance.border_aurora;
                    if let Some(wb) = &mut app.window_border {
                        wb.update(enabled, accent, thick, glow, aurora, &ignore, mon);
                    }
                    let dim_on = app.config.appearance.focus_dimmer_enabled;
                    let dim_op = app.config.appearance.focus_dimmer_opacity;
                    if let Some(fd) = &mut app.focus_dimmer {
                        fd.update(dim_on, dim_op, &ignore, mon);
                    }
                }
                TIMER_ANIM => {
                    app.tick_animation();
                }
                TIMER_QUICKLOOK_REFRESH => {
                    let _ = KillTimer(hwnd, TIMER_QUICKLOOK_REFRESH);
                    let fg = GetForegroundWindow();
                    if is_explorer_or_desktop_hwnd(fg) {
                        if let Some(path) = query_selected_file() {
                            app.monitor_rect = primary_monitor_rect();
                            let bg_style = app.config.top_island.bg_style;
                            let bg_style_end = app.config.top_island.bg_style_end;
                            let bg_opacity = app.config.top_island.bg_opacity.max(0.86);
                            let accent = app.config.appearance.effective_accent();
                            if let Some(ql) = &mut app.quicklook {
                                if ql.is_visible() {
                                    ql.show_file(
                                        path,
                                        app.monitor_rect,
                                        bg_style,
                                        bg_style_end,
                                        bg_opacity,
                                        accent,
                                    );
                                }
                            }
                        }
                    } else if let Some(ql) = &mut app.quicklook {
                        if ql.is_visible() && fg != ql.hwnd {
                            ql.hide();
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_RESTORE_TASKBAR {
                app.config.behavior.hide_native_taskbar = false;
                app.taskbar_guard.set_hidden(false);
                let _ = app.config.save();
            } else if wparam.0 as i32 == HOTKEY_LAUNCHER {
                app.monitor_rect = primary_monitor_rect();
                if let Some(ln) = &mut app.launcher {
                    ln.toggle(app.monitor_rect);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = get_xy_lparam(lparam);
            app.on_mouse_move(x, y);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            app.on_mouse_leave();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = get_xy_lparam(lparam);
            app.on_left_down(x, y);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = get_xy_lparam(lparam);
            app.on_left_up(x, y);
            LRESULT(0)
        }
        WM_MBUTTONUP => {
            let (x, y) = get_xy_lparam(lparam);
            app.on_middle_click(x, y);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (x, y) = get_xy_lparam(lparam);
            app.on_right_click(x, y);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            app.on_mouse_wheel(delta);
            LRESULT(0)
        }
        WM_DROPFILES => {
            app.on_drop_files(HDROP(wparam.0 as *mut std::ffi::c_void));
            LRESULT(0)
        }
        WM_TRAYICON => {
            let event = lparam.0 as u32;
            if event == WM_RBUTTONUP || event == WM_LBUTTONUP {
                if let Some(tray) = &app.tray {
                    let cmd = tray.show_menu(
                        app.config.behavior.auto_hide_mode,
                        app.config.behavior.hide_native_taskbar,
                        app.config.appearance.magnification_enabled,
                        app.config.appearance.show_music_pill,
                    );
                    app.handle_tray_command(cmd);
                }
            }
            LRESULT(0)
        }
        WM_MUSIC_CARD_CMD => {
            match wparam.0 {
                MUSIC_CMD_REDOCK => {
                    if let Some(mc) = &mut app.music_card {
                        mc.redock();
                    }
                    app.config.music_card.detached = false;
                    if app.config.music_card.position == MusicPosition::Floating {
                        app.config.music_card.position = MusicPosition::DockRight;
                    }
                    let _ = app.config.save();
                    app.compute_layout();
                    app.render();
                }
                MUSIC_CMD_POS_SAVED => {
                    if let Some(mc) = &app.music_card {
                        app.config.music_card.detached = mc.detached;
                        app.config.music_card.x = Some(mc.pos_x);
                        app.config.music_card.y = Some(mc.pos_y);
                        let _ = app.config.save();
                    }
                }
                MUSIC_CMD_VOL_UP => {
                    let accent = app.config.appearance.effective_accent();
                    if let Some(osd) = &mut app.osd {
                        osd.adjust_volume(
                            1,
                            app.config.appearance.show_osd,
                            accent,
                            app.monitor_rect,
                        );
                    }
                }
                MUSIC_CMD_VOL_DOWN => {
                    let accent = app.config.appearance.effective_accent();
                    if let Some(osd) = &mut app.osd {
                        osd.adjust_volume(
                            -1,
                            app.config.appearance.show_osd,
                            accent,
                            app.monitor_rect,
                        );
                    }
                }
                other => {
                    if let Some(cmd) = decode_owner_cmd(other) {
                        app.media.send(cmd);
                    }
                }
            }
            LRESULT(0)
        }
        WM_NOTE_CHANGED => {
            if let Some(sn) = &app.sticky_note {
                app.config.sticky_note = sn.config.clone();
                let _ = app.config.save();
            }
            LRESULT(0)
        }
        WM_TOGGLE_NOTE => {
            app.monitor_rect = primary_monitor_rect();
            let ignore = app.ignore_hwnds();
            if !(app.config.behavior.hide_on_fullscreen
                && is_game_active(&ignore, app.monitor_rect))
            {
                let cx = wparam.0 as i32;
                let cy = lparam.0 as i32;
                app.config.sticky_note.enabled = !app.config.sticky_note.enabled;
                if app.config.sticky_note.enabled && !app.config.sticky_note.locked {
                    let w = app.config.sticky_note.width.clamp(210, 440);
                    let h = app.config.sticky_note.height.clamp(150, 440);
                    app.config.sticky_note.x = (cx - w / 2).clamp(
                        app.monitor_rect.left + 12,
                        app.monitor_rect.right - w - 12,
                    );
                    app.config.sticky_note.y = (cy - 18).clamp(
                        app.monitor_rect.top + 12,
                        app.monitor_rect.bottom - h - 12,
                    );
                }
                let _ = app.config.save();
                let accent = app.config.appearance.effective_accent();
                if let Some(sn) = &mut app.sticky_note {
                    sn.sync(
                        &app.config.sticky_note,
                        accent,
                        app.config.top_island.bg_style,
                        app.config.top_island.bg_style_end,
                        app.config.behavior.hide_on_fullscreen,
                        &ignore,
                        app.monitor_rect,
                    );
                }
            }
            LRESULT(0)
        }
        WM_TOP_ISLAND_CMD => {
            app.monitor_rect = primary_monitor_rect();
            match wparam.0 {
                TOP_CMD_TOGGLE_CC => {
                    if let Some(cal) = &mut app.calendar {
                        cal.hide();
                    }
                    if let Some(wp) = &mut app.weather_popup {
                        wp.hide();
                    }
                    if let Some(tp) = &mut app.timer_popup {
                        tp.hide();
                    }
                    let accent = app.config.appearance.effective_accent();
                    let bg_style = app.config.top_island.bg_style;
                    let bg_style_end = app.config.top_island.bg_style_end;
                    let bg_opacity = app.config.top_island.bg_opacity;
                    let (ax, ty) = app.active_top_anchor();
                    if let Some(cc) = &mut app.control_center {
                        cc.toggle(
                            accent,
                            bg_style,
                            bg_style_end,
                            bg_opacity,
                            ax,
                            ty,
                            app.monitor_rect,
                        );
                        let open = cc.is_visible();
                        app.set_active_top_popup_open(open);
                    }
                }
                TOP_CMD_TOGGLE_CALENDAR => {
                    if let Some(cc) = &mut app.control_center {
                        cc.hide();
                    }
                    if let Some(wp) = &mut app.weather_popup {
                        wp.hide();
                    }
                    if let Some(tp) = &mut app.timer_popup {
                        tp.hide();
                    }
                    let accent = app.config.appearance.effective_accent();
                    let bg_style = app.config.top_island.bg_style;
                    let bg_style_end = app.config.top_island.bg_style_end;
                    let bg_opacity = app.config.top_island.bg_opacity;
                    let (ax, ty) = app.active_top_anchor();
                    let api_status = app.gcal_api.status();
                    let gcal_evs = if app.gcal_api.is_connected() {
                        app.gcal_api.snapshot()
                    } else {
                        app.gcal.snapshot()
                    };
                    let gcal_linked =
                        !app.config.top_island.google_calendar_ics_url.trim().is_empty();
                    if let Some(cal) = &mut app.calendar {
                        cal.update_events(gcal_evs, gcal_linked, api_status);
                        cal.toggle(
                            ax,
                            ty,
                            accent,
                            bg_style,
                            bg_style_end,
                            bg_opacity,
                            app.monitor_rect,
                        );
                        let open = cal.is_visible();
                        app.set_active_top_popup_open(open);
                    }
                }
                TOP_CMD_TOGGLE_WEATHER => {
                    if let Some(cc) = &mut app.control_center {
                        cc.hide();
                    }
                    if let Some(cal) = &mut app.calendar {
                        cal.hide();
                    }
                    if let Some(tp) = &mut app.timer_popup {
                        tp.hide();
                    }
                    let accent = app.config.appearance.effective_accent();
                    let bg_style = app.config.top_island.bg_style;
                    let bg_style_end = app.config.top_island.bg_style_end;
                    let bg_opacity = app.config.top_island.bg_opacity;
                    let (ax, ty) = app.active_top_anchor();
                    let data = app
                        .top_island
                        .as_ref()
                        .and_then(|ti| ti.current_weather());
                    if let Some(wp) = &mut app.weather_popup {
                        wp.toggle(
                            ax,
                            ty,
                            accent,
                            bg_style,
                            bg_style_end,
                            bg_opacity,
                            data,
                            app.monitor_rect,
                        );
                        let open = wp.is_visible();
                        app.set_active_top_popup_open(open);
                    }
                }
                TOP_CMD_REFRESH_WEATHER => {
                    if let Some(ti) = &mut app.top_island {
                        ti.refresh_weather();
                    }
                }
                TOP_CMD_TOGGLE_TIMER => {
                    if let Some(cc) = &mut app.control_center {
                        cc.hide();
                    }
                    if let Some(cal) = &mut app.calendar {
                        cal.hide();
                    }
                    if let Some(wp) = &mut app.weather_popup {
                        wp.hide();
                    }
                    let accent = app.config.appearance.effective_accent();
                    let bg_style = app.config.top_island.bg_style;
                    let bg_style_end = app.config.top_island.bg_style_end;
                    let bg_opacity = app.config.top_island.bg_opacity;
                    let presets = app.config.top_island.timer_presets;
                    let sound = app.config.top_island.timer_sound;
                    let (ax, ty) = app.active_top_anchor();
                    if let Some(tp) = &mut app.timer_popup {
                        tp.toggle(
                            ax,
                            ty,
                            accent,
                            bg_style,
                            bg_style_end,
                            bg_opacity,
                            presets,
                            sound,
                            app.monitor_rect,
                        );
                        let open = tp.is_visible();
                        app.set_active_top_popup_open(open);
                    }
                }
                TOP_CMD_OPEN_SETTINGS => {
                    if let Some(st) = &mut app.settings {
                        st.open(app.config.clone(), app.monitor_rect);
                    }
                }
                TOP_CMD_OPEN_LAUNCHER => {
                    if let Some(ln) = &mut app.launcher {
                        ln.toggle(app.monitor_rect);
                    }
                }
                TOP_CMD_VOL_UP => {
                    let accent = app.config.appearance.effective_accent();
                    if let Some(osd) = &mut app.osd {
                        osd.adjust_volume(1, app.config.appearance.show_osd, accent, app.monitor_rect);
                    }
                }
                TOP_CMD_VOL_DOWN => {
                    let accent = app.config.appearance.effective_accent();
                    if let Some(osd) = &mut app.osd {
                        osd.adjust_volume(-1, app.config.appearance.show_osd, accent, app.monitor_rect);
                    }
                }
                TOP_CMD_TOGGLE_MUTE => {
                    let accent = app.config.appearance.effective_accent();
                    if let Some(osd) = &mut app.osd {
                        osd.toggle_mute(app.config.appearance.show_osd, accent, app.monitor_rect);
                    }
                }
                TOP_CMD_MEDIA_PREV => {
                    app.media.send(MediaCommand::Previous);
                }
                TOP_CMD_MEDIA_PLAY_PAUSE => {
                    app.media.send(MediaCommand::TogglePlayPause);
                }
                TOP_CMD_MEDIA_NEXT => {
                    app.media.send(MediaCommand::Next);
                }
                TOP_CMD_TOGGLE_NOTE => {
                    app.config.sticky_note.enabled = !app.config.sticky_note.enabled;
                    let _ = app.config.save();
                    let accent = app.config.appearance.effective_accent();
                    let ignore = app.ignore_hwnds();
                    if let Some(sn) = &mut app.sticky_note {
                        sn.sync(
                            &app.config.sticky_note,
                            accent,
                            app.config.top_island.bg_style,
                            app.config.top_island.bg_style_end,
                            app.config.behavior.hide_on_fullscreen,
                            &ignore,
                            app.monitor_rect,
                        );
                    }
                }
                TOP_CMD_SET_WEATHER_CITY => {
                    let typed = app
                        .weather_popup
                        .as_mut()
                        .and_then(|wp| wp.take_pending_city());
                    let city = typed.or_else(|| {
                        read_clipboard_text()
                            .map(|raw| raw.lines().next().unwrap_or("").trim().to_string())
                            .filter(|c| !c.is_empty() && c.len() <= 60 && !c.contains("://"))
                    });
                    if let Some(city) = city {
                        app.config.top_island.weather_city = city.clone();
                        let _ = app.config.save();
                        if let Some(ti) = &mut app.top_island {
                            ti.poll_weather_only(true, &city);
                            ti.refresh_weather();
                        }
                    }
                }
                TOP_CMD_GCAL_LINK => {
                    let clip = read_clipboard_text().unwrap_or_default();
                    let candidate = clip.trim();
                    if (candidate.starts_with("https://") || candidate.starts_with("http://"))
                        && (candidate.contains(".ics") || candidate.contains("calendar.google.com"))
                    {
                        app.config.top_island.google_calendar_ics_url = candidate.to_string();
                        let _ = app.config.save();
                        app.gcal.force_refresh(candidate);
                        let api_status = app.gcal_api.status();
                        if let Some(cal) = &mut app.calendar {
                            cal.update_events(app.gcal.snapshot(), true, api_status);
                        }
                    } else {
                        // Open Google Calendar settings so the user can copy their secret iCal URL
                        launch_app("https://calendar.google.com/calendar/u/0/r/settings", "");
                    }
                }
                TOP_CMD_GCAL_REFRESH => {
                    if app.gcal_api.is_connected() {
                        app.gcal_api.force_refresh();
                    } else {
                        app.gcal
                            .force_refresh(&app.config.top_island.google_calendar_ics_url);
                    }
                }
                TOP_CMD_GCAL_OAUTH_LOGIN => {
                    app.gcal_api.start_login();
                }
                TOP_CMD_GCAL_MUTATE => {
                    if let Some(m) = app.calendar.as_mut().and_then(|c| c.take_mutation()) {
                        match m {
                            CalendarMutation::Create {
                                year,
                                month,
                                day,
                                start_time,
                                title,
                            } => app.gcal_api.create_event(year, month, day, start_time, title),
                            CalendarMutation::Update {
                                google_id,
                                year,
                                month,
                                day,
                                start_time,
                                title,
                            } => app
                                .gcal_api
                                .update_event(google_id, year, month, day, start_time, title),
                            CalendarMutation::Delete { google_id } => {
                                app.gcal_api.delete_event(google_id)
                            }
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_SETTINGS_CHANGED => {
            if let Some(st) = &app.settings {
                let prev_music_pos = app.config.music_card.position;
                let prev_music_corner = app.config.music_card.corner;
                let mut new_cfg = st.config.clone();
                // Preserve live pinned list order & saved card coords from dock
                new_cfg.pinned = app.config.pinned.clone();
                new_cfg.music_card.x = app.config.music_card.x;
                new_cfg.music_card.y = app.config.music_card.y;
                new_cfg.music_card.detached =
                    new_cfg.music_card.position == MusicPosition::Floating;
                app.config = new_cfg;
                crate::ui::chrome::set_global_surface_cfg(app.config.appearance.surface_cfg());
                if let Some(ql) = &mut app.quicklook {
                    if !app.config.quicklook.enabled {
                        ql.hide();
                    } else {
                        ql.update_theme(
                            app.config.top_island.bg_style,
                            app.config.top_island.bg_style_end,
                            app.config.top_island.bg_opacity.max(0.86),
                            app.config.appearance.effective_accent(),
                        );
                    }
                }
                if let Some(sm) = &mut app.start_menu {
                    sm.sync_from_config(&app.config.start_menu, &app.config.pinned);
                }
                app.sync_hook_flags();
                app.wallpaper_watcher.poll(
                    app.config.appearance.wallpaper_accent_enabled,
                    app.config.appearance.wallpaper_accent_auto_refresh,
                    app.config.appearance.wallpaper_accent_boost,
                );
                app.taskbar_guard
                    .set_hidden(app.config.behavior.hide_native_taskbar);

                let corner_center = |corner: MusicCardCorner, mon: RECT| -> (i32, i32) {
                    match corner {
                        MusicCardCorner::TopLeft => (mon.left + 138, mon.top + 186),
                        MusicCardCorner::TopRight => (mon.right - 138, mon.top + 186),
                        MusicCardCorner::BottomLeft => (mon.left + 138, mon.bottom - 200),
                        MusicCardCorner::BottomRight => (mon.right - 138, mon.bottom - 200),
                    }
                };

                if !app.config.appearance.show_music_pill
                    || app.config.music_card.position != MusicPosition::Floating
                {
                    if let Some(mc) = &mut app.music_card {
                        mc.redock();
                    }
                    app.config.music_card.detached = false;
                } else if prev_music_pos != MusicPosition::Floating
                    || prev_music_corner != app.config.music_card.corner
                {
                    let (cx, cy) = corner_center(app.config.music_card.corner, app.monitor_rect);
                    let media = app.media_state.clone();
                    let mon = app.monitor_rect;
                    if let Some(mc) = &mut app.music_card {
                        mc.detach_at(cx, cy, mon, media, false);
                        app.config.music_card.detached = true;
                        app.config.music_card.x = Some(mc.pos_x);
                        app.config.music_card.y = Some(mc.pos_y);
                    }
                }
                if wparam.0 == 1 {
                    let _ = app.config.save();
                }
                let ignore = app.ignore_hwnds();
                let enabled = app.config.appearance.active_window_border;
                let accent = app.config.appearance.effective_accent();
                let mon = app.monitor_rect;
                let muted = app.osd.as_ref().map(|o| o.is_muted()).unwrap_or(false);
                app.audio_viz
                    .set_enabled(app.config.appearance.audio_visualizer_enabled);
                if let Some(ti) = &mut app.top_island {
                    ti.poll(
                        &app.config.top_island,
                        app.config.behavior.hide_delay_ms,
                        app.config.behavior.hide_on_fullscreen,
                        app.config.appearance.island_events_enabled,
                        muted,
                        &ignore,
                        mon,
                    );
                }
                if !app.config.top_island.enabled {
                    if let Some(cc) = &mut app.control_center {
                        cc.hide();
                    }
                }
                let thick = app.config.appearance.border_thickness;
                let glow = app.config.appearance.border_glow;
                let aurora = app.config.appearance.border_aurora;
                if let Some(wb) = &mut app.window_border {
                    wb.update(enabled, accent, thick, glow, aurora, &ignore, mon);
                }
                let dim_on = app.config.appearance.focus_dimmer_enabled;
                let dim_op = app.config.appearance.focus_dimmer_opacity;
                if let Some(fd) = &mut app.focus_dimmer {
                    fd.update(dim_on, dim_op, &ignore, mon);
                }
                app.compute_layout();
                app.render();
            }
            LRESULT(0)
        }
        WM_TOGGLE_START => {
            app.monitor_rect = primary_monitor_rect();
            let ignore = app.ignore_hwnds();
            if !(app.config.behavior.hide_on_fullscreen
                && is_game_active(&ignore, app.monitor_rect))
            {
                app.toggle_start_menu();
            }
            LRESULT(0)
        }
        WM_START_CATALOG_READY => {
            if let Some(sm) = &mut app.start_menu {
                sm.on_catalog_ready();
            }
            if let Some(ln) = &mut app.launcher {
                ln.on_catalog_ready();
            }
            LRESULT(0)
        }
        WM_START_MENU_ACTION => {
            let action = app
                .start_menu
                .as_mut()
                .and_then(|sm| sm.take_pending_action());
            if let Some(act) = action {
                match act {
                    StartMenuAction::TogglePin { name, target } => {
                        app.config.toggle_pin(&name, &target);
                        app.refresh_items();
                        app.render();
                    }
                    StartMenuAction::HideApp { id } => {
                        let norm = normalize_app_id(&id);
                        if !app
                            .config
                            .start_menu
                            .hidden_apps
                            .iter()
                            .any(|h| normalize_app_id(h) == norm)
                        {
                            app.config.start_menu.hidden_apps.push(norm);
                            let _ = app.config.save();
                        }
                    }
                }
                if let Some(st) = &mut app.settings {
                    st.config.pinned = app.config.pinned.clone();
                    st.config.start_menu.hidden_apps = app.config.start_menu.hidden_apps.clone();
                    st.render_now();
                }
            }
            LRESULT(0)
        }
        WM_OPEN_RADIAL => {
            app.monitor_rect = primary_monitor_rect();
            let ignore = app.ignore_hwnds();
            if app.config.radial_menu.enabled
                && !(app.config.behavior.hide_on_fullscreen
                    && is_game_active(&ignore, app.monitor_rect))
            {
                let cx = wparam.0 as i32;
                let cy = lparam.0 as i32;
                let slices = app.config.radial_menu.slices.clone();
                let accent = app.config.appearance.effective_accent();
                let bg_style = app.config.appearance.bg_style;
                let bg_opacity = app.config.appearance.bg_opacity;
                if let Some(rm) = &mut app.radial_menu {
                    rm.open_at(cx, cy, slices, accent, bg_style, bg_opacity, app.monitor_rect);
                }
            }
            LRESULT(0)
        }
        WM_RADIAL_CMD => {
            app.monitor_rect = primary_monitor_rect();
            let idx = wparam.0;
            if let Some(slice_cfg) = app.config.radial_menu.slices.get(idx).cloned() {
                if let Some(custom_path) = slice_cfg.custom_path {
                    launch_app(&custom_path, "");
                } else {
                    match slice_cfg.action {
                        RadialAction::PlayPause => app.media.send(MediaCommand::TogglePlayPause),
                        RadialAction::NextTrack => app.media.send(MediaCommand::Next),
                        RadialAction::PrevTrack => app.media.send(MediaCommand::Previous),
                        RadialAction::MuteAudio => {
                            let accent = app.config.appearance.effective_accent();
                            if let Some(osd) = &mut app.osd {
                                osd.toggle_mute(
                                    app.config.appearance.show_osd,
                                    accent,
                                    app.monitor_rect,
                                );
                            }
                        }
                        RadialAction::ControlCenter => {
                            let accent = app.config.appearance.effective_accent();
                            let bg_style = app.config.top_island.bg_style;
                            let bg_style_end = app.config.top_island.bg_style_end;
                            let bg_opacity = app.config.top_island.bg_opacity;
                            let (ax, ty) = app
                                .top_island
                                .as_ref()
                                .map(|ti| (ti.anchor_center_x(), ti.bottom_y()))
                                .unwrap_or((app.monitor_rect.right / 2, 46));
                            if let Some(cc) = &mut app.control_center {
                                cc.toggle(
                                    accent,
                                    bg_style,
                                    bg_style_end,
                                    bg_opacity,
                                    ax,
                                    ty,
                                    app.monitor_rect,
                                );
                            }
                        }
                        RadialAction::Screenshot => launch_app("ms-screenclip:", ""),
                        RadialAction::Settings => {
                            if let Some(st) = &mut app.settings {
                                st.open(app.config.clone(), app.monitor_rect);
                            }
                        }
                        RadialAction::Explorer => launch_app("explorer.exe", ""),
                        RadialAction::Launcher => {
                            if let Some(ln) = &mut app.launcher {
                                ln.toggle(app.monitor_rect);
                            }
                        }
                        RadialAction::LockPc => {
                            launch_app("rundll32.exe", "user32.dll,LockWorkStation");
                        }
                        RadialAction::ShowDesktop => {
                            launch_app(
                                "explorer.exe",
                                "shell:::{3080F90D-D7AD-11D9-BD98-0000947B0057}",
                            );
                        }
                        RadialAction::TaskManager => launch_app("taskmgr.exe", ""),
                    }
                }
            }
            LRESULT(0)
        }
        WM_SETTINGS_TEST_NOTIF => {
            let accent = app.config.appearance.effective_accent();
            let text = if app.config.top_island.notif_show_body {
                "PillDock · Notifica di test · Le notifiche di Windows appaiono qui!".to_string()
            } else {
                "PillDock · Notifica di test".to_string()
            };
            match app.config.top_island.notch_style {
                NotchStyle::Classic => {
                    if let Some(ti) = &mut app.top_island {
                        ti.show_notification(text, app.config.top_island.notif_duration_ms, accent);
                    }
                }
                NotchStyle::PixelPerch => {
                    if let Some(pp) = &mut app.pixel_perch {
                        pp.show_notification(text, app.config.top_island.notif_duration_ms, accent);
                    }
                }
            }
            LRESULT(0)
        }
        WM_SETTINGS_REFRESH_WALLPAPER => {
            crate::ui::chrome::invalidate_wallpaper_backdrop();
            app.wallpaper_watcher
                .force_refresh(app.config.appearance.wallpaper_accent_boost);
            app.render();
            if let Some(st) = &mut app.settings {
                st.render_now();
            }
            LRESULT(0)
        }
        WM_INPUT => {
            let enabled = app.config.alt_tab.enabled
                && !is_hook_game_active();
            if let Some(ev) = app.touchpad.on_wm_input(lparam, enabled) {
                match ev {
                    TouchpadEvent::Step { reverse } => {
                        dismiss_native_alt_tab();
                        app.monitor_rect = primary_monitor_rect();
                        let ignore = app.ignore_hwnds();
                        let accent = app.config.appearance.effective_accent();
                        let cfg = app.config.alt_tab.clone();
                        let mon = app.monitor_rect;
                        if let Some(at) = &mut app.alt_tab {
                            at.set_touchpad_mode(true);
                            at.step(reverse, &cfg, accent, &ignore, mon);
                        }
                    }
                    TouchpadEvent::Commit => {
                        if let Some(at) = &mut app.alt_tab {
                            at.commit();
                        }
                    }
                    TouchpadEvent::SwipeUp => {
                        // 3-finger swipe up -> Windows Task View (Win + Tab)
                        send_win_combo(VK_TAB.0);
                    }
                    TouchpadEvent::SwipeDown => {
                        // 3-finger swipe down -> Show/Restore Desktop (Win + D)
                        send_win_combo(b'D' as u16);
                    }
                }
            }
            LRESULT(0)
        }
        WM_ALT_TAB_STEP => {
            let reverse = wparam.0 != 0;
            app.monitor_rect = primary_monitor_rect();
            let ignore = app.ignore_hwnds();
            let accent = app.config.appearance.effective_accent();
            let cfg = app.config.alt_tab.clone();
            let mon = app.monitor_rect;
            if let Some(at) = &mut app.alt_tab {
                at.set_touchpad_mode(false);
                at.step(reverse, &cfg, accent, &ignore, mon);
            }
            LRESULT(0)
        }
        WM_ALT_TAB_COMMIT => {
            if let Some(at) = &mut app.alt_tab {
                at.commit();
            }
            LRESULT(0)
        }
        WM_ALT_TAB_CANCEL => {
            if let Some(at) = &mut app.alt_tab {
                at.cancel();
            }
            LRESULT(0)
        }
        WM_ALT_TAB_DIR => {
            if let Some(at) = &mut app.alt_tab {
                match wparam.0 {
                    1 => at.move_selection(-1, 0),
                    2 => at.move_selection(1, 0),
                    3 => at.move_selection(0, -1),
                    4 => at.move_selection(0, 1),
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_QUICKLOOK_TOGGLE => {
            if !app.config.quicklook.enabled {
                return LRESULT(0);
            }
            let already_open = app
                .quicklook
                .as_ref()
                .map(|q| q.is_visible())
                .unwrap_or(false);
            if already_open {
                if let Some(ql) = &mut app.quicklook {
                    ql.hide();
                }
            } else if let Some(path) = query_selected_file() {
                app.monitor_rect = primary_monitor_rect();
                let bg_style = app.config.top_island.bg_style;
                let bg_style_end = app.config.top_island.bg_style_end;
                let bg_opacity = app.config.top_island.bg_opacity.max(0.86);
                let accent = app.config.appearance.effective_accent();
                if let Some(ql) = &mut app.quicklook {
                    ql.show_file(
                        path,
                        app.monitor_rect,
                        bg_style,
                        bg_style_end,
                        bg_opacity,
                        accent,
                    );
                }
            }
            LRESULT(0)
        }
        WM_QUICKLOOK_CLOSE => {
            let _ = KillTimer(hwnd, TIMER_QUICKLOOK_REFRESH);
            if let Some(ql) = &mut app.quicklook {
                ql.hide();
            }
            LRESULT(0)
        }
        WM_QUICKLOOK_REFRESH => {
            if app.quicklook.as_ref().map(|q| q.is_visible()).unwrap_or(false) {
                SetTimer(hwnd, TIMER_QUICKLOOK_REFRESH, 35, None);
            }
            LRESULT(0)
        }
        WM_QUICKLOOK_OPEN_DEFAULT => {
            if let Some(ql) = &mut app.quicklook {
                ql.open_current_with_default();
            }
            LRESULT(0)
        }
        WM_QUICKLOOK_LOADED => {
            if let Some(ql) = &mut app.quicklook {
                ql.on_worker_loaded();
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            app.cleanup_hooks();
            app.taskbar_guard.set_hidden(false);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
