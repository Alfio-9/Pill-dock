use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::Ioctl::FSCTL_GET_REPARSE_POINT;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON,
    SHGFI_LARGEICON, SHGFI_SMALLICON, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetClassLongPtrW, GetIconInfo, SendMessageTimeoutW, GCLP_HICON, HICON, ICONINFO,
    ICON_BIG, ICON_SMALL2, SMTO_ABORTIFHUNG, WM_GETICON,
};

const IO_REPARSE_TAG_APPEXECLINK: u32 = 0x8000_001B;

#[derive(Clone)]
pub struct IconData {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

pub struct IconCache {
    entries: HashMap<String, Option<IconData>>,
}

impl IconCache {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    pub fn is_cached(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
    }

    pub fn remove(&mut self, key: &str) {
        self.entries.remove(key);
    }

    pub fn get_or_load(
        &mut self,
        key: &str,
        exe_path: &str,
        hwnd: Option<HWND>,
    ) -> Option<&IconData> {
        if !self.entries.contains_key(key) {
            let icon = extract_icon(exe_path, hwnd);
            self.entries.insert(key.to_string(), icon);
        }
        self.entries.get(key).and_then(|o| o.as_ref())
    }
}

/// Ultra-lightweight 16px/24px icon extraction via `SHGetFileInfoW(SHGFI_SMALLICON)` only.
/// Avoids activating `IShellItemImageFactory` (`Windows.Storage.dll` / `CoreUIComponents.dll`)
/// for high-count small-icon lists such as `pill-taskmgr`.
pub fn extract_small_icon_fast(exe_path: &str) -> Option<IconData> {
    if exe_path.is_empty() {
        return None;
    }
    unsafe {
        let wide = to_wide(exe_path);
        let mut shfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_SMALLICON,
        );
        if res != 0 && !shfi.hIcon.is_invalid() {
            let data = hicon_to_bgra(shfi.hIcon);
            let _ = DestroyIcon(shfi.hIcon);
            return data;
        }
    }
    None
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn extract_icon(exe_path: &str, hwnd: Option<HWND>) -> Option<IconData> {
    // 0. Native shell:AppsFolder\<AUMID> entry (Win32 + UWP / Microsoft Store)
    if exe_path.len() >= 17 && exe_path[..17].eq_ignore_ascii_case("shell:AppsFolder\\") {
        if let Some(data) = extract_via_shell_item(exe_path, 64) {
            return Some(data);
        }
    }

    // 1. If this is a Microsoft Store App Execution Alias (e.g. WindowsApps\wt.exe),
    //    resolve its AUMID from the reparse point and fetch the crisp Store icon from shell:AppsFolder.
    if exe_path.to_lowercase().contains("\\windowsapps\\") {
        if let Some((aumid, real_exe)) = resolve_app_exec_alias(exe_path) {
            if !aumid.is_empty() {
                let apps_folder_path = format!("shell:AppsFolder\\{}", aumid);
                if let Some(data) = extract_via_shell_item(&apps_folder_path, 64) {
                    return Some(data);
                }
            }
            if !real_exe.is_empty() {
                if let Some(data) = extract_via_shell_item(&real_exe, 64) {
                    return Some(data);
                }
            }
        }
    }

    // 2. Try crisp 64x64 shell icon via IShellItemImageFactory
    if !exe_path.is_empty() {
        if let Some(data) = extract_via_shell_item(exe_path, 64) {
            return Some(data);
        }
    }

    // 3. Try window HICON if running (great fallback for UWP / custom runtime icons)
    if let Some(h) = hwnd {
        if let Some(data) = extract_from_hwnd(h) {
            return Some(data);
        }
    }

    // 4. Final fallback: SHGetFileInfoW
    if !exe_path.is_empty() {
        if let Some(data) = extract_from_path(exe_path) {
            return Some(data);
        }
    }

    None
}

/// Parses a Windows `IO_REPARSE_TAG_APPEXECLINK` reparse point (e.g. `wt.exe`, `Spotify.exe`)
/// and returns `(AppUserModelId, TargetExePath)`.
fn resolve_app_exec_alias(path: &str) -> Option<(String, String)> {
    unsafe {
        let wide = to_wide(path);
        let handle = CreateFileW(
            PCWSTR(wide.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
        .ok()?;

        let mut buf = vec![0u8; 4096];
        let mut bytes_returned: u32 = 0;
        let ok = DeviceIoControl(
            handle,
            FSCTL_GET_REPARSE_POINT,
            None,
            0,
            Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
            buf.len() as u32,
            Some(&mut bytes_returned),
            None,
        );
        let _ = CloseHandle(handle);

        if ok.is_err() || bytes_returned < 16 {
            return None;
        }

        let tag = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        if tag != IO_REPARSE_TAG_APPEXECLINK {
            return None;
        }

        // Offset 8..12 is version (u32); offset 12.. is NUL-terminated UTF-16LE strings:
        // [0] = PackageId, [1] = AppUserModelId, [2] = TargetExePath
        let data = &buf[12..bytes_returned as usize];
        let u16s: Vec<u16> = data
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();

        let strings: Vec<String> = u16s
            .split(|&c| c == 0)
            .filter(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .collect();

        let aumid = strings.get(1).cloned().unwrap_or_default();
        let target_exe = strings.get(2).cloned().unwrap_or_default();
        if aumid.is_empty() && target_exe.is_empty() {
            None
        } else {
            Some((aumid, target_exe))
        }
    }
}

/// Extracts a high-resolution shell icon (e.g. 128x128) for any file or folder path,
/// falling back to `SHGetFileInfoW` if `IShellItemImageFactory` is unavailable.
pub fn extract_shell_icon(path: &str, size_px: i32) -> Option<IconData> {
    if path.is_empty() {
        return None;
    }
    extract_via_shell_item(path, size_px).or_else(|| extract_from_path(path))
}

fn extract_via_shell_item(parsing_name: &str, size_px: i32) -> Option<IconData> {
    unsafe {
        let wide = to_wide(parsing_name);
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
        let sz = SIZE {
            cx: size_px,
            cy: size_px,
        };
        let hbmp = factory
            .GetImage(sz, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
            .or_else(|_| factory.GetImage(sz, SIIGBF_BIGGERSIZEOK))
            .ok()?;
        let data = hbitmap_to_bgra(hbmp, None);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        data
    }
}

fn extract_from_path(exe_path: &str) -> Option<IconData> {
    unsafe {
        let wide = to_wide(exe_path);
        let mut shfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res != 0 && !shfi.hIcon.is_invalid() {
            let data = hicon_to_bgra(shfi.hIcon);
            let _ = DestroyIcon(shfi.hIcon);
            return data;
        }
    }
    None
}

fn extract_from_hwnd(hwnd: HWND) -> Option<IconData> {
    unsafe {
        let mut result: usize = 0;
        let _ = SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            windows::Win32::Foundation::WPARAM(ICON_BIG as usize),
            windows::Win32::Foundation::LPARAM(0),
            SMTO_ABORTIFHUNG,
            100,
            Some(&mut result),
        );
        if result == 0 {
            let _ = SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                windows::Win32::Foundation::WPARAM(ICON_SMALL2 as usize),
                windows::Win32::Foundation::LPARAM(0),
                SMTO_ABORTIFHUNG,
                100,
                Some(&mut result),
            );
        }
        if result == 0 {
            result = GetClassLongPtrW(hwnd, GCLP_HICON);
        }
        if result != 0 {
            let hicon = HICON(result as *mut std::ffi::c_void);
            return hicon_to_bgra(hicon);
        }
    }
    None
}

fn hicon_to_bgra(hicon: HICON) -> Option<IconData> {
    unsafe {
        let mut info = ICONINFO::default();
        if GetIconInfo(hicon, &mut info).is_err() {
            return None;
        }
        let hbm_color = info.hbmColor;
        let hbm_mask = info.hbmMask;

        let result = if !hbm_color.is_invalid() {
            let mask_opt = if !hbm_mask.is_invalid() {
                Some(hbm_mask)
            } else {
                None
            };
            hbitmap_to_bgra(hbm_color, mask_opt)
        } else {
            None
        };

        if !hbm_color.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(hbm_color.0));
        }
        if !hbm_mask.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(hbm_mask.0));
        }

