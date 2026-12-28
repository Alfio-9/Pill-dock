use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Packed `0x00RRGGBB` dynamic Material You accent extracted from the active Windows wallpaper.
static WALLPAPER_ACCENT_RGB: AtomicU32 = AtomicU32::new(0x006CA8FF);

pub fn set_wallpaper_accent_rgb(r: f32, g: f32, b: f32) {
    let ri = (r.clamp(0.0, 1.0) * 255.0).round() as u32;
    let gi = (g.clamp(0.0, 1.0) * 255.0).round() as u32;
    let bi = (b.clamp(0.0, 1.0) * 255.0).round() as u32;
    WALLPAPER_ACCENT_RGB.store((ri << 16) | (gi << 8) | bi, Ordering::Relaxed);
}

pub fn get_wallpaper_accent_rgb() -> (f32, f32, f32) {
    let packed = WALLPAPER_ACCENT_RGB.load(Ordering::Relaxed);
    let r = ((packed >> 16) & 0xFF) as f32 / 255.0;
    let g = ((packed >> 8) & 0xFF) as f32 / 255.0;
    let b = (packed & 0xFF) as f32 / 255.0;
    (r, g, b)
}

/// Returns a packed `0x00RRGGBB` key for the resolved RGB of an `AccentColor`.
/// Unlike enum equality, this changes whenever the dynamic Material You wallpaper accent updates.
pub fn accent_rgb_key(accent: AccentColor) -> u32 {
    let (r, g, b) = accent.rgb();
    let ri = (r.clamp(0.0, 1.0) * 255.0).round() as u32;
    let gi = (g.clamp(0.0, 1.0) * 255.0).round() as u32;
    let bi = (b.clamp(0.0, 1.0) * 255.0).round() as u32;
    (ri << 16) | (gi << 8) | bi
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinnedApp {
    pub name: String,
    pub exe_path: String,
    #[serde(default)]
    pub args: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceMode {
    Classic,
    Frosted,
    LiquidGlass,
}

impl Default for SurfaceMode {
    fn default() -> Self {
        Self::Classic
    }
}

fn default_liquid_refraction() -> f32 {
    0.68
}

/// Bundled surface material settings shared across Dock, Top Island, PixelPerch, and all popups.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceStyleCfg {
    pub mode: SurfaceMode,
    pub refraction: f32,
    pub cursor_specular: bool,
}

impl Default for SurfaceStyleCfg {
    fn default() -> Self {
        Self {
            mode: SurfaceMode::Classic,
            refraction: default_liquid_refraction(),
            cursor_specular: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundStyle {
    Obsidian,
    LiquidDark,
    LiquidLight,
    LiquidGlass,
    IceBlue,
    Frosted,
    Midnight,
    Emerald,
    Ocean,
    Crimson,
    Sakura,
    Amber,
}

impl Default for BackgroundStyle {
    fn default() -> Self {
        Self::Obsidian
    }
}

impl BackgroundStyle {
    pub const ALL: [BackgroundStyle; 12] = [
        BackgroundStyle::Obsidian,
        BackgroundStyle::LiquidDark,
        BackgroundStyle::LiquidLight,
        BackgroundStyle::LiquidGlass,
        BackgroundStyle::IceBlue,
        BackgroundStyle::Frosted,
        BackgroundStyle::Midnight,
        BackgroundStyle::Emerald,
        BackgroundStyle::Ocean,
        BackgroundStyle::Crimson,
        BackgroundStyle::Sakura,
        BackgroundStyle::Amber,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BackgroundStyle::Obsidian => "Ossidiana",
            BackgroundStyle::LiquidDark => "Liq. Scuro",
            BackgroundStyle::LiquidLight => "Liq. Chiaro",
            BackgroundStyle::LiquidGlass => "Liq. Blu",
            BackgroundStyle::IceBlue => "Ghiaccio",
            BackgroundStyle::Frosted => "Vetro",
            BackgroundStyle::Midnight => "Viola",
            BackgroundStyle::Emerald => "Smeraldo",
            BackgroundStyle::Ocean => "Oceano",
            BackgroundStyle::Crimson => "Rubino",
            BackgroundStyle::Sakura => "Rosa",
            BackgroundStyle::Amber => "Ambra",
        }
    }

    pub fn swatch_rgb(self) -> (f32, f32, f32) {
        match self {
            BackgroundStyle::Obsidian => (0.14, 0.15, 0.18),
            BackgroundStyle::LiquidDark => (0.09, 0.10, 0.11),
            BackgroundStyle::LiquidLight => (0.76, 0.78, 0.82),
            BackgroundStyle::LiquidGlass => (0.42, 0.62, 0.80),
            BackgroundStyle::IceBlue => (0.34, 0.76, 0.98),
            BackgroundStyle::Frosted => (0.58, 0.62, 0.70),
            BackgroundStyle::Midnight => (0.48, 0.30, 0.78),
            BackgroundStyle::Emerald => (0.18, 0.72, 0.50),
            BackgroundStyle::Ocean => (0.14, 0.58, 0.68),
            BackgroundStyle::Crimson => (0.78, 0.20, 0.30),
            BackgroundStyle::Sakura => (0.86, 0.44, 0.66),
            BackgroundStyle::Amber => (0.86, 0.58, 0.22),
        }
    }

    /// Returns `(top_rgba, mid_rgba, bot_rgba, border_top_rgba, border_bot_rgba, liquid_sheen)`.
    pub fn colors(self, opacity: f32) -> ([f32; 4], [f32; 4], [f32; 4], [f32; 4], [f32; 4], bool) {
        let a = opacity.clamp(0.55, 0.96);
        match self {
            BackgroundStyle::Obsidian => (
                [0.095, 0.102, 0.118, a],
                [0.055, 0.060, 0.072, (a + 0.04).min(0.96)],
                [0.038, 0.041, 0.050, (a + 0.07).min(0.97)],
                [1.0, 1.0, 1.0, 0.24],
                [1.0, 1.0, 1.0, 0.06],
                false,
            ),
            BackgroundStyle::LiquidDark => (
                [0.13, 0.135, 0.145, (a * 0.76).clamp(0.52, 0.80)],
                [0.065, 0.068, 0.074, (a * 0.82).clamp(0.58, 0.85)],
                [0.035, 0.038, 0.044, (a * 0.88).clamp(0.64, 0.89)],
                [1.0, 1.0, 1.0, 0.52],
                [1.0, 1.0, 1.0, 0.18],
                true,
            ),
            BackgroundStyle::LiquidLight => (
                [0.44, 0.46, 0.50, (a * 0.64).clamp(0.44, 0.68)],
                [0.30, 0.32, 0.36, (a * 0.70).clamp(0.50, 0.74)],
                [0.20, 0.22, 0.26, (a * 0.76).clamp(0.56, 0.79)],
                [1.0, 1.0, 1.0, 0.74],
                [1.0, 1.0, 1.0, 0.28],
                true,
            ),
            BackgroundStyle::LiquidGlass => (
                [0.24, 0.30, 0.40, (a * 0.70).clamp(0.45, 0.76)],
                [0.12, 0.16, 0.23, (a * 0.76).clamp(0.50, 0.82)],
                [0.08, 0.11, 0.17, (a * 0.82).clamp(0.56, 0.86)],
                [0.85, 0.95, 1.0, 0.55],
                [0.55, 0.80, 1.0, 0.18],
                true,
            ),
            BackgroundStyle::IceBlue => (
                [0.14, 0.28, 0.44, (a * 0.82).clamp(0.55, 0.88)],
                [0.09, 0.18, 0.30, (a * 0.88).clamp(0.62, 0.92)],
                [0.05, 0.11, 0.20, (a * 0.92).clamp(0.68, 0.95)],
                [0.68, 0.90, 1.0, 0.52],
                [0.35, 0.72, 1.0, 0.18],
                true,
            ),
            BackgroundStyle::Midnight => (
                [0.17, 0.11, 0.28, (a * 0.88).clamp(0.60, 0.92)],
                [0.10, 0.07, 0.18, (a * 0.92).clamp(0.66, 0.95)],
                [0.06, 0.04, 0.11, (a * 0.95).clamp(0.72, 0.97)],
                [0.82, 0.68, 1.0, 0.44],
                [0.56, 0.38, 0.95, 0.15],
                true,
            ),
            BackgroundStyle::Frosted => (
                [0.30, 0.33, 0.39, (a * 0.74).clamp(0.50, 0.80)],
                [0.20, 0.22, 0.27, (a * 0.80).clamp(0.56, 0.85)],
                [0.14, 0.16, 0.20, (a * 0.85).clamp(0.62, 0.89)],
                [1.0, 1.0, 1.0, 0.48],
                [1.0, 1.0, 1.0, 0.16],
                true,
            ),
            BackgroundStyle::Emerald => (
                [0.08, 0.23, 0.18, (a * 0.88).clamp(0.60, 0.92)],
                [0.05, 0.14, 0.11, (a * 0.92).clamp(0.66, 0.95)],
                [0.03, 0.09, 0.07, (a * 0.95).clamp(0.72, 0.97)],
                [0.54, 0.98, 0.78, 0.46],
                [0.24, 0.78, 0.56, 0.16],
                true,
            ),
            BackgroundStyle::Ocean => (
                [0.07, 0.22, 0.28, (a * 0.86).clamp(0.58, 0.91)],
                [0.04, 0.14, 0.19, (a * 0.90).clamp(0.64, 0.94)],
                [0.02, 0.09, 0.13, (a * 0.94).clamp(0.70, 0.96)],
                [0.50, 0.92, 1.0, 0.48],
                [0.20, 0.68, 0.82, 0.16],
                true,
            ),
            BackgroundStyle::Crimson => (
                [0.27, 0.09, 0.13, (a * 0.88).clamp(0.60, 0.92)],
                [0.17, 0.05, 0.08, (a * 0.92).clamp(0.66, 0.95)],
                [0.10, 0.03, 0.05, (a * 0.95).clamp(0.72, 0.97)],
                [1.0, 0.56, 0.64, 0.46],
                [0.85, 0.26, 0.36, 0.16],
                true,
            ),
            BackgroundStyle::Sakura => (
                [0.28, 0.13, 0.22, (a * 0.86).clamp(0.58, 0.91)],
                [0.18, 0.08, 0.15, (a * 0.90).clamp(0.64, 0.94)],
                [0.11, 0.05, 0.09, (a * 0.94).clamp(0.70, 0.96)],
                [1.0, 0.72, 0.88, 0.48],
                [0.88, 0.44, 0.68, 0.16],
                true,
            ),
            BackgroundStyle::Amber => (
                [0.26, 0.18, 0.08, (a * 0.88).clamp(0.60, 0.92)],
                [0.16, 0.11, 0.05, (a * 0.92).clamp(0.66, 0.95)],
                [0.10, 0.07, 0.03, (a * 0.95).clamp(0.72, 0.97)],
                [1.0, 0.82, 0.50, 0.46],
                [0.88, 0.56, 0.20, 0.16],
                true,
            ),
        }
    }

    /// Resolves either a single-color vertical gradient (`end == None`) or a smooth
    /// left-to-right two-color horizontal gradient (`end == Some(e)`).
    /// Returns `(c0, c1, c2, b0, b1, liquid_sheen, is_horizontal)`.
    pub fn resolved_gradient(
        self,
        end: Option<BackgroundStyle>,
        opacity: f32,
    ) -> ([f32; 4], [f32; 4], [f32; 4], [f32; 4], [f32; 4], bool, bool) {
        if let Some(end_style) = end {
            let (l_top, l_mid, _, lb_top, _, l_sheen) = self.colors(opacity);
            let (r_top, r_mid, _, rb_top, _, r_sheen) = end_style.colors(opacity);
            // Rich left & right stops (blend top + mid so horizontal gradient is vivid yet dark)
            let c0 = [
                l_top[0] * 0.58 + l_mid[0] * 0.42,
                l_top[1] * 0.58 + l_mid[1] * 0.42,
                l_top[2] * 0.58 + l_mid[2] * 0.42,
                (l_top[3] + l_mid[3]) * 0.5,
            ];
            let c2 = [
                r_top[0] * 0.58 + r_mid[0] * 0.42,
                r_top[1] * 0.58 + r_mid[1] * 0.42,
                r_top[2] * 0.58 + r_mid[2] * 0.42,
                (r_top[3] + r_mid[3]) * 0.5,
            ];
            let c1 = [
                (c0[0] + c2[0]) * 0.5,
                (c0[1] + c2[1]) * 0.5,
                (c0[2] + c2[2]) * 0.5,
                (c0[3] + c2[3]) * 0.5,
            ];
            let b0 = [lb_top[0], lb_top[1], lb_top[2], (lb_top[3] * 0.92).max(0.24)];
            let b1 = [rb_top[0], rb_top[1], rb_top[2], (rb_top[3] * 0.92).max(0.24)];
            (c0, c1, c2, b0, b1, l_sheen || r_sheen || true, true)
        } else {
            let (c_top, c_mid, c_bot, b_top, b_bot, sheen) = self.colors(opacity);
            (c_top, c_mid, c_bot, b_top, b_bot, sheen, false)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentColor {
    Ice,
    Blue,
    Violet,
    Emerald,
    Amber,
    Rose,
    Wallpaper,
}

impl Default for AccentColor {
    fn default() -> Self {
        Self::Ice
    }
}

impl AccentColor {
    pub const ALL: [AccentColor; 6] = [
        AccentColor::Ice,
        AccentColor::Blue,
        AccentColor::Violet,
        AccentColor::Emerald,
        AccentColor::Amber,
        AccentColor::Rose,
    ];

    pub fn rgb(self) -> (f32, f32, f32) {
        match self {
            AccentColor::Ice => (0.86, 0.92, 1.00),
            AccentColor::Blue => (0.34, 0.65, 1.00),
            AccentColor::Violet => (0.68, 0.48, 1.00),
            AccentColor::Emerald => (0.24, 0.89, 0.62),
            AccentColor::Amber => (1.00, 0.72, 0.30),
            AccentColor::Rose => (1.00, 0.42, 0.62),
            AccentColor::Wallpaper => get_wallpaper_accent_rgb(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoHideMode {
    Smart,
    AlwaysVisible,
    AlwaysHide,
}

impl Default for AutoHideMode {
    fn default() -> Self {
        Self::AlwaysHide
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndicatorStyle {
    Dot,
    Bar,
    Glow,
}

impl Default for IndicatorStyle {
    fn default() -> Self {
        Self::Dot
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockClickAction {
    Minimize,
    NewWindow,
}

impl Default for DockClickAction {
    fn default() -> Self {
        Self::Minimize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockFormat {
    Full24h,
    Full12h,
    TimeOnly24h,
}

impl Default for ClockFormat {
    fn default() -> Self {
        Self::Full24h
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TopIslandPosition {
    Left,
    Center,
    Right,
}

impl Default for TopIslandPosition {
    fn default() -> Self {
        Self::Center
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemePreset {
    ObsidianMinimal,
    IceNord,
    NeonViolet,
    LiquidGlass,
}

impl ThemePreset {
    pub const ALL: [ThemePreset; 4] = [
        ThemePreset::ObsidianMinimal,
        ThemePreset::IceNord,
        ThemePreset::NeonViolet,
        ThemePreset::LiquidGlass,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThemePreset::ObsidianMinimal => "Ossidiana",
            ThemePreset::IceNord => "Ghiaccio",
            ThemePreset::NeonViolet => "Neon Viola",
            ThemePreset::LiquidGlass => "Liquid",
        }
    }

    pub fn apply(self, cfg: &mut DockConfig) {
        cfg.appearance.bg_style_end = None;
        cfg.top_island.bg_style_end = None;
        cfg.start_menu.bg_style_end = None;
        cfg.radial_menu.bg_style_end = None;
        cfg.appearance.wallpaper_accent_enabled = false;
        match self {
            ThemePreset::ObsidianMinimal => {
                cfg.appearance.bg_style = BackgroundStyle::Obsidian;
                cfg.appearance.surface_mode = SurfaceMode::Classic;
                cfg.appearance.bg_opacity = 0.90;
                cfg.appearance.accent_color = AccentColor::Ice;
                cfg.appearance.border_aurora = false;
                cfg.top_island.bg_style = BackgroundStyle::Obsidian;
                cfg.top_island.bg_opacity = 0.90;
                cfg.start_menu.bg_style = BackgroundStyle::Obsidian;
                cfg.start_menu.bg_opacity = 0.92;
                cfg.radial_menu.bg_style = BackgroundStyle::Obsidian;
                cfg.radial_menu.bg_opacity = 0.90;
            }
            ThemePreset::IceNord => {
                cfg.appearance.bg_style = BackgroundStyle::IceBlue;
                cfg.appearance.surface_mode = SurfaceMode::Classic;
                cfg.appearance.bg_opacity = 0.86;
                cfg.appearance.accent_color = AccentColor::Blue;
                cfg.appearance.border_aurora = false;
                cfg.top_island.bg_style = BackgroundStyle::IceBlue;
                cfg.top_island.bg_opacity = 0.86;
                cfg.start_menu.bg_style = BackgroundStyle::IceBlue;
                cfg.start_menu.bg_opacity = 0.88;
                cfg.radial_menu.bg_style = BackgroundStyle::IceBlue;
                cfg.radial_menu.bg_opacity = 0.88;
            }
            ThemePreset::NeonViolet => {
                cfg.appearance.bg_style = BackgroundStyle::Midnight;
                cfg.appearance.surface_mode = SurfaceMode::Classic;
                cfg.appearance.bg_opacity = 0.90;
                cfg.appearance.accent_color = AccentColor::Violet;
                cfg.appearance.border_aurora = true;
                cfg.top_island.bg_style = BackgroundStyle::Midnight;
                cfg.top_island.bg_opacity = 0.90;
                cfg.start_menu.bg_style = BackgroundStyle::Midnight;
                cfg.start_menu.bg_opacity = 0.92;
                cfg.radial_menu.bg_style = BackgroundStyle::Midnight;
                cfg.radial_menu.bg_opacity = 0.90;
            }
            ThemePreset::LiquidGlass => {
                cfg.appearance.bg_style = BackgroundStyle::LiquidGlass;
                cfg.appearance.surface_mode = SurfaceMode::LiquidGlass;
                cfg.appearance.bg_opacity = 0.82;
                cfg.appearance.accent_color = AccentColor::Ice;
                cfg.appearance.border_aurora = false;
                cfg.top_island.bg_style = BackgroundStyle::LiquidGlass;
                cfg.top_island.bg_opacity = 0.82;
                cfg.start_menu.bg_style = BackgroundStyle::LiquidGlass;
                cfg.start_menu.bg_opacity = 0.84;
                cfg.radial_menu.bg_style = BackgroundStyle::LiquidGlass;
                cfg.radial_menu.bg_opacity = 0.84;
            }
        }
    }

    pub fn matches(self, cfg: &DockConfig) -> bool {
        if cfg.appearance.wallpaper_accent_enabled
            || cfg.appearance.bg_style_end.is_some()
            || cfg.top_island.bg_style_end.is_some()
            || cfg.start_menu.bg_style_end.is_some()
        {
            return false;
        }
        match self {
            ThemePreset::ObsidianMinimal => {
                cfg.appearance.bg_style == BackgroundStyle::Obsidian
                    && cfg.appearance.surface_mode == SurfaceMode::Classic
                    && cfg.appearance.accent_color == AccentColor::Ice
                    && !cfg.appearance.border_aurora
                    && cfg.top_island.bg_style == BackgroundStyle::Obsidian
                    && cfg.start_menu.bg_style == BackgroundStyle::Obsidian
            }
            ThemePreset::IceNord => {
                cfg.appearance.bg_style == BackgroundStyle::IceBlue
                    && cfg.appearance.surface_mode == SurfaceMode::Classic
                    && cfg.appearance.accent_color == AccentColor::Blue
                    && !cfg.appearance.border_aurora
                    && cfg.top_island.bg_style == BackgroundStyle::IceBlue
                    && cfg.start_menu.bg_style == BackgroundStyle::IceBlue
            }
            ThemePreset::NeonViolet => {
                cfg.appearance.bg_style == BackgroundStyle::Midnight
                    && cfg.appearance.surface_mode == SurfaceMode::Classic
                    && cfg.appearance.accent_color == AccentColor::Violet
                    && cfg.appearance.border_aurora
                    && cfg.top_island.bg_style == BackgroundStyle::Midnight
                    && cfg.start_menu.bg_style == BackgroundStyle::Midnight
            }
            ThemePreset::LiquidGlass => {
                cfg.appearance.bg_style == BackgroundStyle::LiquidGlass
                    && cfg.appearance.surface_mode == SurfaceMode::LiquidGlass
                    && cfg.appearance.accent_color == AccentColor::Ice
                    && !cfg.appearance.border_aurora
                    && cfg.top_island.bg_style == BackgroundStyle::LiquidGlass
                    && cfg.start_menu.bg_style == BackgroundStyle::LiquidGlass
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppearanceConfig {
    #[serde(default = "default_height")]
    pub height: i32,
    #[serde(default = "default_icon_size")]
    pub icon_size: f32,
    #[serde(default = "default_item_width")]
    pub item_width: f32,
    #[serde(default = "default_bottom_margin")]
    pub bottom_margin: i32,
    #[serde(default = "default_corner_roundness")]
    pub corner_roundness: f32,
    #[serde(default)]
    pub indicator_style: IndicatorStyle,
    #[serde(default = "default_true")]
    pub bounce_enabled: bool,
    #[serde(default = "default_true")]
    pub cursor_glow_enabled: bool,
    #[serde(default = "default_true")]
    pub hover_preview_enabled: bool,
    #[serde(default = "default_true")]
    pub acrylic_blur: bool,
    #[serde(default = "default_bg_opacity")]
    pub bg_opacity: f32,
    #[serde(default = "default_true")]
    pub magnification_enabled: bool,
    #[serde(default = "default_mag_scale")]
    pub magnification_scale: f32,
    #[serde(default = "default_mag_tilt")]
    pub magnification_tilt: f32,
    #[serde(default = "default_true")]
    pub show_music_pill: bool,
    #[serde(default = "default_true")]
    pub music_card_lyrics: bool,
    #[serde(default = "default_true")]
    pub show_osd: bool,
    #[serde(default = "default_true")]
    pub active_window_border: bool,
    #[serde(default = "default_border_thickness")]
    pub border_thickness: f32,
    #[serde(default = "default_border_glow")]
    pub border_glow: f32,
    #[serde(default)]
    pub border_aurora: bool,
    #[serde(default = "default_true")]
    pub focus_dimmer_enabled: bool,
    #[serde(default = "default_focus_dimmer_opacity")]
    pub focus_dimmer_opacity: f32,
    #[serde(default = "default_true")]
    pub island_events_enabled: bool,
    #[serde(default = "default_true")]
    pub audio_visualizer_enabled: bool,
    #[serde(default = "default_viz_intensity")]
    pub audio_visualizer_intensity: f32,
    #[serde(default = "default_true")]
    pub radial_menu_enabled: bool,
    #[serde(default = "default_true")]
    pub show_top_island: bool,
    #[serde(default)]
    pub accent_color: AccentColor,
    #[serde(default)]
    pub wallpaper_accent_enabled: bool,
    #[serde(default = "default_wallpaper_boost")]
    pub wallpaper_accent_boost: f32,
    #[serde(default = "default_true")]
    pub wallpaper_accent_auto_refresh: bool,
    #[serde(default)]
    pub bg_style: BackgroundStyle,
    #[serde(default)]
    pub bg_style_end: Option<BackgroundStyle>,
    #[serde(default)]
    pub surface_mode: SurfaceMode,
    #[serde(default = "default_liquid_refraction")]
    pub liquid_refraction: f32,
    #[serde(default = "default_true")]
    pub liquid_cursor_specular: bool,
}

impl AppearanceConfig {
    /// Returns the global surface material settings (Classic / Frosted / LiquidGlass).
    pub fn surface_cfg(&self) -> SurfaceStyleCfg {
        SurfaceStyleCfg {
            mode: self.surface_mode,
            refraction: self.liquid_refraction.clamp(0.0, 1.0),
            cursor_specular: self.liquid_cursor_specular,
        }
    }
    /// Returns `AccentColor::Wallpaper` when dynamic Material You accent is enabled,
    /// otherwise the manually chosen global accent color.
    pub fn effective_accent(&self) -> AccentColor {
        if self.wallpaper_accent_enabled {
            AccentColor::Wallpaper
        } else {
            self.accent_color
        }
    }
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            height: default_height(),
            icon_size: default_icon_size(),
            item_width: default_item_width(),
            bottom_margin: default_bottom_margin(),
            corner_roundness: default_corner_roundness(),
            indicator_style: IndicatorStyle::Dot,
            bounce_enabled: true,
            cursor_glow_enabled: true,
            hover_preview_enabled: true,
            acrylic_blur: true,
            bg_opacity: default_bg_opacity(),
            magnification_enabled: true,
            magnification_scale: default_mag_scale(),
            magnification_tilt: default_mag_tilt(),
            show_music_pill: true,
            music_card_lyrics: true,
            show_osd: true,
            active_window_border: true,
            border_thickness: default_border_thickness(),
            border_glow: default_border_glow(),
            border_aurora: false,
            focus_dimmer_enabled: true,
            focus_dimmer_opacity: default_focus_dimmer_opacity(),
            island_events_enabled: true,
            audio_visualizer_enabled: true,
            audio_visualizer_intensity: default_viz_intensity(),
            radial_menu_enabled: true,
            show_top_island: true,
            accent_color: AccentColor::Ice,
            wallpaper_accent_enabled: false,
            wallpaper_accent_boost: default_wallpaper_boost(),
            wallpaper_accent_auto_refresh: true,
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            surface_mode: SurfaceMode::Classic,
            liquid_refraction: default_liquid_refraction(),
            liquid_cursor_specular: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BehaviorConfig {
    #[serde(default)]
    pub auto_hide_mode: AutoHideMode,
    #[serde(default)]
    pub click_action: DockClickAction,
    #[serde(default = "default_true")]
    pub top_island_auto_hide: bool,
    #[serde(default = "default_true")]
    pub hide_native_taskbar: bool,
    #[serde(default = "default_true")]
    pub hide_on_fullscreen: bool,
    #[serde(default = "default_trigger_zone")]
    pub hover_trigger_px: i32,
    #[serde(default = "default_hide_delay")]
    pub hide_delay_ms: u64,
}

impl Default for BehaviorConfig {
    fn default() -> Self {
        Self {
            auto_hide_mode: AutoHideMode::AlwaysHide,
            click_action: DockClickAction::Minimize,
            top_island_auto_hide: true,
            hide_native_taskbar: true,
            hide_on_fullscreen: true,
            hover_trigger_px: default_trigger_zone(),
            hide_delay_ms: default_hide_delay(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerchHeaderLayout {
    Standard, // Data/Ora SX · Meteo/Timer Centro · Batteria DX
    Centered, // Meteo SX · Data/Ora Centro · Batteria DX
    Reversed, // Batteria SX · Meteo/Timer Centro · Data/Ora DX
}

impl Default for PerchHeaderLayout {
    fn default() -> Self {
        Self::Standard
    }
}

fn default_perch_scale() -> f32 {
    1.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotchStyle {
    Classic,
    PixelPerch,
}

impl Default for NotchStyle {
    fn default() -> Self {
        Self::Classic
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TopIslandMode {
    CompactClock,
    AlwaysFull,
    FullAutoHide,
}

impl Default for TopIslandMode {
    fn default() -> Self {
        Self::CompactClock
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayExpandStyle {
    Horizontal,
    Vertical,
}

impl Default for TrayExpandStyle {
    fn default() -> Self {
        Self::Horizontal
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayPosition {
    Left,
    Right,
}

impl Default for TrayPosition {
    fn default() -> Self {
        Self::Left
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopIslandConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub notch_style: NotchStyle,
    #[serde(default)]
    pub mode: TopIslandMode,
    #[serde(default)]
    pub position: TopIslandPosition,
    #[serde(default = "default_height")]
    pub height: i32,
    #[serde(default)]
    pub bg_style: BackgroundStyle,
    #[serde(default)]
    pub bg_style_end: Option<BackgroundStyle>,
    #[serde(default = "default_bg_opacity")]
    pub bg_opacity: f32,
    #[serde(default)]
    pub clock_format: ClockFormat,
    #[serde(default = "default_true")]
    pub show_seconds: bool,
    #[serde(default = "default_true")]
    pub show_battery: bool,
    #[serde(default)]
    pub show_battery_pct: bool,
    #[serde(default = "default_true")]
    pub show_volume: bool,
    #[serde(default = "default_true")]
    pub show_tray_btn: bool,
    #[serde(default)]
    pub tray_expand_style: TrayExpandStyle,
    #[serde(default)]
    pub tray_position: TrayPosition,
    #[serde(default = "default_true")]
    pub show_sys_monitor: bool,
    #[serde(default = "default_true")]
    pub show_weather: bool,
    #[serde(default = "default_true")]
    pub show_collapse_btn: bool,
    #[serde(default = "default_true")]
    pub show_timer_btn: bool,
    #[serde(default = "default_true")]
    pub timer_sound: bool,
    #[serde(default = "default_timer_presets")]
    pub timer_presets: [u32; 3],
    #[serde(default = "default_true")]
    pub show_win_notifications: bool,
    #[serde(default = "default_true")]
    pub notif_show_body: bool,
    #[serde(default = "default_notif_duration_ms")]
    pub notif_duration_ms: u64,
    #[serde(default)]
    pub notif_hide_native_toast: bool,
    #[serde(default = "default_true")]
    pub show_live_lyrics: bool,
    #[serde(default = "default_perch_scale")]
    pub perch_scale: f32,
    #[serde(default)]
    pub perch_header_layout: PerchHeaderLayout,
    #[serde(default = "default_true")]
    pub perch_show_quick_bar: bool,
    #[serde(default)]
    pub weather_city: String,
    #[serde(default)]
    pub google_calendar_ics_url: String,
}

impl Default for TopIslandConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            notch_style: NotchStyle::Classic,
            mode: TopIslandMode::CompactClock,
            position: TopIslandPosition::Center,
            height: default_height(),
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            bg_opacity: default_bg_opacity(),
            clock_format: ClockFormat::Full24h,
            show_seconds: true,
            show_battery: true,
            show_battery_pct: false,
            show_volume: true,
            show_tray_btn: true,
            tray_expand_style: TrayExpandStyle::Horizontal,
            tray_position: TrayPosition::Left,
            show_sys_monitor: true,
            show_weather: true,
            show_collapse_btn: true,
            show_timer_btn: true,
            timer_sound: true,
            timer_presets: default_timer_presets(),
            show_win_notifications: true,
            notif_show_body: true,
            notif_duration_ms: default_notif_duration_ms(),
            notif_hide_native_toast: false,
            show_live_lyrics: true,
            perch_scale: default_perch_scale(),
            perch_header_layout: PerchHeaderLayout::Standard,
            perch_show_quick_bar: true,
            weather_city: String::new(),
            google_calendar_ics_url: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MusicPosition {
    DockLeft,
    DockRight,
    Floating,
}

impl Default for MusicPosition {
    fn default() -> Self {
        Self::DockRight
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MusicCardCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Default for MusicCardCorner {
    fn default() -> Self {
        Self::BottomRight
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MusicCardConfig {
    #[serde(default)]
    pub position: MusicPosition,
    #[serde(default)]
    pub corner: MusicCardCorner,
    #[serde(default)]
    pub detached: bool,
    #[serde(default)]
    pub x: Option<i32>,
    #[serde(default)]
    pub y: Option<i32>,
    #[serde(default)]
    pub width: Option<i32>,
    #[serde(default)]
    pub height: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RadialAction {
    PlayPause,
    NextTrack,
    PrevTrack,
    MuteAudio,
    ControlCenter,
    Screenshot,
    Settings,
    Explorer,
    Launcher,
    LockPc,
    ShowDesktop,
    TaskManager,
}

impl RadialAction {
    pub const ALL: [RadialAction; 12] = [
        RadialAction::PlayPause,
        RadialAction::NextTrack,
        RadialAction::PrevTrack,
        RadialAction::MuteAudio,
        RadialAction::ControlCenter,
        RadialAction::Screenshot,
        RadialAction::Settings,
        RadialAction::Explorer,
        RadialAction::Launcher,
        RadialAction::LockPc,
        RadialAction::ShowDesktop,
        RadialAction::TaskManager,
    ];

    pub fn label(self) -> &'static str {
        match self {
            RadialAction::PlayPause => "Play / Pausa",
            RadialAction::NextTrack => "Brano avanti",
            RadialAction::PrevTrack => "Brano indietro",
            RadialAction::MuteAudio => "Silenzia audio",
            RadialAction::ControlCenter => "Control Center",
            RadialAction::Screenshot => "Screenshot",
            RadialAction::Settings => "Impostazioni",
            RadialAction::Explorer => "Esplora File",
            RadialAction::Launcher => "Launcher",
            RadialAction::LockPc => "Blocca PC",
            RadialAction::ShowDesktop => "Mostra Desktop",
            RadialAction::TaskManager => "Task Manager",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            RadialAction::PlayPause => "Media",
            RadialAction::NextTrack => "Avanti",
            RadialAction::PrevTrack => "Indietro",
            RadialAction::MuteAudio => "Mute",
            RadialAction::ControlCenter => "Controlli",
            RadialAction::Screenshot => "Screen",
            RadialAction::Settings => "Impost.",
            RadialAction::Explorer => "File",
            RadialAction::Launcher => "Cerca",
            RadialAction::LockPc => "Blocca",
            RadialAction::ShowDesktop => "Desktop",
            RadialAction::TaskManager => "Task Mgr",
        }
    }

    pub fn step(self, dir: isize) -> Self {
        let len = Self::ALL.len() as isize;
        let idx = Self::ALL.iter().position(|&a| a == self).unwrap_or(0) as isize;
        let next = (idx + dir).rem_euclid(len) as usize;
        Self::ALL[next]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RadialSliceConfig {
    #[serde(default)]
    pub action: RadialAction,
    #[serde(default)]
    pub custom_path: Option<String>,
    #[serde(default)]
    pub custom_name: Option<String>,
}

impl Default for RadialAction {
    fn default() -> Self {
        Self::PlayPause
    }
}

impl RadialSliceConfig {
    pub fn builtin(action: RadialAction) -> Self {
        Self {
            action,
            custom_path: None,
            custom_name: None,
        }
    }

    pub fn display_label(&self) -> String {
        if let Some(name) = &self.custom_name {
            if !name.is_empty() {
                return name.clone();
            }
        }
        self.action.label().to_string()
    }

    pub fn short_label(&self) -> String {
        if let Some(name) = &self.custom_name {
            if !name.is_empty() {
                let mut s: String = name.chars().take(10).collect();
                if name.chars().count() > 10 {
                    s.push('…');
                }
                return s;
            }
        }
        self.action.short_label().to_string()
    }

    pub fn set_custom(&mut self, path: String) {
        let name = Path::new(&path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("App")
            .to_string();
        self.custom_path = Some(path);
        self.custom_name = Some(name);
    }

    pub fn step_builtin(&mut self, dir: isize) {
        self.custom_path = None;
        self.custom_name = None;
        self.action = self.action.step(dir);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RadialMenuConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_radial_slices")]
    pub slices: [RadialSliceConfig; 6],
    #[serde(default)]
    pub bg_style: BackgroundStyle,
    #[serde(default)]
    pub bg_style_end: Option<BackgroundStyle>,
    #[serde(default = "default_radial_opacity")]
    pub bg_opacity: f32,
}

impl Default for RadialMenuConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            slices: default_radial_slices(),
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            bg_opacity: default_radial_opacity(),
        }
    }
}

fn default_radial_opacity() -> f32 {
    0.90
}

fn default_radial_slices() -> [RadialSliceConfig; 6] {
    [
        RadialSliceConfig::builtin(RadialAction::PlayPause),
        RadialSliceConfig::builtin(RadialAction::ControlCenter),
        RadialSliceConfig::builtin(RadialAction::Screenshot),
        RadialSliceConfig::builtin(RadialAction::Settings),
        RadialSliceConfig::builtin(RadialAction::Explorer),
        RadialSliceConfig::builtin(RadialAction::LockPc),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StickyNoteConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_note_text")]
    pub text: String,
    #[serde(default = "default_note_x")]
    pub x: i32,
    #[serde(default = "default_note_y")]
    pub y: i32,
    #[serde(default = "default_note_w")]
    pub width: i32,
    #[serde(default = "default_note_h")]
    pub height: i32,
    #[serde(default = "default_note_opacity")]
    pub opacity: f32,
    #[serde(default = "default_note_font")]
    pub font_size: f32,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub always_on_top: bool,
}

impl Default for StickyNoteConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            text: default_note_text(),
            x: default_note_x(),
            y: default_note_y(),
            width: default_note_w(),
            height: default_note_h(),
            opacity: default_note_opacity(),
            font_size: default_note_font(),
            locked: false,
            always_on_top: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartMenuConfig {
    #[serde(default = "default_true")]
    pub show_dock_button: bool,
    #[serde(default = "default_true")]
    pub use_custom_start: bool,
    #[serde(default = "default_true")]
    pub intercept_win_key: bool,
    #[serde(default)]
    pub bg_style: BackgroundStyle,
    #[serde(default)]
    pub bg_style_end: Option<BackgroundStyle>,
    #[serde(default = "default_start_opacity")]
    pub bg_opacity: f32,
    #[serde(default = "default_start_w")]
    pub width: i32,
    #[serde(default = "default_start_h")]
    pub height: i32,
    #[serde(default = "default_start_cols")]
    pub pinned_cols: usize,
    #[serde(default = "default_true")]
    pub show_search: bool,
    #[serde(default = "default_true")]
    pub show_pinned: bool,
    #[serde(default = "default_true")]
    pub show_all_apps: bool,
    #[serde(default = "default_true")]
    pub show_footer: bool,
    #[serde(default = "default_true")]
    pub hide_system_utilities: bool,
    #[serde(default)]
    pub hidden_apps: Vec<String>,
}

impl Default for StartMenuConfig {
    fn default() -> Self {
        Self {
            show_dock_button: true,
            use_custom_start: true,
            intercept_win_key: true,
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
            bg_opacity: default_start_opacity(),
            width: default_start_w(),
            height: default_start_h(),
            pinned_cols: default_start_cols(),
            show_search: true,
            show_pinned: true,
            show_all_apps: true,
            show_footer: true,
            hide_system_utilities: true,
            hidden_apps: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AltTabStyle {
    Grid,
    Panorama,
    Helix,
}

impl Default for AltTabStyle {
    fn default() -> Self {
        Self::Panorama
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AltTabConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub style: AltTabStyle,
    #[serde(default = "default_true")]
    pub live_previews: bool,
    #[serde(default = "default_true")]
    pub show_close_btn: bool,
    #[serde(default)]
    pub show_all_desktops: bool,
    #[serde(default = "default_alt_tab_cols")]
    pub max_columns: usize,
    #[serde(default = "default_alt_tab_card_w")]
    pub card_width: i32,
    #[serde(default = "default_alt_tab_opacity")]
    pub bg_opacity: f32,
    #[serde(default)]
    pub bg_style: BackgroundStyle,
    #[serde(default)]
    pub bg_style_end: Option<BackgroundStyle>,
}

impl Default for AltTabConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            style: AltTabStyle::Panorama,
            live_previews: true,
            show_close_btn: true,
            show_all_desktops: false,
            max_columns: default_alt_tab_cols(),
            card_width: default_alt_tab_card_w(),
            bg_opacity: default_alt_tab_opacity(),
            bg_style: BackgroundStyle::Obsidian,
            bg_style_end: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickLookConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for QuickLookConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskMgrConfig {
    #[serde(default = "default_true")]
    pub intercept_ctrl_shift_esc: bool,
    #[serde(default)]
    pub window_width: Option<i32>,
    #[serde(default)]
    pub window_height: Option<i32>,
}

impl Default for TaskMgrConfig {
    fn default() -> Self {
        Self {
            intercept_ctrl_shift_esc: true,
            window_width: None,
            window_height: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockConfig {
    #[serde(default)]
    pub appearance: AppearanceConfig,
    #[serde(default)]
    pub behavior: BehaviorConfig,
    #[serde(default)]
    pub top_island: TopIslandConfig,
    #[serde(default)]
    pub radial_menu: RadialMenuConfig,
    #[serde(default)]
    pub music_card: MusicCardConfig,
    #[serde(default)]
    pub sticky_note: StickyNoteConfig,
    #[serde(default)]
    pub start_menu: StartMenuConfig,
    #[serde(default)]
    pub alt_tab: AltTabConfig,
    #[serde(default)]
    pub quicklook: QuickLookConfig,
    #[serde(default)]
    pub taskmgr: TaskMgrConfig,
    #[serde(default)]
    pub pinned: Vec<PinnedApp>,
}

fn default_height() -> i32 {
    58
}
fn default_icon_size() -> f32 {
    31.0
}
fn default_item_width() -> f32 {
    50.0
}
fn default_bottom_margin() -> i32 {
    14
}
fn default_corner_roundness() -> f32 {
    1.0
}
fn default_border_thickness() -> f32 {
    1.9
}
fn default_border_glow() -> f32 {
    0.65
}
fn default_focus_dimmer_opacity() -> f32 {
    0.22
}
fn default_viz_intensity() -> f32 {
    1.0
}
fn default_bg_opacity() -> f32 {
    0.88
}
fn default_mag_scale() -> f32 {
    1.52
}
fn default_mag_tilt() -> f32 {
    1.0
}
fn default_trigger_zone() -> i32 {
    10
}
fn default_hide_delay() -> u64 {
    1500
}
fn default_true() -> bool {
    true
}
fn default_timer_presets() -> [u32; 3] {
    [5, 15, 25]
}
fn default_note_text() -> String {
    "• Note rapide\n• Clicca qui per scrivere...".to_string()
}
fn default_note_x() -> i32 {
    -1
}
fn default_note_y() -> i32 {
    96
}
fn default_note_w() -> i32 {
    272
}
fn default_note_h() -> i32 {
    210
}
fn default_note_opacity() -> f32 {
    0.86
}
fn default_note_font() -> f32 {
    14.5
}
fn default_start_opacity() -> f32 {
    0.92
}
fn default_start_w() -> i32 {
    560
}
fn default_start_h() -> i32 {
    590
}
fn default_start_cols() -> usize {
    5
}
fn default_wallpaper_boost() -> f32 {
    1.25
}
fn default_notif_duration_ms() -> u64 {
    4800
}
fn default_alt_tab_cols() -> usize {
    4
}
fn default_alt_tab_card_w() -> i32 {
    310
}
fn default_alt_tab_opacity() -> f32 {
    0.88
}

impl DockConfig {
    pub fn config_path() -> PathBuf {
        if let Ok(appdata) = std::env::var("APPDATA") {
            let dir = PathBuf::from(appdata).join("PillDock");
            let _ = fs::create_dir_all(&dir);
            dir.join("config.json")
        } else {
            PathBuf::from("config.json")
        }
    }

    pub fn load_or_create() -> Self {
        let path = Self::config_path();
        if path.exists() {
            if let Ok(content) = fs::read_to_string(&path) {
                if let Ok(cfg) = serde_json::from_str::<DockConfig>(&content) {
                    return cfg;
                }
            }
        }
        let cfg = Self::default_with_detected_apps();
        let _ = cfg.save();
        cfg
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, json)
    }

    fn default_with_detected_apps() -> Self {
        let mut pinned = Vec::new();
        let candidates = [
            ("Esplora file", r"C:\Windows\explorer.exe"),
            (
                "Chrome",
                r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            ),
            (
                "Edge",
                r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            ),
            (
                "Firefox",
                r"C:\Program Files\Mozilla Firefox\firefox.exe",
            ),
            (
                "Brave",
                r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
            ),
            ("Blocco note", r"C:\Windows\System32\notepad.exe"),
        ];

        for (name, path) in candidates {
            if Path::new(path).exists() {
                pinned.push(PinnedApp {
                    name: name.to_string(),
                    exe_path: path.to_string(),
                    args: String::new(),
                });
            }
        }

        // Check per-user installed apps (Terminal, VS Code, Spotify, Discord)
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let user_candidates = [
                (
                    "Terminal",
                    format!(r"{}\Microsoft\WindowsApps\wt.exe", local),
                ),
                (
                    "VS Code",
                    format!(r"{}\Programs\Microsoft VS Code\Code.exe", local),
                ),
                (
                    "Spotify",
                    format!(r"{}\Microsoft\WindowsApps\Spotify.exe", local),
                ),
            ];
            for (name, path) in user_candidates {
                if Path::new(&path).exists() {
                    pinned.push(PinnedApp {
                        name: name.to_string(),
                        exe_path: path,
                        args: String::new(),
                    });
                }
            }
        }

        Self {
            appearance: AppearanceConfig::default(),
            behavior: BehaviorConfig::default(),
            top_island: TopIslandConfig::default(),
            radial_menu: RadialMenuConfig::default(),
            music_card: MusicCardConfig::default(),
            sticky_note: StickyNoteConfig::default(),
            start_menu: StartMenuConfig::default(),
            alt_tab: AltTabConfig::default(),
            quicklook: QuickLookConfig::default(),
            taskmgr: TaskMgrConfig::default(),
            pinned,
        }
    }

    pub fn add_pinned_if_missing(&mut self, name: &str, exe_path: &str) -> bool {
        let norm = normalize_path(exe_path);
        if norm.is_empty() || self.pinned.iter().any(|p| normalize_path(&p.exe_path) == norm) {
            return false;
        }
        self.pinned.push(PinnedApp {
            name: name.to_string(),
            exe_path: exe_path.to_string(),
            args: String::new(),
        });
        let _ = self.save();
        true
    }

    pub fn toggle_pin(&mut self, name: &str, exe_path: &str) -> bool {
        let norm = normalize_path(exe_path);
        let name_norm = name.trim().to_lowercase();
        if let Some(idx) = self.pinned.iter().position(|p| {
            normalize_path(&p.exe_path) == norm
                || (!name_norm.is_empty() && p.name.trim().to_lowercase() == name_norm)
        }) {
            self.pinned.remove(idx);
            let _ = self.save();
            false
        } else {
            self.pinned.push(PinnedApp {
                name: name.to_string(),
                exe_path: exe_path.to_string(),
                args: String::new(),
            });
            let _ = self.save();
            true
        }
    }
}

pub fn normalize_path(path: &str) -> String {
    path.trim().replace('/', "\\").to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_island_config_defaults_notch_style_to_classic_for_legacy_json() {
        let legacy_json = r#"{"enabled": true}"#;
        let parsed: TopIslandConfig = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(parsed.notch_style, NotchStyle::Classic);
        assert!(parsed.show_live_lyrics);
    }

    #[test]
    fn notch_style_roundtrips_pixel_perch_snake_case() {
        let json = r#"{"enabled": true, "notch_style": "pixel_perch"}"#;
        let parsed: TopIslandConfig = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.notch_style, NotchStyle::PixelPerch);
    }

    #[test]
    fn appearance_config_defaults_surface_mode_to_classic() {
        let parsed: AppearanceConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed.surface_mode, SurfaceMode::Classic);
        assert!(parsed.liquid_cursor_specular);
        assert!((parsed.liquid_refraction - 0.68).abs() < 1e-4);

        let lg: AppearanceConfig =
            serde_json::from_str(r#"{"surface_mode":"liquid_glass","liquid_refraction":0.85}"#)
                .unwrap();
        assert_eq!(lg.surface_mode, SurfaceMode::LiquidGlass);
        assert!((lg.liquid_refraction - 0.85).abs() < 1e-4);
    }

    #[test]
    fn quicklook_config_defaults_to_enabled_for_legacy_json() {
        let parsed: DockConfig = serde_json::from_str("{}").unwrap();
        assert!(parsed.quicklook.enabled);

        let disabled: QuickLookConfig = serde_json::from_str(r#"{"enabled":false}"#).unwrap();
        assert!(!disabled.enabled);
    }

    #[test]
    fn start_menu_config_defaults_filter_and_hidden_apps_for_legacy_json() {
        let parsed: StartMenuConfig = serde_json::from_str("{}").unwrap();
        assert!(parsed.hide_system_utilities);
        assert!(parsed.hidden_apps.is_empty());
    }

    #[test]
    fn taskmgr_config_defaults_to_enabled_for_legacy_json() {
        let parsed: DockConfig = serde_json::from_str("{}").unwrap();
        assert!(parsed.taskmgr.intercept_ctrl_shift_esc);
        assert!(parsed.taskmgr.window_width.is_none());
        assert!(parsed.taskmgr.window_height.is_none());
        assert!(parsed.music_card.width.is_none());
        assert!(parsed.music_card.height.is_none());

        let disabled: TaskMgrConfig = serde_json::from_str(
            r#"{"intercept_ctrl_shift_esc":false,"window_width":960,"window_height":640}"#,
        )
        .unwrap();
        assert!(!disabled.intercept_ctrl_shift_esc);
        assert_eq!(disabled.window_width, Some(960));
        assert_eq!(disabled.window_height, Some(640));
    }

    #[test]
    fn alt_tab_config_defaults_show_all_desktops_to_false() {
        let parsed: AltTabConfig = serde_json::from_str("{}").unwrap();
        assert!(!parsed.show_all_desktops);

        let enabled: AltTabConfig = serde_json::from_str(r#"{"show_all_desktops":true}"#).unwrap();
        assert!(enabled.show_all_desktops);
    }

    #[test]
    fn radial_menu_config_defaults_background_for_legacy_json() {
        let parsed: RadialMenuConfig = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert_eq!(parsed.bg_style, BackgroundStyle::Obsidian);
        assert!(parsed.bg_style_end.is_none());
        assert!((parsed.bg_opacity - 0.90).abs() < 1e-3);

        let custom: RadialMenuConfig = serde_json::from_str(
            r#"{"bg_style":"emerald","bg_style_end":"ocean","bg_opacity":0.82}"#,
        )
        .unwrap();
        assert_eq!(custom.bg_style, BackgroundStyle::Emerald);
        assert_eq!(custom.bg_style_end, Some(BackgroundStyle::Ocean));
        assert!((custom.bg_opacity - 0.82).abs() < 1e-3);
    }

    #[test]
    fn theme_preset_switches_cleanly_including_start_surface_and_wallpaper_override() {
        let mut cfg = DockConfig {
            appearance: AppearanceConfig::default(),
            behavior: BehaviorConfig::default(),
            top_island: TopIslandConfig::default(),
            radial_menu: RadialMenuConfig::default(),
            music_card: MusicCardConfig::default(),
            sticky_note: StickyNoteConfig::default(),
            start_menu: StartMenuConfig::default(),
            alt_tab: AltTabConfig::default(),
            quicklook: QuickLookConfig::default(),
            taskmgr: TaskMgrConfig::default(),
            pinned: Vec::new(),
        };
        cfg.appearance.wallpaper_accent_enabled = true;
        cfg.appearance.bg_style_end = Some(BackgroundStyle::Crimson);
        cfg.top_island.bg_style_end = Some(BackgroundStyle::Amber);
        cfg.start_menu.bg_style_end = Some(BackgroundStyle::Sakura);

        ThemePreset::LiquidGlass.apply(&mut cfg);
        assert!(ThemePreset::LiquidGlass.matches(&cfg));
        assert_eq!(cfg.appearance.surface_mode, SurfaceMode::LiquidGlass);
        assert_eq!(cfg.start_menu.bg_style, BackgroundStyle::LiquidGlass);
        assert!(!cfg.appearance.wallpaper_accent_enabled);
        assert!(cfg.appearance.bg_style_end.is_none());
        assert!(cfg.top_island.bg_style_end.is_none());
        assert!(cfg.start_menu.bg_style_end.is_none());

        ThemePreset::NeonViolet.apply(&mut cfg);
        assert!(ThemePreset::NeonViolet.matches(&cfg));
        assert!(!ThemePreset::LiquidGlass.matches(&cfg));
        assert_eq!(cfg.appearance.surface_mode, SurfaceMode::Classic);
        assert_eq!(cfg.start_menu.bg_style, BackgroundStyle::Midnight);
        assert!(cfg.appearance.border_aurora);
    }
}
