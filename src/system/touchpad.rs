use std::collections::HashMap;
use std::time::Instant;
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidP_GetCaps, HidP_GetUsageValue, HidP_GetValueCaps, HidP_Input, HIDP_CAPS, HIDP_VALUE_CAPS,
    PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM};
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, RegisterRawInputDevices, HRAWINPUT, RAWINPUT,
    RAWINPUTDEVICE, RAWINPUTHEADER, RIDEV_INPUTSINK, RIDI_PREPARSEDDATA, RID_INPUT,
};

const HID_USAGE_PAGE_GENERIC: u16 = 0x01;
const HID_USAGE_GENERIC_X: u16 = 0x30;
const HID_USAGE_GENERIC_Y: u16 = 0x31;

const HID_USAGE_PAGE_DIGITIZER: u16 = 0x0D;
const HID_USAGE_DIGITIZER_TOUCH_PAD: u16 = 0x05;
const HID_USAGE_DIGITIZER_CONTACT_COUNT: u16 = 0x54;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchpadEvent {
    Step { reverse: bool },
    Commit,
    SwipeUp,
    SwipeDown,
}

struct DeviceCache {
    preparsed: Vec<u8>,
    contact_link: u16,
    x_max: i32,
    y_max: i32,
}

/// Native Windows Precision Touchpad 3-finger horizontal swipe recognizer using Raw Input HID.
/// Zero background threads, ~0% CPU when idle.
pub struct TouchpadGestureTracker {
    devices: HashMap<isize, DeviceCache>,
    tracking_three: bool,
    gesture_active: bool,
    vertical_fired: bool,
    start_x: f32,
    start_y: f32,
    anchor_x: f32,
    last_packet: Option<Instant>,
}

impl TouchpadGestureTracker {
    pub fn new() -> Self {
        Self {
            devices: HashMap::new(),
            tracking_three: false,
            gesture_active: false,
            vertical_fired: false,
            start_x: 0.0,
            start_y: 0.0,
            anchor_x: 0.0,
            last_packet: None,
        }
    }

    #[allow(dead_code)]
    pub fn is_gesture_active(&self) -> bool {
        self.gesture_active
    }

    /// Failsafe: if a 3-finger gesture was active and no HID packet arrived for >350ms
    /// (fingers lifted), commits the selection automatically.
    pub fn poll_timeout(&mut self) -> Option<TouchpadEvent> {
        if self.gesture_active {
            if let Some(t) = self.last_packet {
                if t.elapsed().as_millis() > 350 {
                    self.reset();
                    return Some(TouchpadEvent::Commit);
                }
            }
        }
        None
    }

    pub fn reset(&mut self) {
        self.tracking_three = false;
        self.gesture_active = false;
        self.vertical_fired = false;
        self.last_packet = None;
    }

    /// Processes a `WM_INPUT` message from the Precision Touchpad.
    pub fn on_wm_input(&mut self, lparam: LPARAM, enabled: bool) -> Option<TouchpadEvent> {
        if !enabled {
            self.reset();
            return None;
        }

        let hraw = HRAWINPUT(lparam.0 as *mut std::ffi::c_void);
        let mut size: u32 = 0;
        let hdr_size = std::mem::size_of::<RAWINPUTHEADER>() as u32;
        unsafe {
            if GetRawInputData(hraw, RID_INPUT, None, &mut size, hdr_size) != 0
                || size == 0
                || size > 16 * 1024
            {
                return None;
            }
        }

        let word_len = (size as usize).div_ceil(std::mem::size_of::<u64>());
        let mut buf = vec![0u64; word_len];
        let mut out_size = size;
        let copied = unsafe {
            GetRawInputData(
                hraw,
                RID_INPUT,
                Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
                &mut out_size,
                hdr_size,
            )
        };
        if copied == u32::MAX || copied < hdr_size {
            return None;
        }

        let raw = unsafe { &*(buf.as_ptr() as *const RAWINPUT) };
        // RIM_TYPEHID == 2
        if raw.header.dwType != 2 {
            return None;
        }

        let hdev = raw.header.hDevice;
        let dev_key = hdev.0 as isize;
        if !self.devices.contains_key(&dev_key) {
            if let Some(cache) = load_device_cache(hdev) {
                self.devices.insert(dev_key, cache);
            } else {
                return None;
            }
        }
        let cache = self.devices.get(&dev_key)?;

        let hid = unsafe { &raw.data.hid };
        let report_size = hid.dwSizeHid as usize;
        let report_count = hid.dwCount as usize;
        if report_size == 0 || report_count == 0 {
            return None;
        }
        let raw_data_ptr = hid.bRawData.as_ptr();
        let raw_offset = (raw_data_ptr as usize).saturating_sub(buf.as_ptr() as usize);
        if raw_offset.saturating_add(report_size) > copied as usize {
            return None;
        }
        let report = unsafe { std::slice::from_raw_parts(raw_data_ptr, report_size) };
        let preparsed = PHIDP_PREPARSED_DATA(cache.preparsed.as_ptr() as isize);

        // Read Contact Count (number of fingers currently on the touchpad)
        let mut contact_count: u32 = 0;
        let ok_cnt = unsafe {
            HidP_GetUsageValue(
                HidP_Input,
                HID_USAGE_PAGE_DIGITIZER,
                0,
                HID_USAGE_DIGITIZER_CONTACT_COUNT,
                &mut contact_count,
                preparsed,
                report,
            )
            .is_ok()
        };
        if !ok_cnt {
            return None;
        }

        // Read primary finger X, Y
        let mut rx: u32 = 0;
        let mut ry: u32 = 0;
        let ok_x = unsafe {
            HidP_GetUsageValue(
                HidP_Input,
                HID_USAGE_PAGE_GENERIC,
                cache.contact_link,
                HID_USAGE_GENERIC_X,
                &mut rx,
                preparsed,
                report,
            )
            .is_ok()
        };
        let ok_y = unsafe {
            HidP_GetUsageValue(
                HidP_Input,
                HID_USAGE_PAGE_GENERIC,
                cache.contact_link,
                HID_USAGE_GENERIC_Y,
                &mut ry,
                preparsed,
                report,
            )
            .is_ok()
        };

        self.last_packet = Some(Instant::now());

        if contact_count == 3 {
            if !ok_x || !ok_y {
                return None;
            }
            let nx = (rx as f32) / (cache.x_max.max(1) as f32);
            let ny = (ry as f32) / (cache.y_max.max(1) as f32);

            if !self.tracking_three {
                self.tracking_three = true;
                self.gesture_active = false;
                self.vertical_fired = false;
                self.start_x = nx;
                self.start_y = ny;
                self.anchor_x = nx;
                return None;
            }

            if self.vertical_fired {
                return None;
            }

            let dx = nx - self.anchor_x;
            let dy = ny - self.start_y;

            if !self.gesture_active {
                // Horizontal 3-finger swipe -> PillDock Alt+Tab switcher
                if dx.abs() > 0.055 && dx.abs() > dy.abs() * 1.35 {
                    self.gesture_active = true;
                    self.anchor_x = nx;
                    return Some(TouchpadEvent::Step { reverse: dx < 0.0 });
                }
                // Vertical 3-finger swipe -> Task View (up) / Show Desktop (down)
                if dy.abs() > 0.085 && dy.abs() > (nx - self.start_x).abs() * 1.35 {
                    self.vertical_fired = true;
                    return if dy < 0.0 {
                        Some(TouchpadEvent::SwipeUp)
                    } else {
                        Some(TouchpadEvent::SwipeDown)
                    };
                }
            } else if dx.abs() > 0.085 {
                self.anchor_x = nx;
                return Some(TouchpadEvent::Step { reverse: dx < 0.0 });
            }
            None
        } else {
            let was_active = self.gesture_active;
            self.tracking_three = false;
            self.gesture_active = false;
            self.vertical_fired = false;
            if was_active {
                Some(TouchpadEvent::Commit)
            } else {
                None
            }
        }
    }
}