        result
    }
}

unsafe fn hbitmap_to_bgra(hbm_color: HBITMAP, hbm_mask: Option<HBITMAP>) -> Option<IconData> {
    let mut bmp = BITMAP::default();
    let got = GetObjectW(
        HGDIOBJ(hbm_color.0),
        std::mem::size_of::<BITMAP>() as i32,
        Some(&mut bmp as *mut _ as *mut std::ffi::c_void),
    );
    if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
        return None;
    }

    let width = bmp.bmWidth as u32;
    let height = bmp.bmHeight as u32;
    let hdc = CreateCompatibleDC(None);
    if hdc.is_invalid() {
        return None;
    }
    let mut bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32), // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut pixels = vec![0u8; (width * height * 4) as usize];
    let lines = GetDIBits(
        hdc,
        hbm_color,
        0,
        height,
        Some(pixels.as_mut_ptr() as *mut std::ffi::c_void),
        &mut bi,
        DIB_RGB_COLORS,
    );

    if lines <= 0 {
        let _ = DeleteDC(hdc);
        return None;
    }

    let has_alpha = pixels.chunks_exact(4).any(|px| px[3] != 0);
    if !has_alpha {
        if let Some(mask) = hbm_mask {
            let mut mask_pixels = vec![0u8; (width * height * 4) as usize];
            let mask_lines = GetDIBits(
                hdc,
                mask,
                0,
                height,
                Some(mask_pixels.as_mut_ptr() as *mut std::ffi::c_void),
                &mut bi,
                DIB_RGB_COLORS,
            );
            if mask_lines > 0 {
                for (px, m) in pixels.chunks_exact_mut(4).zip(mask_pixels.chunks_exact(4)) {
                    px[3] = if m[0] == 0 { 255 } else { 0 };
                }
            } else {
                for px in pixels.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            }
        } else {
            for px in pixels.chunks_exact_mut(4) {
                px[3] = 255;
            }
        }
    }

    // Premultiply alpha for Direct2D
    for px in pixels.chunks_exact_mut(4) {
        let a = px[3] as u32;
        px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
        px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
        px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
    }

    let _ = DeleteDC(hdc);
    Some(IconData {
        width,
        height,
        bgra: pixels,
    })
}
