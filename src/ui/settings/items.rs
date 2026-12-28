use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ToggleId {
    DockBounce,
    DockCursorGlow,
    DockHoverPreview,
    TopEnabled,
    TopShowSeconds,
    TopShowBattery,
    TopShowBatteryPct,
    TopShowVolume,
    TopShowTrayBtn,
    TopShowSysMonitor,
    TopShowWeather,
    TopShowCollapseBtn,
    TopShowTimerBtn,
    TopWinNotif,
    TopNotifBody,
    TopNotifHideNative,
    TopLiveLyrics,
    MusicCardLyrics,
    PerchQuickBar,
    StartShowDockBtn,
    StartUseCustom,
    StartInterceptWin,
    StartShowSearch,
    StartShowPinned,
    StartShowAllApps,
    StartShowFooter,
    StartHideSystemUtils,
    RadialEnabled,
    MusicShowPill,
    ShowOsd,
    MagEnabled,
    AudioVizEnabled,
    IslandEventsEnabled,
    ActiveWindowBorder,
    BorderAurora,
    FocusDimmerEnabled,
    TimerSound,
    StickyNoteEnabled,
    StickyNoteAlwaysOnTop,
    StickyNoteLocked,
    WallpaperAccentEnabled,
    WallpaperAccentAutoRefresh,
    LiquidCursorSpecular,
    AltTabLivePreviews,
    AltTabShowCloseBtn,
    AltTabShowAllDesktops,
    QuickLookEnabled,
    TaskMgrInterceptShortcut,
    HideNativeTaskbar,
    HideOnFullscreen,
    Autostart,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum SegId {
    ThemePreset,
    SurfaceMode,
    DockIndicator,
    DockAutoHide,
    DockClickAction,
    TopPosition,
    TopMode,
    TopClockFormat,
    TopTrayExpand,
    TopTrayPosition,
    TopNotchStyle,
    PerchHeaderLayout,
    StartPinnedCols,
    MusicPosition,
    MusicCorner,
    TimerPresets,
    AltTabMode,
    AltTabStyle,
    AltTabCols,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum BgTarget {
    Dock,
    TopIsland,
    StartMenu,
    AltTab,
    RadialMenu,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ActionId {
    RefreshWallpaperAccent,
    TestNotification,
    RestoreHiddenStartApps,
    OpenTaskMgr,
    ResetRadial,
    ResetAllDefaults,
    OpenConfigJson,
}

pub(super) struct CardDef {
    pub title: &'static str,
    pub rows: Vec<RowDef>,
}

pub(super) enum RowDef {
    Toggle {
        id: ToggleId,
        title: &'static str,
        desc: &'static str,
        value: bool,
        enabled: bool,
    },
    Slider {
        id: SliderId,
        enabled: bool,
    },
    Segmented {
        id: SegId,
        title: Option<&'static str>,
        options: Vec<(&'static str, bool)>,
        hint: &'static str,
        enabled: bool,
    },
    BgPicker {
        target: BgTarget,
        supports_gradient: bool,
        gradient_on: bool,
        editing_right: bool,
        selected: BackgroundStyle,
        enabled: bool,
    },
    AccentSwatches {
        selected: AccentColor,
        wallpaper_override: bool,
    },
    RadialEditor {
        enabled: bool,
    },
    ActionButtons {
        buttons: Vec<(ActionId, &'static str, bool, bool)>, // (id, label, is_danger, enabled)
    },
}

impl SettingsWindow {
    pub(super) fn build_cards(&self) -> Vec<CardDef> {
        match self.tab {
            SettingsTab::Aspetto => self.cards_aspetto(),
            SettingsTab::Dock => self.cards_dock(),
            SettingsTab::Pillola => self.cards_pillola(),
            SettingsTab::Start => self.cards_start(),
            SettingsTab::Musica => self.cards_musica(),
            SettingsTab::Effetti => self.cards_effetti(),
            SettingsTab::Strumenti => self.cards_strumenti(),
            SettingsTab::Sistema => self.cards_sistema(),
        }
    }

    fn cards_aspetto(&self) -> Vec<CardDef> {
        let wp_on = self.config.appearance.wallpaper_accent_enabled;
        vec![
            CardDef {
                title: "Temi pronti",
                rows: vec![RowDef::Segmented {
                    id: SegId::ThemePreset,
                    title: None,
                    options: vec![
                        (
                            ThemePreset::ObsidianMinimal.label(),
                            ThemePreset::ObsidianMinimal.matches(&self.config),
                        ),
                        (
                            ThemePreset::IceNord.label(),
                            ThemePreset::IceNord.matches(&self.config),
                        ),
                        (
                            ThemePreset::NeonViolet.label(),
                            ThemePreset::NeonViolet.matches(&self.config),
                        ),
                        (
                            ThemePreset::LiquidGlass.label(),
                            ThemePreset::LiquidGlass.matches(&self.config),
                        ),
                    ],
                    hint: "Applica in un click sfondo, colore d'accento e opacità coordinati su Dock, Pillola e Start.",
                    enabled: true,
                }],
            },
            CardDef {
                title: "Superficie",
                rows: {
                    let sm = self.config.appearance.surface_mode;
                    let is_lg = sm == SurfaceMode::LiquidGlass;
                    vec![
                        RowDef::Segmented {
                            id: SegId::SurfaceMode,
                            title: None,
                            options: vec![
                                ("Classic", sm == SurfaceMode::Classic),
                                ("Satinato", sm == SurfaceMode::Frosted),
                                ("Liquid Glass", is_lg),
                            ],
                            hint: match sm {
                                SurfaceMode::Classic => "Materiale standard ad alta opacità.",
                                SurfaceMode::Frosted => "Vetro satinato opaco con bordo sottile.",
                                SurfaceMode::LiquidGlass => "Vetro rifratto con bordo speculare e profondità.",
                            },
                            enabled: true,
                        },
                        RowDef::Slider {
                            id: SliderId::LiquidRefraction,
                            enabled: is_lg,
                        },
                        RowDef::Toggle {
                            id: ToggleId::LiquidCursorSpecular,
                            title: "Riflesso al cursore",
                            desc: "Illumina il bordo del vetro seguendo la posizione del puntatore.",
                            value: self.config.appearance.liquid_cursor_specular,
                            enabled: is_lg,
                        },
                    ]
                },
            },
            CardDef {
                title: "Colore d'accento",
                rows: vec![RowDef::AccentSwatches {
                    selected: self.config.appearance.accent_color,
                    wallpaper_override: wp_on,
                }],
            },
            CardDef {
                title: "Accento dinamico dallo sfondo (Material You)",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::WallpaperAccentEnabled,
                        title: "Estrai colore dallo sfondo desktop",
                        desc: "Adatta automaticamente l'accento al colore dominante del tuo wallpaper.",
                        value: wp_on,
                        enabled: true,
                    },
                    RowDef::Toggle {
                        id: ToggleId::WallpaperAccentAutoRefresh,
                        title: "Aggiorna al cambio sfondo",
                        desc: "Ricalcola la tinta in automatico quando cambi wallpaper in Windows.",
                        value: self.config.appearance.wallpaper_accent_auto_refresh,
                        enabled: wp_on,
                    },
                    RowDef::Slider {
                        id: SliderId::WallpaperBoost,
                        enabled: wp_on,
                    },
                    RowDef::ActionButtons {
                        buttons: vec![(
                            ActionId::RefreshWallpaperAccent,
                            "Aggiorna colore dallo sfondo ora",
                            false,
                            true,
                        )],
                    },
                ],
            },
        ]
    }

    fn cards_dock(&self) -> Vec<CardDef> {
        let dock_grad = self.config.appearance.bg_style_end.is_some();
        let dock_swatch = if dock_grad && self.dock_bg_edit_right {
            self.config
                .appearance
                .bg_style_end
                .unwrap_or(self.config.appearance.bg_style)
        } else {
            self.config.appearance.bg_style
        };

        let ind = self.config.appearance.indicator_style;
        let ind_hint = match ind {
            IndicatorStyle::Dot => "Mostra un piccolo punto luminoso sotto ogni app aperta.",
            IndicatorStyle::Bar => "Mostra una barretta orizzontale più larga per la finestra in primo piano.",
            IndicatorStyle::Glow => "Illumina il fondo dell'icona con un bagliore diffuso del colore d'accento.",
        };

        let ah = self.config.behavior.auto_hide_mode;
        let ah_hint = match ah {
            AutoHideMode::AlwaysHide => "Sempre nascosto; riappare portando il cursore sul bordo inferiore.",
            AutoHideMode::Smart => "Si nasconde solo quando una finestra massimizzata o vicina lo copre.",
            AutoHideMode::AlwaysVisible => "Resta sempre visibile sul bordo inferiore dello schermo.",
        };

        let ca = self.config.behavior.click_action;
        let ca_hint = match ca {
            DockClickAction::Minimize => "Cliccare un'app già in primo piano la riduce a icona.",
            DockClickAction::NewWindow => "Cliccare un'app già aperta apre una nuova istanza o finestra.",
        };

        vec![
            CardDef {
                title: "Dimensioni e proporzioni",
                rows: vec![
                    RowDef::Slider { id: SliderId::DockHeight, enabled: true },
                    RowDef::Slider { id: SliderId::DockIconSize, enabled: true },
                    RowDef::Slider { id: SliderId::DockItemWidth, enabled: true },
                    RowDef::Slider { id: SliderId::DockBottomMargin, enabled: true },
                    RowDef::Slider { id: SliderId::DockRoundness, enabled: true },
                    RowDef::Slider { id: SliderId::DockOpacity, enabled: true },
                ],
            },
            CardDef {
                title: "Sfondo del Dock",
                rows: vec![RowDef::BgPicker {
                    target: BgTarget::Dock,
                    supports_gradient: true,
                    gradient_on: dock_grad,
                    editing_right: self.dock_bg_edit_right,
                    selected: dock_swatch,
                    enabled: true,
                }],
            },
            CardDef {
                title: "Indicatore app attive",
                rows: vec![RowDef::Segmented {
                    id: SegId::DockIndicator,
                    title: None,
                    options: vec![
                        ("Puntino", ind == IndicatorStyle::Dot),
                        ("Barretta", ind == IndicatorStyle::Bar),
                        ("Bagliore", ind == IndicatorStyle::Glow),
                    ],
                    hint: ind_hint,
                    enabled: true,
                }],
            },
            CardDef {
                title: "Visibilità e comportamento",
                rows: vec![
                    RowDef::Segmented {
                        id: SegId::DockAutoHide,
                        title: Some("Modalità scomparsa"),
                        options: vec![
                            ("Auto-hide", ah == AutoHideMode::AlwaysHide),
                            ("Smart", ah == AutoHideMode::Smart),
                            ("Fisso", ah == AutoHideMode::AlwaysVisible),
                        ],
                        hint: ah_hint,
                        enabled: true,
                    },
                    RowDef::Slider {
                        id: SliderId::HideDelay,
                        enabled: ah != AutoHideMode::AlwaysVisible,
                    },
                    RowDef::Segmented {
                        id: SegId::DockClickAction,
                        title: Some("Click su app già attiva"),
                        options: vec![
                            ("Minimizza", ca == DockClickAction::Minimize),
                            ("Nuova finestra", ca == DockClickAction::NewWindow),
                        ],
                        hint: ca_hint,
                        enabled: true,
                    },
                ],
            },
            CardDef {
                title: "Animazioni e anteprime",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::DockBounce,
                        title: "Rimbalzo all'apertura",
                        desc: "Anima l'icona con un breve salto quando avvii un'applicazione.",
                        value: self.config.appearance.bounce_enabled,
                        enabled: true,
                    },
                    RowDef::Toggle {
                        id: ToggleId::DockCursorGlow,
                        title: "Bagliore sotto il cursore",
                        desc: "Aggiunge un riflesso morbido che segue il mouse lungo la barra.",
                        value: self.config.appearance.cursor_glow_enabled,
                        enabled: true,
                    },
                    RowDef::Toggle {
                        id: ToggleId::DockHoverPreview,
                        title: "Anteprima finestre al passaggio",
                        desc: "Mostra la miniatura delle finestre aperte passando sopra un'icona.",
                        value: self.config.appearance.hover_preview_enabled,
                        enabled: true,
                    },
                ],
            },
        ]
    }

    fn cards_pillola(&self) -> Vec<CardDef> {
        let on = self.config.top_island.enabled;
        let pos = self.config.top_island.position;
        let pos_hint = match pos {
            TopIslandPosition::Left => "Ancora la Pillola nell'angolo in alto a sinistra.",
            TopIslandPosition::Center => "Centra la Pillola in alto come una Dynamic Island.",
            TopIslandPosition::Right => "Ancora la Pillola nell'angolo in alto a destra.",
        };

        let tm = self.config.top_island.mode;
        let tm_hint = match tm {
            TopIslandMode::CompactClock => "Mostra solo l'ora; si espande al passaggio del mouse.",
            TopIslandMode::AlwaysFull => "Resta sempre aperta con tutti gli elementi attivi visibili.",
            TopIslandMode::FullAutoHide => "Si nasconde fuori dallo schermo e scende toccando il bordo alto.",
        };

        let cf = self.config.top_island.clock_format;
        let cf_hint = match cf {
            ClockFormat::Full24h => "Formato europeo completo, es. 19:45 · Sab 26 Dic.",
            ClockFormat::Full12h => "Formato 12 ore con AM/PM e data breve.",
            ClockFormat::TimeOnly24h => "Mostra solo l'orario compatto per risparmiare spazio.",
        };

        let ts = self.config.top_island.tray_expand_style;
        let ts_hint = match ts {
            TrayExpandStyle::Horizontal => "Apre le icone tray in una striscia orizzontale.",
            TrayExpandStyle::Vertical => "Apre le icone tray in un menu a discesa verticale.",
        };

        let tp = self.config.top_island.tray_position;
        let tp_hint = match tp {
            TrayPosition::Left => "Posiziona il pulsante delle app in background sul lato sinistro.",
            TrayPosition::Right => "Posiziona il pulsante delle app in background sul lato destro.",
        };

        let top_grad = self.config.top_island.bg_style_end.is_some();
        let top_swatch = if top_grad && self.top_bg_edit_right {
            self.config
                .top_island
                .bg_style_end
                .unwrap_or(self.config.top_island.bg_style)
        } else {
            self.config.top_island.bg_style
        };

        let notif_on = on && self.config.top_island.show_win_notifications;
        let ns = self.config.top_island.notch_style;
        let is_classic = ns == NotchStyle::Classic;
        let ns_hint = match ns {
            NotchStyle::Classic => "Pillola flottante staccata dal bordo superiore dello schermo.",
            NotchStyle::PixelPerch => "Notch agganciato al bordo alto con pannello rapido espandibile.",
        };
        let perch_on = on && !is_classic;
        let classic_on = on && is_classic;
        let ts_hint = if !is_classic {
            "Disponibile con stile Notch Classic."
        } else {
            ts_hint
        };
        let tp_hint = if !is_classic {
            "Disponibile con stile Notch Classic."
        } else {
            tp_hint
        };
        let hl = self.config.top_island.perch_header_layout;
        let hl_hint = match hl {
            PerchHeaderLayout::Standard => "Ora e data a sinistra, meteo e icone a destra.",
            PerchHeaderLayout::Centered => "Informazioni principali centrate nel pannello.",
            PerchHeaderLayout::Reversed => "Meteo a sinistra, ora e data sul lato destro.",
        };

        vec![
            CardDef {
                title: "Attivazione e posizione",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::TopEnabled,
                        title: "Mostra Pillola superiore",
                        desc: "Attiva la barra dinamica in cima allo schermo con ora, stato e controlli.",
                        value: on,
                        enabled: true,
                    },
                    RowDef::Segmented {
                        id: SegId::TopPosition,
                        title: Some("Posizione sullo schermo"),
                        options: vec![
                            ("Sinistra", pos == TopIslandPosition::Left),
                            ("Centro", pos == TopIslandPosition::Center),
                            ("Destra", pos == TopIslandPosition::Right),
                        ],
                        hint: pos_hint,
                        enabled: on,
                    },
                    RowDef::Segmented {
                        id: SegId::TopMode,
                        title: Some("Modalità di visibilità"),
                        options: vec![
                            ("Compatta", tm == TopIslandMode::CompactClock),
                            ("Intera", tm == TopIslandMode::AlwaysFull),
                            ("Auto-hide", tm == TopIslandMode::FullAutoHide),
                        ],
                        hint: tm_hint,
                        enabled: on,
                    },
                ],
            },
            CardDef {
                title: "Stile Notch",
                rows: vec![
                    RowDef::Segmented {
                        id: SegId::TopNotchStyle,
                        title: None,
                        options: vec![
                            ("Classic", ns == NotchStyle::Classic),
                            ("PixelPerch", ns == NotchStyle::PixelPerch),
                        ],
                        hint: ns_hint,
                        enabled: on,
                    },
                    RowDef::Slider { id: SliderId::PerchScale, enabled: perch_on },
                    RowDef::Segmented {
                        id: SegId::PerchHeaderLayout,
                        title: Some("Disposizione Ora, Data e Meteo"),
                        options: vec![
                            ("Standard", hl == PerchHeaderLayout::Standard),
                            ("Centrato", hl == PerchHeaderLayout::Centered),
                            ("Invertito", hl == PerchHeaderLayout::Reversed),
                        ],
                        hint: hl_hint,
                        enabled: perch_on,
                    },
                    RowDef::Toggle {
                        id: ToggleId::PerchQuickBar,
                        title: "Barra azioni rapide",
                        desc: "Mostra scorciatoie dirette per Controlli, Calendario, Meteo, Timer e Note.",
                        value: self.config.top_island.perch_show_quick_bar,
                        enabled: perch_on,
                    },
                ],
            },
            CardDef {
                title: "Orologio",
                rows: vec![
                    RowDef::Segmented {
                        id: SegId::TopClockFormat,
                        title: None,
                        options: vec![
                            ("24h + Data", cf == ClockFormat::Full24h),
                            ("12h + Data", cf == ClockFormat::Full12h),
                            ("Solo ora", cf == ClockFormat::TimeOnly24h),
                        ],
                        hint: cf_hint,
                        enabled: on,
                    },
                    RowDef::Toggle {
                        id: ToggleId::TopShowSeconds,
                        title: "Mostra i secondi",
                        desc: "Aggiunge i secondi accanto all'ora (es. 19:45:12).",
                        value: self.config.top_island.show_seconds,
                        enabled: on,
                    },
                ],
            },
            CardDef {
                title: "Elementi visibili nella Pillola",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::TopShowBattery,
                        title: "Indicatore batteria",
                        desc: "Mostra stato di carica e livello residuo sui portatili.",
                        value: self.config.top_island.show_battery,
                        enabled: on,
                    },
                    RowDef::Toggle {
                        id: ToggleId::TopShowBatteryPct,
                        title: "Percentuale batteria",
                        desc: "Affianca il numero percentuale all'icona batteria.",
                        value: self.config.top_island.show_battery_pct,
                        enabled: on && self.config.top_island.show_battery,
                    },
                    RowDef::Toggle {
                        id: ToggleId::TopShowVolume,
                        title: "Controllo volume",
                        desc: if is_classic {
                            "Mostra l'icona audio regolabile direttamente con la rotella."
                        } else {
                            "Disponibile con stile Notch Classic (usa la rotella su PixelPerch)."
                        },
                        value: self.config.top_island.show_volume,
                        enabled: classic_on,
                    },
                    RowDef::Toggle {
                        id: ToggleId::TopShowSysMonitor,
                        title: "Monitor risorse (CPU / RAM)",
                        desc: if is_classic {
                            "Visualizza l'utilizzo in tempo reale di processore e memoria."
                        } else {
                            "Disponibile con stile Notch Classic."
                        },
                        value: self.config.top_island.show_sys_monitor,
                        enabled: classic_on,
                    },
                    RowDef::Toggle {
                        id: ToggleId::TopShowWeather,
                        title: "Meteo locale",
                        desc: "Mostra temperatura e condizione meteo corrente nella barra.",
                        value: self.config.top_island.show_weather,
                        enabled: on,
                    },
                    RowDef::Toggle {
                        id: ToggleId::TopShowTimerBtn,
                        title: "Pulsante Timer / Pomodoro",
                        desc: "Aggiunge l'accesso rapido al conto alla rovescia nella Pillola.",
                        value: self.config.top_island.show_timer_btn,
                        enabled: on,
                    },
                    RowDef::Toggle {
                        id: ToggleId::TopShowCollapseBtn,
                        title: "Freccia riduci (^)",
                        desc: if is_classic {
                            "Permette di richiudere manualmente la Pillola con un click."
                        } else {
                            "Disponibile con stile Notch Classic."
                        },
                        value: self.config.top_island.show_collapse_btn,
                        enabled: classic_on,
                    },
                    RowDef::Toggle {
                        id: ToggleId::TopShowTrayBtn,
                        title: "App in background (System Tray)",
                        desc: "Raccoglie le icone dell'area di notifica di Windows dentro la Pillola.",
                        value: self.config.top_island.show_tray_btn,
                        enabled: on,
                    },
                    RowDef::Segmented {
                        id: SegId::TopTrayExpand,
                        title: Some("Espansione app in background"),
                        options: vec![
                            ("Orizzontale", ts == TrayExpandStyle::Horizontal),
                            ("Verticale", ts == TrayExpandStyle::Vertical),
                        ],
                        hint: ts_hint,
                        enabled: classic_on && self.config.top_island.show_tray_btn,
                    },
                    RowDef::Segmented {
                        id: SegId::TopTrayPosition,
                        title: Some("Lato pulsante tray"),
                        options: vec![
                            ("Sinistra", tp == TrayPosition::Left),
                            ("Destra", tp == TrayPosition::Right),
                        ],
                        hint: tp_hint,
                        enabled: classic_on && self.config.top_island.show_tray_btn,
                    },
                ],
            },
            CardDef {
                title: "Aspetto e sfondo",
                rows: vec![
                    RowDef::Slider { id: SliderId::TopHeight, enabled: classic_on },
                    RowDef::Slider { id: SliderId::TopOpacity, enabled: on },
                    RowDef::BgPicker {
                        target: BgTarget::TopIsland,
                        supports_gradient: true,
                        gradient_on: top_grad,
                        editing_right: self.top_bg_edit_right,
                        selected: top_swatch,
                        enabled: on,
                    },
                ],
            },
            CardDef {
                title: "Notifiche Windows nella Pillola",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::TopWinNotif,
                        title: "Mostra notifiche nella Pillola",
                        desc: "Intercetta i toast di Windows 11 e li mostra come banner nella Pillola.",
                        value: self.config.top_island.show_win_notifications,
                        enabled: on,
                    },
                    RowDef::Toggle {
                        id: ToggleId::TopNotifBody,
                        title: "Mostra anteprima del messaggio",
                        desc: "Include il testo della notifica oltre al nome dell'app mittente.",
                        value: self.config.top_island.notif_show_body,
                        enabled: notif_on,
                    },
                    RowDef::Toggle {
                        id: ToggleId::TopNotifHideNative,
                        title: "Nascondi toast nativo di Windows",
                        desc: "Sopprime il popup standard in basso a destra per evitare doppioni.",
                        value: self.config.top_island.notif_hide_native_toast,
                        enabled: notif_on,
                    },
                    RowDef::Slider { id: SliderId::NotifDuration, enabled: notif_on },
                    RowDef::ActionButtons {
                        buttons: vec![(
                            ActionId::TestNotification,
                            "Invia notifica di test",
                            false,
                            notif_on,
                        )],
                    },
                ],
            },
        ]
    }

    fn cards_start(&self) -> Vec<CardDef> {
        let custom = self.config.start_menu.use_custom_start;
        let sm_grad = self.config.start_menu.bg_style_end.is_some();
        let sm_swatch = if sm_grad && self.start_bg_edit_right {
            self.config
                .start_menu
                .bg_style_end
                .unwrap_or(self.config.start_menu.bg_style)
        } else {
            self.config.start_menu.bg_style
        };
        let cols = self.config.start_menu.pinned_cols;
        let cols_hint = match cols {
            4 => "4 icone per riga: griglia spaziosa con etichette più leggibili.",
            5 => "5 icone per riga: bilanciamento ideale tra spazio e densità.",
            _ => "6 icone per riga: compatto, mostra più app preferite insieme.",
        };

        vec![
            CardDef {
                title: "Attivazione",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::StartShowDockBtn,
                        title: "Tasto Windows sul Dock",
                        desc: "Mostra il pulsante di avvio all'estrema sinistra della barra inferiore.",
                        value: self.config.start_menu.show_dock_button,
                        enabled: true,
                    },
                    RowDef::Toggle {
                        id: ToggleId::StartUseCustom,
                        title: "Usa menu PillStart",
                        desc: "Sostituisce il menu Start nativo con il pannello leggero di PillDock.",
                        value: custom,
                        enabled: true,
                    },
                    RowDef::Toggle {
                        id: ToggleId::StartInterceptWin,
                        title: "Intercetta tasto Win sulla tastiera",
                        desc: "Premendo il tasto Windows apre PillStart al posto del menu di sistema.",
                        value: self.config.start_menu.intercept_win_key,
                        enabled: custom,
                    },
                ],
            },
            CardDef {
                title: "Dimensioni",
                rows: vec![
                    RowDef::Slider { id: SliderId::StartWidth, enabled: custom },
                    RowDef::Slider { id: SliderId::StartHeight, enabled: custom },
                    RowDef::Slider { id: SliderId::StartOpacity, enabled: custom },
                ],
            },
            CardDef {
                title: "Sfondo di PillStart",
                rows: vec![RowDef::BgPicker {
                    target: BgTarget::StartMenu,
                    supports_gradient: true,
                    gradient_on: sm_grad,
                    editing_right: self.start_bg_edit_right,
                    selected: sm_swatch,
                    enabled: custom,
                }],
            },
            CardDef {
                title: "Sezioni visibili",
                rows: vec![
                    RowDef::Segmented {
                        id: SegId::StartPinnedCols,
                        title: Some("Colonne app preferite"),
                        options: vec![("4", cols == 4), ("5", cols == 5), ("6", cols == 6)],
                        hint: cols_hint,
                        enabled: custom && self.config.start_menu.show_pinned,
                    },
                    RowDef::Toggle {
                        id: ToggleId::StartShowSearch,
                        title: "Barra di ricerca",
                        desc: "Mostra il campo di filtro rapido in cima a PillStart.",
                        value: self.config.start_menu.show_search,
                        enabled: custom,
                    },
                    RowDef::Toggle {
                        id: ToggleId::StartShowPinned,
                        title: "Griglia Preferiti",
                        desc: "Visualizza le applicazioni fissate per l'avvio immediato.",
                        value: self.config.start_menu.show_pinned,
                        enabled: custom,
                    },
                    RowDef::Toggle {
                        id: ToggleId::StartShowAllApps,
                        title: "Elenco tutte le app",
                        desc: "Include la lista alfabetica completa delle app installate.",
                        value: self.config.start_menu.show_all_apps,
                        enabled: custom,
                    },
                    RowDef::Toggle {
                        id: ToggleId::StartShowFooter,
                        title: "Barra utente e alimentazione",
                        desc: "Mostra profilo, sospensione, riavvio e arresto in fondo al menu.",
                        value: self.config.start_menu.show_footer,
                        enabled: custom,
                    },
                ],
            },
            CardDef {
                title: "Catalogo e filtri app",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::StartHideSystemUtils,
                        title: "Nascondi utility di sistema e updater",
                        desc: "Esclude voci di rumore come disinstallatori, updater, recovery e strumenti amministrativi.",
                        value: self.config.start_menu.hide_system_utilities,
                        enabled: custom,
                    },
                    RowDef::ActionButtons {
                        buttons: vec![(
                            ActionId::RestoreHiddenStartApps,
                            "Ripristina app nascoste",
                            false,
                            custom && !self.config.start_menu.hidden_apps.is_empty(),
                        )],
                    },
                ],
            },
        ]
    }

    fn cards_musica(&self) -> Vec<CardDef> {
        let m_on = self.config.appearance.show_music_pill;
        let mp = self.config.music_card.position;
        let mp_hint = match mp {
            MusicPosition::DockLeft => "Affianca il player compatto sul lato sinistro del Dock.",
            MusicPosition::DockRight => "Affianca il player compatto sul lato destro del Dock.",
            MusicPosition::Floating => "Mostra una card musicale separata ancorata a un angolo dello schermo.",
        };
        let is_float = m_on && mp == MusicPosition::Floating;
        let mc_corner = self.config.music_card.corner;
        let corner_hint = if is_float {
            "Scegli l'angolo dello schermo dove ancorare la Music Card flottante."
        } else {
            "Disponibile quando la posizione del modulo musica è impostata su Flottante."
        };
        let viz_on = self.config.appearance.audio_visualizer_enabled;

        vec![
            CardDef {
                title: "Modulo Musica",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::MusicShowPill,
                        title: "Mostra controlli musicali",
                        desc: "Visualizza copertina, titolo e pulsanti Play/Pausa per l'audio attivo.",
                        value: m_on,
                        enabled: true,
                    },
                    RowDef::Segmented {
                        id: SegId::MusicPosition,
                        title: Some("Posizione"),
                        options: vec![
                            ("Dock SX", mp == MusicPosition::DockLeft),
                            ("Dock DX", mp == MusicPosition::DockRight),
                            ("Flottante", mp == MusicPosition::Floating),
                        ],
                        hint: mp_hint,
                        enabled: m_on,
                    },
                    RowDef::Segmented {
                        id: SegId::MusicCorner,
                        title: Some("Angolo card flottante"),
                        options: vec![
                            ("Alto SX", is_float && mc_corner == MusicCardCorner::TopLeft),
                            ("Alto DX", is_float && mc_corner == MusicCardCorner::TopRight),
                            ("Basso SX", is_float && mc_corner == MusicCardCorner::BottomLeft),
                            ("Basso DX", is_float && mc_corner == MusicCardCorner::BottomRight),
                        ],
                        hint: corner_hint,
                        enabled: is_float,
                    },
                ],
            },
            CardDef {
                title: "Live Lyrics (testi sincronizzati)",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::TopLiveLyrics,
                        title: "Testi nella Pillola superiore",
                        desc: "Mostra la riga del testo sincronizzata in tempo reale durante la riproduzione.",
                        value: self.config.top_island.show_live_lyrics,
                        enabled: self.config.top_island.enabled,
                    },
                    RowDef::Toggle {
                        id: ToggleId::MusicCardLyrics,
                        title: "Testi nella Music Card",
                        desc: "Mostra una vista sincronizzata a 3 righe direttamente nella card musica.",
                        value: self.config.appearance.music_card_lyrics,
                        enabled: m_on,
                    },
                ],
            },
            CardDef {
                title: "Visualizzatore audio Ferrofluid",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::AudioVizEnabled,
                        title: "Onde Ferrofluid reattive",
                        desc: "Anima un bordo fluido che reagisce alle frequenze dell'audio di sistema.",
                        value: viz_on,
                        enabled: true,
                    },
                    RowDef::Slider {
                        id: SliderId::AudioVizIntensity,
                        enabled: viz_on,
                    },
                ],
            },
        ]
    }

    fn cards_effetti(&self) -> Vec<CardDef> {
        let mag_on = self.config.appearance.magnification_enabled;
        let border_on = self.config.appearance.active_window_border;
        let dimmer_on = self.config.appearance.focus_dimmer_enabled;

        vec![
            CardDef {
                title: "Feedback visivo e interazioni",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::ShowOsd,
                        title: "OSD Volume e Luminosità",
                        desc: "Mostra un indicatore elegante su schermo quando regoli audio o luminosità.",
                        value: self.config.appearance.show_osd,
                        enabled: true,
                    },
                    RowDef::Toggle {
                        id: ToggleId::IslandEventsEnabled,
                        title: "Eventi dinamici nella Pillola",
                        desc: "Espande la Pillola su eventi di sistema come batteria scarica o dispositivi.",
                        value: self.config.appearance.island_events_enabled,
                        enabled: self.config.top_island.enabled,
                    },
                ],
            },
            CardDef {
                title: "Ingrandimento icone (Magnification)",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::MagEnabled,
                        title: "Ingrandimento al passaggio",
                        desc: "Ingrandisce progressivamente le icone del Dock vicine al puntatore.",
                        value: mag_on,
                        enabled: true,
                    },
                    RowDef::Slider { id: SliderId::MagScale, enabled: mag_on },
                    RowDef::Slider { id: SliderId::MagTilt, enabled: mag_on },
                ],
            },
            CardDef {
                title: "Bordo finestra attiva",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::ActiveWindowBorder,
                        title: "Evidenzia finestra in primo piano",
                        desc: "Disegna un contorno luminoso attorno alla finestra attualmente attiva.",
                        value: border_on,
                        enabled: true,
                    },
                    RowDef::Toggle {
                        id: ToggleId::BorderAurora,
                        title: "Gradiente Aurora animato",
                        desc: "Sostituisce il colore fisso con una sfumatura multicolore fluida.",
                        value: self.config.appearance.border_aurora,
                        enabled: border_on,
                    },
                    RowDef::Slider { id: SliderId::BorderThickness, enabled: border_on },
                    RowDef::Slider { id: SliderId::BorderGlow, enabled: border_on },
                ],
            },
            CardDef {
                title: "Focus Dimmer",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::FocusDimmerEnabled,
                        title: "Oscura le finestre sullo sfondo",
                        desc: "Attenua tutto ciò che è dietro la finestra attiva per ridurre le distrazioni.",
                        value: dimmer_on,
                        enabled: true,
                    },
                    RowDef::Slider { id: SliderId::FocusDimmerOpacity, enabled: dimmer_on },
                ],
            },
        ]
    }

    fn cards_strumenti(&self) -> Vec<CardDef> {
        let rad_on = self.config.radial_menu.enabled;
        let rad_grad = self.config.radial_menu.bg_style_end.is_some();
        let rad_swatch = if rad_grad && self.radial_bg_edit_right {
            self.config
                .radial_menu
                .bg_style_end
                .unwrap_or(self.config.radial_menu.bg_style)
        } else {
            self.config.radial_menu.bg_style
        };
        let at_on = self.config.alt_tab.enabled;
        let ats = self.config.alt_tab.style;
        let ats_hint = match ats {
            AltTabStyle::Grid => "Dispone tutte le finestre aperte in una griglia ordinata.",
            AltTabStyle::Panorama => "Scorre le finestre in una fascia orizzontale ampia e lineare.",
            AltTabStyle::Helix => "Vista prospettica curva con la finestra selezionata in evidenza al centro.",
        };
        let ac = self.config.alt_tab.max_columns;
        let note_on = self.config.sticky_note.enabled;
        let tp = self.config.top_island.timer_presets;

        vec![
            CardDef {
                title: "Gestione attività (Pill Task Manager)",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::TaskMgrInterceptShortcut,
                        title: "Apri Pill Task Manager con Ctrl+Shift+Esc",
                        desc: "Solo in memoria: chiudendo PillDock torna subito il Gestione Attività nativo di Windows.",
                        value: self.config.taskmgr.intercept_ctrl_shift_esc,
                        enabled: true,
                    },
                    RowDef::ActionButtons {
                        buttons: vec![(
                            ActionId::OpenTaskMgr,
                            "Apri Gestione attività",
                            false,
                            true,
                        )],
                    },
                ],
            },
            CardDef {
                title: "QuickLook (Anteprima rapida)",
                rows: vec![RowDef::Toggle {
                    id: ToggleId::QuickLookEnabled,
                    title: "Anteprima file con Spazio",
                    desc: "Premi Spazio su un file in Esplora File o sul Desktop per aprirne l'anteprima in vetro (frecce per cambiare file, Invio per aprire).",
                    value: self.config.quicklook.enabled,
                    enabled: true,
                }],
            },
            CardDef {
                title: "Menu Radiale",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::RadialEnabled,
                        title: "Attiva menu radiale",
                        desc: "Premi la rotella del mouse sul desktop per aprire le 6 scorciatoie circolari.",
                        value: rad_on,
                        enabled: true,
                    },
                    RowDef::Slider { id: SliderId::RadialOpacity, enabled: rad_on },
                    RowDef::BgPicker {
                        target: BgTarget::RadialMenu,
                        supports_gradient: true,
                        gradient_on: rad_grad,
                        editing_right: self.radial_bg_edit_right,
                        selected: rad_swatch,
                        enabled: rad_on,
                    },
                    RowDef::RadialEditor { enabled: rad_on },
                    RowDef::ActionButtons {
                        buttons: vec![(
                            ActionId::ResetRadial,
                            "Ripristina spicchi predefiniti",
                            false,
                            rad_on,
                        )],
                    },
                ],
            },
            CardDef {
                title: "Alt+Tab in Vetro (Switcher finestre)",
                rows: vec![
                    RowDef::Segmented {
                        id: SegId::AltTabMode,
                        title: Some("Switcher attivo"),
                        options: vec![
                            ("PillDock Glass", at_on),
                            ("Windows nativo", !at_on),
                        ],
                        hint: if at_on {
                            "Sostituisce Alt+Tab di sistema con lo switcher traslucido di PillDock."
                        } else {
                            "Mantiene il selettore Alt+Tab standard di Windows."
                        },
                        enabled: true,
                    },
                    RowDef::Toggle {
                        id: ToggleId::AltTabLivePreviews,
                        title: "Anteprime live DWM",
                        desc: "Mostra il contenuto aggiornato in tempo reale di ogni finestra aperta.",
                        value: self.config.alt_tab.live_previews,
                        enabled: at_on,
                    },
                    RowDef::Toggle {
                        id: ToggleId::AltTabShowCloseBtn,
                        title: "Pulsante chiudi (×) sulle card",
                        desc: "Consente di chiudere una finestra direttamente dallo switcher Alt+Tab.",
                        value: self.config.alt_tab.show_close_btn,
                        enabled: at_on,
                    },
                    RowDef::Toggle {
                        id: ToggleId::AltTabShowAllDesktops,
                        title: "Mostra finestre di tutti i desktop virtuali",
                        desc: "Include anche le finestre aperte negli altri workspace di Windows e cambia desktop automaticamente.",
                        value: self.config.alt_tab.show_all_desktops,
                        enabled: at_on,
                    },
                    RowDef::Segmented {
                        id: SegId::AltTabStyle,
                        title: Some("Layout switcher"),
                        options: vec![
                            ("Griglia", ats == AltTabStyle::Grid),
                            ("Panorama", ats == AltTabStyle::Panorama),
                            ("Helix", ats == AltTabStyle::Helix),
                        ],
                        hint: ats_hint,
                        enabled: at_on,
                    },
                    RowDef::Segmented {
                        id: SegId::AltTabCols,
                        title: Some("Colonne in vista Griglia"),
                        options: vec![
                            ("3 colonne", ac == 3),
                            ("4 colonne", ac == 4),
                            ("5 colonne", ac == 5),
                        ],
                        hint: "Numero massimo di anteprime per riga quando usi lo stile Griglia.",
                        enabled: at_on && ats == AltTabStyle::Grid,
                    },
                    RowDef::Slider { id: SliderId::AltTabCardWidth, enabled: at_on },
                    RowDef::Slider { id: SliderId::AltTabOpacity, enabled: at_on },
                    RowDef::BgPicker {
                        target: BgTarget::AltTab,
                        supports_gradient: false,
                        gradient_on: false,
                        editing_right: false,
                        selected: self.config.alt_tab.bg_style,
                        enabled: at_on,
                    },
                ],
            },
            CardDef {
                title: "Note rapide desktop",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::StickyNoteEnabled,
                        title: "Abilita note rapide",
                        desc: "Usa Ctrl + click destro sul desktop per creare o richiamare un appunto.",
                        value: note_on,
                        enabled: true,
                    },
                    RowDef::Toggle {
                        id: ToggleId::StickyNoteAlwaysOnTop,
                        title: "Sempre in primo piano",
                        desc: "Mantiene la nota visibile sopra le altre finestre aperte.",
                        value: self.config.sticky_note.always_on_top,
                        enabled: note_on,
                    },
                    RowDef::Toggle {
                        id: ToggleId::StickyNoteLocked,
                        title: "Blocca posizione",
                        desc: "Impedisce di spostare accidentalmente la nota trascinandola.",
                        value: self.config.sticky_note.locked,
                        enabled: note_on,
                    },
                    RowDef::Slider { id: SliderId::NoteWidth, enabled: note_on },
                    RowDef::Slider { id: SliderId::NoteHeight, enabled: note_on },
                    RowDef::Slider { id: SliderId::NoteFont, enabled: note_on },
                    RowDef::Slider { id: SliderId::NoteOpacity, enabled: note_on },
                ],
            },
            CardDef {
                title: "Timer e Pomodoro",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::TimerSound,
                        title: "Avviso sonoro a fine timer",
                        desc: "Riproduce un suono di notifica al termine del conto alla rovescia.",
                        value: self.config.top_island.timer_sound,
                        enabled: true,
                    },
                    RowDef::Segmented {
                        id: SegId::TimerPresets,
                        title: Some("Intervalli rapidi"),
                        options: vec![
                            ("5 / 15 / 25m", tp == [5, 15, 25]),
                            ("10 / 20 / 45m", tp == [10, 20, 45]),
                            ("15 / 30 / 60m", tp == [15, 30, 60]),
                        ],
                        hint: "I tre pulsanti rapidi proposti quando apri il pannello Timer.",
                        enabled: true,
                    },
                ],
            },
        ]
    }

    fn cards_sistema(&self) -> Vec<CardDef> {
        let reset_label = if self.confirm_reset {
            "Conferma ripristino?"
        } else {
            "Ripristina predefiniti"
        };

        vec![
            CardDef {
                title: "Integrazione con Windows",
                rows: vec![
                    RowDef::Toggle {
                        id: ToggleId::HideNativeTaskbar,
                        title: "Nascondi taskbar di Windows",
                        desc: "Nasconde la barra standard. Scorciatoia di emergenza: Ctrl+Alt+Shift+R.",
                        value: self.config.behavior.hide_native_taskbar,
                        enabled: true,
                    },
                    RowDef::Toggle {
                        id: ToggleId::HideOnFullscreen,
                        title: "Modalità gioco (schermo intero)",
                        desc: "Nasconde automaticamente Dock e Pillola quando giochi o guardi video fullscreen.",
                        value: self.config.behavior.hide_on_fullscreen,
                        enabled: true,
                    },
                    RowDef::Toggle {
                        id: ToggleId::Autostart,
                        title: "Avvia automaticamente con Windows",
                        desc: "Apre PillDock all'accesso del tuo account Windows.",
                        value: self.autostart,
                        enabled: true,
                    },
                ],
            },
            CardDef {
                title: "Configurazione e ripristino",
                rows: vec![RowDef::ActionButtons {
                    buttons: vec![
                        (ActionId::OpenConfigJson, "Apri config.json", false, true),
                        (ActionId::ResetAllDefaults, reset_label, true, true),
                    ],
                }],
            },
        ]
    }

    pub(super) fn apply_toggle(&mut self, id: ToggleId) {
        self.confirm_reset = false;
        match id {
            ToggleId::DockBounce => {
                self.config.appearance.bounce_enabled = !self.config.appearance.bounce_enabled;
            }
            ToggleId::DockCursorGlow => {
                self.config.appearance.cursor_glow_enabled =
                    !self.config.appearance.cursor_glow_enabled;
            }
            ToggleId::DockHoverPreview => {
                self.config.appearance.hover_preview_enabled =
                    !self.config.appearance.hover_preview_enabled;
            }
            ToggleId::TopEnabled => {
                self.config.top_island.enabled = !self.config.top_island.enabled;
                self.config.appearance.show_top_island = self.config.top_island.enabled;
            }
            ToggleId::TopShowSeconds => {
                self.config.top_island.show_seconds = !self.config.top_island.show_seconds;
            }
            ToggleId::TopShowBattery => {
                self.config.top_island.show_battery = !self.config.top_island.show_battery;
            }
            ToggleId::TopShowBatteryPct => {
                self.config.top_island.show_battery_pct = !self.config.top_island.show_battery_pct;
            }
            ToggleId::TopShowVolume => {
                self.config.top_island.show_volume = !self.config.top_island.show_volume;
            }
            ToggleId::TopShowTrayBtn => {
                self.config.top_island.show_tray_btn = !self.config.top_island.show_tray_btn;
            }
            ToggleId::TopShowSysMonitor => {
                self.config.top_island.show_sys_monitor = !self.config.top_island.show_sys_monitor;
            }
            ToggleId::TopShowWeather => {
                self.config.top_island.show_weather = !self.config.top_island.show_weather;
            }
            ToggleId::TopShowCollapseBtn => {
                self.config.top_island.show_collapse_btn =
                    !self.config.top_island.show_collapse_btn;
            }
            ToggleId::TopShowTimerBtn => {
                self.config.top_island.show_timer_btn = !self.config.top_island.show_timer_btn;
            }
            ToggleId::TopWinNotif => {
                self.config.top_island.show_win_notifications =
                    !self.config.top_island.show_win_notifications;
            }
            ToggleId::TopNotifBody => {
                self.config.top_island.notif_show_body = !self.config.top_island.notif_show_body;
            }
            ToggleId::TopNotifHideNative => {
                self.config.top_island.notif_hide_native_toast =
                    !self.config.top_island.notif_hide_native_toast;
            }
            ToggleId::TopLiveLyrics => {
                self.config.top_island.show_live_lyrics = !self.config.top_island.show_live_lyrics;
            }
            ToggleId::MusicCardLyrics => {
                self.config.appearance.music_card_lyrics =
                    !self.config.appearance.music_card_lyrics;
            }
            ToggleId::PerchQuickBar => {
                self.config.top_island.perch_show_quick_bar =
                    !self.config.top_island.perch_show_quick_bar;
            }
            ToggleId::StartShowDockBtn => {
                self.config.start_menu.show_dock_button = !self.config.start_menu.show_dock_button;
            }
            ToggleId::StartUseCustom => {
                self.config.start_menu.use_custom_start = !self.config.start_menu.use_custom_start;
            }
            ToggleId::StartInterceptWin => {
                self.config.start_menu.intercept_win_key =
                    !self.config.start_menu.intercept_win_key;
            }
            ToggleId::StartShowSearch => {
                self.config.start_menu.show_search = !self.config.start_menu.show_search;
            }
            ToggleId::StartShowPinned => {
                self.config.start_menu.show_pinned = !self.config.start_menu.show_pinned;
            }
            ToggleId::StartShowAllApps => {
                self.config.start_menu.show_all_apps = !self.config.start_menu.show_all_apps;
            }
            ToggleId::StartShowFooter => {
                self.config.start_menu.show_footer = !self.config.start_menu.show_footer;
            }
            ToggleId::StartHideSystemUtils => {
                self.config.start_menu.hide_system_utilities =
                    !self.config.start_menu.hide_system_utilities;
            }
            ToggleId::RadialEnabled => {
                self.config.radial_menu.enabled = !self.config.radial_menu.enabled;
                self.config.appearance.radial_menu_enabled = self.config.radial_menu.enabled;
            }
            ToggleId::MusicShowPill => {
                self.config.appearance.show_music_pill = !self.config.appearance.show_music_pill;
            }
            ToggleId::ShowOsd => {
                self.config.appearance.show_osd = !self.config.appearance.show_osd;
            }
            ToggleId::MagEnabled => {
                self.config.appearance.magnification_enabled =
                    !self.config.appearance.magnification_enabled;
            }
            ToggleId::AudioVizEnabled => {
                self.config.appearance.audio_visualizer_enabled =
                    !self.config.appearance.audio_visualizer_enabled;
            }
            ToggleId::IslandEventsEnabled => {
                self.config.appearance.island_events_enabled =
                    !self.config.appearance.island_events_enabled;
            }
            ToggleId::ActiveWindowBorder => {
                self.config.appearance.active_window_border =
                    !self.config.appearance.active_window_border;
            }
            ToggleId::BorderAurora => {
                self.config.appearance.border_aurora = !self.config.appearance.border_aurora;
            }
            ToggleId::FocusDimmerEnabled => {
                self.config.appearance.focus_dimmer_enabled =
                    !self.config.appearance.focus_dimmer_enabled;
            }
            ToggleId::TimerSound => {
                self.config.top_island.timer_sound = !self.config.top_island.timer_sound;
            }
            ToggleId::StickyNoteEnabled => {
                self.config.sticky_note.enabled = !self.config.sticky_note.enabled;
            }
            ToggleId::StickyNoteAlwaysOnTop => {
                self.config.sticky_note.always_on_top = !self.config.sticky_note.always_on_top;
            }
            ToggleId::StickyNoteLocked => {
                self.config.sticky_note.locked = !self.config.sticky_note.locked;
            }
            ToggleId::WallpaperAccentEnabled => {
                self.config.appearance.wallpaper_accent_enabled =
                    !self.config.appearance.wallpaper_accent_enabled;
            }
            ToggleId::WallpaperAccentAutoRefresh => {
                self.config.appearance.wallpaper_accent_auto_refresh =
                    !self.config.appearance.wallpaper_accent_auto_refresh;
            }
            ToggleId::LiquidCursorSpecular => {
                self.config.appearance.liquid_cursor_specular =
                    !self.config.appearance.liquid_cursor_specular;
            }
            ToggleId::AltTabLivePreviews => {
                self.config.alt_tab.live_previews = !self.config.alt_tab.live_previews;
            }
            ToggleId::AltTabShowCloseBtn => {
                self.config.alt_tab.show_close_btn = !self.config.alt_tab.show_close_btn;
            }
            ToggleId::AltTabShowAllDesktops => {
                self.config.alt_tab.show_all_desktops = !self.config.alt_tab.show_all_desktops;
            }
            ToggleId::QuickLookEnabled => {
                self.config.quicklook.enabled = !self.config.quicklook.enabled;
            }
            ToggleId::TaskMgrInterceptShortcut => {
                self.config.taskmgr.intercept_ctrl_shift_esc =
                    !self.config.taskmgr.intercept_ctrl_shift_esc;
            }
            ToggleId::HideNativeTaskbar => {
                self.config.behavior.hide_native_taskbar =
                    !self.config.behavior.hide_native_taskbar;
            }
            ToggleId::HideOnFullscreen => {
                self.config.behavior.hide_on_fullscreen = !self.config.behavior.hide_on_fullscreen;
            }
            ToggleId::Autostart => {
                self.autostart = !self.autostart;
                set_autostart_enabled(self.autostart);
            }
        }
        self.notify_owner(true);
        self.render();
    }

    pub(super) fn apply_segmented(&mut self, id: SegId, idx: usize) {
        self.confirm_reset = false;
        match id {
            SegId::ThemePreset => {
                if let Some(&preset) = ThemePreset::ALL.get(idx) {
                    preset.apply(&mut self.config);
                }
            }
            SegId::SurfaceMode => {
                self.config.appearance.surface_mode = match idx {
                    1 => SurfaceMode::Frosted,
                    2 => SurfaceMode::LiquidGlass,
                    _ => SurfaceMode::Classic,
                };
            }
            SegId::DockIndicator => {
                self.config.appearance.indicator_style = match idx {
                    0 => IndicatorStyle::Dot,
                    1 => IndicatorStyle::Bar,
                    _ => IndicatorStyle::Glow,
                };
            }
            SegId::DockAutoHide => {
                self.config.behavior.auto_hide_mode = match idx {
                    0 => AutoHideMode::AlwaysHide,
                    1 => AutoHideMode::Smart,
                    _ => AutoHideMode::AlwaysVisible,
                };
            }
            SegId::DockClickAction => {
                self.config.behavior.click_action = match idx {
                    0 => DockClickAction::Minimize,
                    _ => DockClickAction::NewWindow,
                };
            }
            SegId::TopPosition => {
                self.config.top_island.position = match idx {
                    0 => TopIslandPosition::Left,
                    1 => TopIslandPosition::Center,
                    _ => TopIslandPosition::Right,
                };
            }
            SegId::TopMode => {
                self.config.top_island.mode = match idx {
                    0 => TopIslandMode::CompactClock,
                    1 => TopIslandMode::AlwaysFull,
                    _ => TopIslandMode::FullAutoHide,
                };
            }
            SegId::TopClockFormat => {
                self.config.top_island.clock_format = match idx {
                    0 => ClockFormat::Full24h,
                    1 => ClockFormat::Full12h,
                    _ => ClockFormat::TimeOnly24h,
                };
            }
            SegId::TopTrayExpand => {
                self.config.top_island.tray_expand_style = match idx {
                    0 => TrayExpandStyle::Horizontal,
                    _ => TrayExpandStyle::Vertical,
                };
            }
            SegId::TopTrayPosition => {
                self.config.top_island.tray_position = match idx {
                    0 => TrayPosition::Left,
                    _ => TrayPosition::Right,
                };
            }
            SegId::TopNotchStyle => {
                self.config.top_island.notch_style = match idx {
                    0 => NotchStyle::Classic,
                    _ => NotchStyle::PixelPerch,
                };
            }
            SegId::PerchHeaderLayout => {
                self.config.top_island.perch_header_layout = match idx {
                    0 => PerchHeaderLayout::Standard,
                    1 => PerchHeaderLayout::Centered,
                    _ => PerchHeaderLayout::Reversed,
                };
            }
            SegId::StartPinnedCols => {
                self.config.start_menu.pinned_cols = match idx {
                    0 => 4,
                    1 => 5,
                    _ => 6,
                };
            }
            SegId::MusicPosition => {
                self.config.music_card.position = match idx {
                    0 => MusicPosition::DockLeft,
                    1 => MusicPosition::DockRight,
                    _ => MusicPosition::Floating,
                };
            }
            SegId::MusicCorner => {
                self.config.music_card.position = MusicPosition::Floating;
                self.config.music_card.corner = match idx {
                    0 => MusicCardCorner::TopLeft,
                    1 => MusicCardCorner::TopRight,
                    2 => MusicCardCorner::BottomLeft,
                    _ => MusicCardCorner::BottomRight,
                };
            }
            SegId::TimerPresets => {
                self.config.top_island.timer_presets = match idx {
                    0 => [5, 15, 25],
                    1 => [10, 20, 45],
                    _ => [15, 30, 60],
                };
            }
            SegId::AltTabMode => {
                self.config.alt_tab.enabled = idx == 0;
            }
            SegId::AltTabStyle => {
                self.config.alt_tab.style = match idx {
                    0 => AltTabStyle::Grid,
                    1 => AltTabStyle::Panorama,
                    _ => AltTabStyle::Helix,
                };
            }
            SegId::AltTabCols => {
                self.config.alt_tab.max_columns = match idx {
                    0 => 3,
                    1 => 4,
                    _ => 5,
                };
            }
        }
        self.notify_owner(true);
        self.render();
    }

    pub(super) fn apply_bg_mode(&mut self, target: BgTarget, mode_idx: usize) {
        self.confirm_reset = false;
        let (style, style_end, edit_right) = match target {
            BgTarget::Dock => (
                self.config.appearance.bg_style,
                &mut self.config.appearance.bg_style_end,
                &mut self.dock_bg_edit_right,
            ),
            BgTarget::TopIsland => (
                self.config.top_island.bg_style,
                &mut self.config.top_island.bg_style_end,
                &mut self.top_bg_edit_right,
            ),
            BgTarget::StartMenu => (
                self.config.start_menu.bg_style,
                &mut self.config.start_menu.bg_style_end,
                &mut self.start_bg_edit_right,
            ),
            BgTarget::RadialMenu => (
                self.config.radial_menu.bg_style,
                &mut self.config.radial_menu.bg_style_end,
                &mut self.radial_bg_edit_right,
            ),
            BgTarget::AltTab => return,
        };

        match mode_idx {
            0 => {
                *style_end = None;
                *edit_right = false;
            }
            1 => {
                if style_end.is_none() {
                    *style_end = Some(default_gradient_partner(style));
                }
                *edit_right = false;
            }
            _ => {
                if style_end.is_none() {
                    *style_end = Some(default_gradient_partner(style));
                }
                *edit_right = true;
            }
        }
        self.notify_owner(true);
        self.render();
    }

    pub(super) fn apply_bg_swatch(&mut self, target: BgTarget, idx: usize) {
        self.confirm_reset = false;
        let Some(&style) = BackgroundStyle::ALL.get(idx) else {
            return;
        };
        match target {
            BgTarget::Dock => {
                if self.config.appearance.bg_style_end.is_some() && self.dock_bg_edit_right {
                    self.config.appearance.bg_style_end = Some(style);
                } else {
                    self.config.appearance.bg_style = style;
                }
            }
            BgTarget::TopIsland => {
                if self.config.top_island.bg_style_end.is_some() && self.top_bg_edit_right {
                    self.config.top_island.bg_style_end = Some(style);
                } else {
                    self.config.top_island.bg_style = style;
                }
            }
            BgTarget::StartMenu => {
                if self.config.start_menu.bg_style_end.is_some() && self.start_bg_edit_right {
                    self.config.start_menu.bg_style_end = Some(style);
                } else {
                    self.config.start_menu.bg_style = style;
                }
            }
            BgTarget::AltTab => {
                self.config.alt_tab.bg_style = style;
            }
            BgTarget::RadialMenu => {
                if self.config.radial_menu.bg_style_end.is_some() && self.radial_bg_edit_right {
                    self.config.radial_menu.bg_style_end = Some(style);
                } else {
                    self.config.radial_menu.bg_style = style;
                }
            }
        }
        self.notify_owner(true);
        self.render();
    }

    pub(super) fn apply_accent(&mut self, idx: usize) {
        self.confirm_reset = false;
        if let Some(&color) = AccentColor::ALL.get(idx) {
            self.config.appearance.accent_color = color;
            self.config.appearance.wallpaper_accent_enabled = false;
            self.notify_owner(true);
            self.render();
        }
    }

    pub(super) fn apply_action(&mut self, id: ActionId) {
        match id {
            ActionId::RefreshWallpaperAccent => {
                self.confirm_reset = false;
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
            }
            ActionId::TestNotification => {
                self.confirm_reset = false;
                unsafe {
                    let _ = PostMessageW(
                        self.owner_hwnd,
                        WM_SETTINGS_TEST_NOTIF,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
            ActionId::RestoreHiddenStartApps => {
                self.confirm_reset = false;
                self.config.start_menu.hidden_apps.clear();
                self.notify_owner(true);
                self.render();
            }
            ActionId::OpenTaskMgr => {
                self.confirm_reset = false;
                crate::system::taskmgr_engine::launch_pill_taskmgr();
                self.render();
            }
            ActionId::ResetRadial => {
                self.confirm_reset = false;
                self.config.radial_menu = RadialMenuConfig::default();
                self.config.appearance.radial_menu_enabled = true;
                self.radial_bg_edit_right = false;
                self.notify_owner(true);
                self.render();
            }
            ActionId::OpenConfigJson => {
                self.confirm_reset = false;
                let path = DockConfig::config_path();
                launch_app(&path.to_string_lossy(), "");
                self.render();
            }
            ActionId::ResetAllDefaults => {
                if !self.confirm_reset {
                    self.confirm_reset = true;
                    self.render();
                    return;
                }
                self.confirm_reset = false;
                self.config.appearance = AppearanceConfig::default();
                self.config.behavior = BehaviorConfig::default();
                self.config.top_island = TopIslandConfig::default();
                self.config.radial_menu = RadialMenuConfig::default();
                self.config.music_card = MusicCardConfig::default();
                self.config.sticky_note = StickyNoteConfig::default();
                self.config.start_menu = StartMenuConfig::default();
                self.config.alt_tab = AltTabConfig::default();
                self.config.quicklook = QuickLookConfig::default();
                self.config.taskmgr = TaskMgrConfig::default();
                self.dock_bg_edit_right = false;
                self.top_bg_edit_right = false;
                self.start_bg_edit_right = false;
                self.radial_bg_edit_right = false;
                self.notify_owner_reset();
                self.render();
            }
        }
    }
}

fn default_gradient_partner(style: BackgroundStyle) -> BackgroundStyle {
    if style == BackgroundStyle::IceBlue {
        BackgroundStyle::Midnight
    } else {
        BackgroundStyle::IceBlue
    }
}