/// Registers `hwnd` to receive Windows Precision Touchpad HID Raw Input packets even when unfocused.
pub fn register_touchpad_raw_input(hwnd: HWND) {
    let rid = RAWINPUTDEVICE {
        usUsagePage: HID_USAGE_PAGE_DIGITIZER,
        usUsage: HID_USAGE_DIGITIZER_TOUCH_PAD,
        dwFlags: RIDEV_INPUTSINK,
        hwndTarget: hwnd,
    };
    unsafe {
        let _ = RegisterRawInputDevices(&[rid], std::mem::size_of::<RAWINPUTDEVICE>() as u32);
    }
}

fn load_device_cache(hdev: HANDLE) -> Option<DeviceCache> {
    unsafe {
        let mut size: u32 = 0;
        let _ = GetRawInputDeviceInfoW(hdev, RIDI_PREPARSEDDATA, None, &mut size);
        if size == 0 || size > 64 * 1024 {
            return None;
        }
        let mut preparsed = vec![0u8; size as usize];
        let got = GetRawInputDeviceInfoW(
            hdev,
            RIDI_PREPARSEDDATA,
            Some(preparsed.as_mut_ptr() as *mut std::ffi::c_void),
            &mut size,
        );
        if got == u32::MAX {
            return None;
        }

        let pp = PHIDP_PREPARSED_DATA(preparsed.as_ptr() as isize);
        let mut caps = HIDP_CAPS::default();
        if HidP_GetCaps(pp, &mut caps).is_err() {
            return None;
        }
        if caps.UsagePage != HID_USAGE_PAGE_DIGITIZER
            || caps.Usage != HID_USAGE_DIGITIZER_TOUCH_PAD
        {
            return None;
        }

        let mut val_len = caps.NumberInputValueCaps;
        let mut val_caps = vec![HIDP_VALUE_CAPS::default(); val_len as usize];
        let _ = HidP_GetValueCaps(HidP_Input, val_caps.as_mut_ptr(), &mut val_len, pp);

        let mut contact_link: u16 = 1;
        let mut x_max: i32 = 4096;
        let mut y_max: i32 = 4096;
        let mut found_x = false;
        let mut found_y = false;

        for vc in &val_caps[..val_len as usize] {
            if vc.UsagePage == HID_USAGE_PAGE_GENERIC && vc.LinkCollection > 0 {
                let usage = vc.Anonymous.NotRange.Usage;
                if usage == HID_USAGE_GENERIC_X && !found_x {
                    contact_link = vc.LinkCollection;
                    if vc.LogicalMax > 0 {
                        x_max = vc.LogicalMax;
                    }
                    found_x = true;
                } else if usage == HID_USAGE_GENERIC_Y && !found_y && vc.LinkCollection == contact_link
                {
                    if vc.LogicalMax > 0 {
                        y_max = vc.LogicalMax;
                    }
                    found_y = true;
                }
            }
        }

        Some(DeviceCache {
            preparsed,
            contact_link,
            x_max,
            y_max,
        })
    }
}
