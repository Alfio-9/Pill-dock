<div align="center">

# Pill Suite (`pill-dock` & `pill-taskmgr`)

**A lightweight, native desktop shell enhancement and standalone Task Manager for Windows 10 / 11 — written in pure Rust with Win32, Direct2D, and DirectWrite.**

Zero Electron. Zero WebView2. Zero external runtimes. **2.78 MB total.**

![Platform](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011%20(x64)-0078D6?style=flat-square&logo=windows)
![Language](https://img.shields.io/badge/Rust-2021-DEA584?style=flat-square&logo=rust)
![Renderer](https://img.shields.io/badge/Renderer-Direct2D%20%2F%20DirectWrite-6C5CE7?style=flat-square)
![Binary Size](https://img.shields.io/badge/Release%20Suite-2.78%20MB-2ECC71?style=flat-square)
![Status](https://img.shields.io/badge/Status-Beta-F39C12?style=flat-square)

</div>

---

## Benchmarks — Windows 11 vs Pill Suite

Measured on **Windows 11 Home 26H2 (Build 26300.10251)** · Intel Core Ultra 7 155H (16C / 22T) · 16 GB RAM · RTX 4050 Laptop (3-run averages).

![Windows 11 vs Pill Suite Benchmark](docs/images/benchmark.jpg)

| Metric | Windows 11 Native | Pill Suite (Rust / Direct2D) | Difference |
| :--- | :---: | :---: | :---: |
| **Shell & Overlay RAM** *(WorkingSet)* | `680.4 MB` *(5 processes)* | **`15.8 MB`** | **43.1x less** (`-97.7%`) |
| **Task Manager RAM** *(WorkingSet / Private)* | `185.1 MB / 115.2 MB` | **`36.3 MB / 40.2 MB`** | **5.1x less** (`-80.4%`) |
| **Task Manager Launch Time** *(3 cold starts)* | `668 ms` | **`109 ms`** | **6.1x faster** (`-83.7%`) |
| **Task Manager Idle CPU** *(4s post-open)* | `2.20%` | **`0.09%`** | **24.4x lower** (`-95.9%`) |
| **Resident Shell Idle CPU** *(always active)* | — | **`0.06%`** | **~0% idle** |
| **Release Binary Size** *(zero external runtimes)* | OS / WinUI components | **`2.78 MB` total** | `1.83 MB` + `0.95 MB` |

---

## Features

### Shell & Navigation
- **Pill Dock**: Pinned and running apps, live DWM window previews, tooltips, multi-monitor taskbar hiding, smart auto-hide modes, and fullscreen game detection.
- **Top Island & Pixel Perch**: Floating top dynamic bar with clock, live weather popup, calendar, timer, media playback, system event banners (charger / USB / Bluetooth), and native Windows toast notifications.
- **Custom Start Menu & App Launcher**: Fast indexed application catalog with instant search, pinned apps, and power actions.
- **Glass Alt-Tab Switcher**: Three switchable layouts (**Grid**, **Panorama**, **Helix**) with live DWM thumbnails, close buttons, and optional **Virtual Desktop** grouping & badges.
- **QuickLook Preview**: Press `Space` on any file selected in Windows Explorer for an instant floating preview.
- **Radial Menu**: Customizable 6-slice quick-action wheel with independent background and opacity settings.

### Standalone Pill Task Manager (`pill-taskmgr`)
- **Single-Syscall Telemetry**: Uses `NtQuerySystemInformation` in one call per tick with cached executable paths, zero Registry/IFEO writes, and `Condvar` sleep (0% CPU when minimized).
- **Drop-In `Ctrl+Shift+Esc` Interception**: In-memory keyboard hook launches `pill-taskmgr` instead of `Taskmgr.exe` (closing `pill-dock` immediately restores the native Windows Task Manager).
- **Quick Access**: Click the CPU / RAM / Network pill directly on the Top Island to open it.

### Media, Calendar & Utilities
- **Music Card & Live Lyrics**: Floating media controller with album-art tint wash, playback controls, synced lyrics, and real-time audio visualizer.
- **Control Center & Audio Mixer**: Quick toggles for Wi-Fi, Bluetooth, per-app volume mixer, and unified volume/brightness OSD.
- **Google Calendar Sync**: Supports both zero-OAuth private `.ics` feeds and full two-way **Google Calendar API v3** sync (Desktop OAuth 2.0 loopback with Windows DPAPI token encryption).
- **Productivity & Focus**: Sticky notes, Focus Dimmer, active Window Border highlight, and Precision Touchpad HID gesture support.

---

## Themes & Visual Materials

All surfaces (Dock, Top Island, Pixel Perch, Start Menu, Radial Menu, Music Card, OSD, and popups) share a unified material renderer with live preview:

- **Surface Modes**: `Classic` · `Frosted` · `LiquidGlass` (with configurable refraction & cursor specular highlight)
- **Theme Presets**: `Obsidian Minimal` · `Ice Nord` · `Neon Violet` *(with aurora border)* · `Liquid Glass`
- **12 Background Styles** *(supporting dual-stop gradients)*: `Obsidian`, `LiquidDark`, `LiquidLight`, `LiquidGlass`, `IceBlue`, `Frosted`, `Midnight`, `Emerald`, `Ocean`, `Crimson`, `Sakura`, `Amber`
- **Dynamic Material You Accent**: Automatically extracts the dominant accent color from your active Windows wallpaper.

| Obsidian Minimal | Ice Nord |
| :---: | :---: |
| ![Obsidian Minimal](docs/images/theme_obsidian.png) | ![Ice Nord](docs/images/theme_ice_nord.png) |
| **Neon Violet** | **Liquid Glass** |
| ![Neon Violet](docs/images/theme_neon_violet.png) | ![Liquid Glass](docs/images/theme_liquid_glass.png) |

### Standalone Pill Task Manager (`pill-taskmgr`)

![Pill Task Manager](docs/images/taskmgr.png)

---

## Shortcuts & Gestures

| Shortcut / Input | Action |
| :--- | :--- |
| `Win` | Open custom Start Menu *(when Win-key interception is enabled)* |
| `Alt + Tab` | Open Glass Alt-Tab Switcher (`Grid` / `Panorama` / `Helix`) |
| `Ctrl + Shift + Esc` | Launch standalone `pill-taskmgr` *(in-memory hook, no Registry edits)* |
| `Space` *(in Explorer)* | Open QuickLook file preview |
| **Precision Touchpad** | Multi-finger HID swipe gestures for switcher & dock |

---

## Dependencies & Tech Stack

Pill Suite keeps its dependency tree intentionally minimal — **only 3 crates** in [`Cargo.toml`](Cargo.toml):

| Dependency | Version | Purpose |
| :--- | :---: | :--- |
| [`windows`](https://crates.io/crates/windows) | `0.58` | Native Win32, Direct2D, DirectWrite, DWM, DXGI, WIC, WASAPI, Media Control, Bluetooth/Radios, HID Raw Input, Shell, and DPAPI bindings |
| [`serde`](https://crates.io/crates/serde) | `1.0` | Config, calendar events, and token serialization (`derive`) |
| [`serde_json`](https://crates.io/crates/serde_json) | `1.0` | JSON storage for user config and API responses |

### System Requirements
- **OS**: Windows 10 / 11 (`x86_64`)
- **Runtime**: None (uses native Windows DLLs and built-in `curl.exe` for weather/lyrics/Google Calendar HTTP calls)
- **Build Toolchain**: Rust `stable-x86_64-pc-windows-gnu` (automatically selected via [`rust-toolchain.toml`](rust-toolchain.toml)) with MinGW-w64 / GCC in `PATH`

---

## Project Architecture

```text
src/
├── main.rs            # pill-dock entry point (single-instance mutex, Per-Monitor DPI v2)
├── lib.rs             # Shared pill_dock_core library
├── bin/
│   └── pill_taskmgr.rs # Standalone Task Manager binary
├── core/              # Config, global hooks, icon cache, layered surfaces, Win32 utils
├── system/            # Media, audio mixer/visualizer, lyrics, TaskMgr engine, Google Calendar,
│                      # system monitor, touchpad HID, notifications, wallpaper accent, QuickLook
└── ui/
    ├── dock/          # Main Pill Dock window, rendering, input, WndProc
    ├── overlays/      # OSD, window previews, tooltips, focus dimmer, active window border
    ├── popups/        # Top Island, Pixel Perch, Start Menu, Alt-Tab, Control Center,
    │                  # Music Card, QuickLook, Calendar, Weather, Timer, Radial Menu, Notes
    ├── settings/      # Native settings window (layout, items, input, rendering)
    └── taskmgr/       # Standalone Pill Task Manager UI & renderer
```

---

## Build & Run

```powershell
# Clone the repository
git clone https://github.com/Alfio-9/Pill-dock.git
cd Pill-dock

# Run the Pill Dock shell in release mode
cargo run --release

# Build both release binaries (pill-dock.exe & pill-taskmgr.exe)
cargo build --release --bins
```

Output binaries are generated in `target/release/`:
- `target/release/pill-dock.exe`
- `target/release/pill-taskmgr.exe`

*(Release profile uses `opt-level = 3`, `lto = true`, `codegen-units = 1`, and `strip = true`.)*
