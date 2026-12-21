# Pill-dock

A lightweight, native pill-shaped dock and desktop shell enhancement for Windows, written in Rust using Win32, Direct2D, and DirectWrite.

## Features

- **Pill Dock**: Pinned and running apps, live window previews, tooltips, auto-hide modes, and customizable themes/accents.
- **Top Island**: Floating top bar with clock, calendar, weather popup, timer, and system monitor.
- **Media & Audio**: Floating music card with playback controls, audio visualizer, per-app audio mixer, and volume OSD.
- **Control Center**: Quick access to Wi-Fi, Bluetooth, and audio controls.
- **Extras**: App launcher, radial menu, sticky notes, focus dimmer, active window border, and a built-in settings UI.

## Requirements

- Windows 10 / 11 (x64)
- Rust toolchain (`stable-x86_64-pc-windows-gnu`, automatically selected via `rust-toolchain.toml`)

## Build & Run

```powershell
# Run in release mode
cargo run --release

# Build standalone executable (target/release/pill-dock.exe)
cargo build --release
```
