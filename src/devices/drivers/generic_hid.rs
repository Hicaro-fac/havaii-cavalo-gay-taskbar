use std::ptr::null_mut;

use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDP_VALUE_CAPS, HidD_FreePreparsedData, HidD_GetPreparsedData, HidP_Feature,
    HidP_GetSpecificValueCaps, HidP_GetUsageValue, HidP_Input,
};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

use crate::config::to_wide;
use crate::devices::drivers::{DriverReading, infer_hid_kind};
use crate::devices::hid_win::{HidHandle, LogicalHidDevice};
use crate::devices::{ConnectionMode, PeripheralKind};

const HIDP_STATUS_SUCCESS: i32 = 0x00110000;
const USAGE_PAGE_GENERIC_DEVICE: u16 = 0x0006;
const USAGE_BATTERY_STRENGTH: u16 = 0x0020;

/// Read-only standard USB-IF HID Battery Strength (Usage Page 0x0006, Usage 0x0020) driver.
/// Automatically discovers and reads any standards-compliant wireless mouse, keyboard,
/// trackpad, headset, or gamepad that exposes Battery Strength in a Feature or Input report —
/// with ZERO writes and zero risk to device firmware.
pub fn try_poll(dev: &LogicalHidDevice) -> Option<DriverReading> {
    // Skip UPS / internal power devices (UsagePage 0x84 Power Device) so we never show a UPS/laptop battery
    if dev.channels.iter().any(|c| c.usage_page == 0x0084) {
        return None;
    }

    // Only inspect devices that look like a user peripheral (Mouse, Keyboard, Gamepad, Consumer/Audio, or Digitizer)
    let looks_like_peripheral = dev.channels.iter().any(|c| {
        (c.usage_page == 0x0001 && matches!(c.usage, 0x02 | 0x04 | 0x05 | 0x06))
            || c.usage_page == 0x000C
            || c.usage_page == 0x000D
    });
    if !looks_like_peripheral {
        return None;
    }

    for ch in &dev.channels {
        if let Some(pct) = read_hid_battery_strength(&ch.path, ch.feature_len, ch.input_len) {
            let is_bt = ch.path.to_ascii_lowercase().contains("bth")
                || ch.path.to_ascii_lowercase().contains("00001812")
                || ch.path.to_ascii_lowercase().contains("00001124");
            let kind = infer_hid_kind(dev, PeripheralKind::Mouse);
            let model = dev.display_name("Periférico Sem Fio (HID)");
            return Some(DriverReading {
                id: dev.id.clone(),
                kind,
                model_name: model,
                connection: if is_bt {
                    ConnectionMode::Bluetooth
                } else {
                    ConnectionMode::Wireless24G
                },
                percentage: Some(pct),
                charging: false,
                asleep_or_off: false,
                detail: if is_bt {
                    format!("Bluetooth HID Padrão — {}%", pct)
                } else {
                    format!("HID Battery Strength — {}%", pct)
                },
                driver_name: "hid-battery-strength",
            });
        }
    }

    None
}

fn read_hid_battery_strength(path: &str, feature_len: u16, input_len: u16) -> Option<u8> {
    let wide = to_wide(path);
    unsafe {
        let h = CreateFileW(
            wide.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null_mut(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            return None;
        }

        let mut pp_data = 0isize;
        if HidD_GetPreparsedData(h, &mut pp_data) == 0 || pp_data == 0 {
            CloseHandle(h);
            return None;
        }

        let result = try_query_caps(path, pp_data, HidP_Feature, feature_len)
            .or_else(|| try_query_caps(path, pp_data, HidP_Input, input_len));

        HidD_FreePreparsedData(pp_data);
        CloseHandle(h);
        result
    }
}

unsafe fn try_query_caps(
    path: &str,
    pp_data: isize,
    report_type: i32,
    report_len: u16,
) -> Option<u8> {
    if report_len < 2 {
        return None;
    }
    let mut cap_count: u16 = 4;
    let mut caps: [HIDP_VALUE_CAPS; 4] = unsafe { std::mem::zeroed() };
    let st = unsafe {
        HidP_GetSpecificValueCaps(
            report_type,
            USAGE_PAGE_GENERIC_DEVICE,
            0,
            USAGE_BATTERY_STRENGTH,
            caps.as_mut_ptr(),
            &mut cap_count,
            pp_data,
        )
    };
    if st != HIDP_STATUS_SUCCESS || cap_count == 0 {
        return None;
    }

    let cap = &caps[0];
    let rid = cap.ReportID;
    let handle = HidHandle::open_feature(path)?;
    let mut buf = vec![0u8; report_len as usize];
    buf[0] = rid;

    let ok = if report_type == HidP_Feature {
        handle.get_feature(&mut buf)
    } else {
        handle.get_input_report(&mut buf)
    };
    if !ok {
        return None;
    }

    let mut raw_val: u32 = 0;
    let st2 = unsafe {
        HidP_GetUsageValue(
            report_type,
            USAGE_PAGE_GENERIC_DEVICE,
            cap.LinkCollection,
            USAGE_BATTERY_STRENGTH,
            &mut raw_val,
            pp_data,
            buf.as_ptr(),
            buf.len() as u32,
        )
    };
    if st2 != HIDP_STATUS_SUCCESS {
        return None;
    }

    let min = cap.LogicalMin.max(0) as u32;
    let max = cap.LogicalMax.max(1) as u32;
    if raw_val == 0 && min == 0 {
        // 0 is commonly "not yet reported" on idle wireless dongles
        return None;
    }
    if max <= 100 && raw_val <= 100 {
        if max == 100 {
            return Some(raw_val as u8);
        }
        if max > min && raw_val >= min {
            let pct = (((raw_val - min) * 100 + (max - min) / 2) / (max - min)).min(100) as u8;
            return Some(pct);
        }
    } else if max > min && raw_val >= min && raw_val <= max {
        let pct = (((raw_val - min) * 100 + (max - min) / 2) / (max - min)).min(100) as u8;
        return Some(pct);
    }

    None
}
