use windows::core::s;
use windows::Win32::Foundation::{BOOL, HWND};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows::Win32::UI::Controls::MARGINS;

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32, // 0xAABBGGRR
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    pv_data: *mut std::ffi::c_void,
    cb_data: usize,
}

const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_DISABLED: u32 = 0;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

type SetWindowCompositionAttributeFn =
    unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;

/// Applies Windows 11 Acrylic blur behind the window with a subtle dark smoked-glass tint.
pub fn apply_acrylic_blur(hwnd: HWND, enabled: bool, opacity: f32) {
    unsafe {
        // Extend glass frame into full client area for alpha transparency
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

        let user32 = match GetModuleHandleA(s!("user32.dll")) {
            Ok(m) => m,
            Err(_) => return,
        };
        let proc = match GetProcAddress(user32, s!("SetWindowCompositionAttribute")) {
            Some(p) => p,
            None => return,
        };
        let set_wca: SetWindowCompositionAttributeFn = std::mem::transmute(proc);

        let alpha = ((opacity.clamp(0.15, 0.95) * 255.0) as u32) << 24;
        // Very subtle dark obsidian tint (#0E1013 in ABGR)
        let tint_bgr: u32 = 0x0013100E;

        let mut policy = AccentPolicy {
            accent_state: if enabled {
                ACCENT_ENABLE_ACRYLICBLURBEHIND
            } else {
                ACCENT_DISABLED
            },
            accent_flags: 2,
            gradient_color: alpha | tint_bgr,
            animation_id: 0,
        };

        let mut data = WindowCompositionAttribData {
            attrib: WCA_ACCENT_POLICY,
            pv_data: &mut policy as *mut _ as *mut std::ffi::c_void,
            cb_data: std::mem::size_of::<AccentPolicy>(),
        };

        let _ = set_wca(hwnd, &mut data);
    }
}

/// Clips the window (and its DWM Acrylic blur) into an exact pill capsule shape.
pub fn apply_pill_region(hwnd: HWND, width: i32, height: i32) {
    unsafe {
        // +1 on right/bottom compensates for GDI exclusive right/bottom coordinates
        let rgn = CreateRoundRectRgn(0, 0, width + 1, height + 1, height, height);
        if !rgn.is_invalid() {
            // SetWindowRgn takes ownership of rgn
            let _ = SetWindowRgn(hwnd, rgn, true);
        }
    }
}
