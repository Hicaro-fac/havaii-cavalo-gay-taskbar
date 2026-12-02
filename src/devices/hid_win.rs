use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDD_ATTRIBUTES, HIDP_CAPS, HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetFeature,
    HidD_GetHidGuid, HidD_GetManufacturerString, HidD_GetPreparsedData, HidD_GetProductString,
    HidD_SetFeature, HidP_GetCaps,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile,
    WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIo, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::core::GUID;

use crate::config::to_wide;

#[derive(Debug, Clone)]
pub struct HidDeviceInfo {
    pub path: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub input_len: u16,
    pub output_len: u16,
    pub feature_len: u16,
    pub manufacturer: String,
    pub product: String,
    pub interface_num: Option<i32>,
}

fn parse_interface_num(path: &str) -> Option<i32> {
    let lower = path.to_ascii_lowercase();
    if let Some(pos) = lower.find("mi_") {
        let slice = &lower[pos + 3..];
        let hex: String = slice.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
        return i32::from_str_radix(&hex, 16).ok();
    }
    if let Some(pos) = lower.find("ig_") {
        let slice = &lower[pos + 3..];
        let hex: String = slice.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
        return i32::from_str_radix(&hex, 16).ok();
    }
    None
}

fn utf16_buf_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

/// Enumerates all currently present Win32 HID interfaces without taking exclusive locks.
pub fn enumerate_hid_devices() -> Vec<HidDeviceInfo> {
    let mut results = Vec::new();
    unsafe {
        let mut hid_guid: GUID = std::mem::zeroed();
        HidD_GetHidGuid(&mut hid_guid);

        let dev_info = SetupDiGetClassDevsW(
            &hid_guid,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if dev_info == -1 || dev_info == 0 {
            return results;
        }

        let mut idx: u32 = 0;
        loop {
            let mut iface_data: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            iface_data.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(dev_info, null(), &hid_guid, idx, &mut iface_data) == 0 {
                break;
            }
            idx += 1;

            let mut required_size: u32 = 0;
            SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                null_mut(),
                0,
                &mut required_size,
                null_mut(),
            );
            if required_size == 0 {
                continue;
            }

            let mut detail_buf = vec![0u8; required_size as usize];
            let detail_ptr = detail_buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail_ptr).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;

            if SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                detail_ptr,
                required_size,
                null_mut(),
                null_mut(),
            ) == 0
            {
                continue;
            }

            let path_ptr = &(*detail_ptr).DevicePath as *const u16;
            let mut len = 0usize;
            while *path_ptr.add(len) != 0 {
                len += 1;
            }
            let path = String::from_utf16_lossy(std::slice::from_raw_parts(path_ptr, len));
            let path_wide = to_wide(&path);

            let handle = CreateFileW(
                path_wide.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                continue;
            }

            let mut attrs: HIDD_ATTRIBUTES = std::mem::zeroed();
            attrs.Size = std::mem::size_of::<HIDD_ATTRIBUTES>() as u32;
            if HidD_GetAttributes(handle, &mut attrs) == 0 {
                CloseHandle(handle);
                continue;
            }

            let mut caps: HIDP_CAPS = std::mem::zeroed();
            let mut pp_data = 0isize;
            if HidD_GetPreparsedData(handle, &mut pp_data) != 0 {
                HidP_GetCaps(pp_data, &mut caps);
                HidD_FreePreparsedData(pp_data);
            }

            let mut m_buf = [0u16; 128];
            let mut p_buf = [0u16; 128];
            let manufacturer = if HidD_GetManufacturerString(handle, m_buf.as_mut_ptr() as *mut c_void, 256) != 0 {
                utf16_buf_to_string(&m_buf)
            } else {
                String::new()
            };
            let product = if HidD_GetProductString(handle, p_buf.as_mut_ptr() as *mut c_void, 256) != 0 {
                utf16_buf_to_string(&p_buf)
            } else {
                String::new()
            };

            CloseHandle(handle);

            results.push(HidDeviceInfo {
                interface_num: parse_interface_num(&path),
                path,
                vendor_id: attrs.VendorID,
                product_id: attrs.ProductID,
                usage_page: caps.UsagePage,
                usage: caps.Usage,
                input_len: caps.InputReportByteLength,
                output_len: caps.OutputReportByteLength,
                feature_len: caps.FeatureReportByteLength,
                manufacturer,
                product,
            });
        }

        SetupDiDestroyDeviceInfoList(dev_info);
    }
    results
}

pub struct HidHandle {
    handle: HANDLE,
    overlapped: bool,
}

impl HidHandle {
    pub fn open_feature(path: &str) -> Option<Self> {
        let wide = to_wide(path);
        unsafe {
            let mut h = CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if h == INVALID_HANDLE_VALUE || h.is_null() {
                h = CreateFileW(
                    wide.as_ptr(),
                    0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    null(),
                    OPEN_EXISTING,
                    0,
                    null_mut(),
                );
            }
            if h == INVALID_HANDLE_VALUE || h.is_null() {
                None
            } else {
                Some(Self {
                    handle: h,
                    overlapped: false,
                })
            }
        }
    }

    pub fn open_rw_overlapped(path: &str) -> Option<Self> {
        let wide = to_wide(path);
        unsafe {
            let h = CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            );
            if h == INVALID_HANDLE_VALUE || h.is_null() {
                None
            } else {
                Some(Self {
                    handle: h,
                    overlapped: true,
                })
            }
        }
    }

    pub fn set_feature(&self, data: &[u8]) -> bool {
        unsafe { HidD_SetFeature(self.handle, data.as_ptr() as *const c_void, data.len() as u32) != 0 }
    }

    pub fn get_feature(&self, buf: &mut [u8]) -> bool {
        unsafe { HidD_GetFeature(self.handle, buf.as_mut_ptr() as *mut c_void, buf.len() as u32) != 0 }
    }

    pub fn write_timeout(&self, data: &[u8], timeout_ms: u32) -> bool {
        if !self.overlapped {
            let mut written = 0u32;
            return unsafe {
                WriteFile(
                    self.handle,
                    data.as_ptr(),
                    data.len() as u32,
                    &mut written,
                    null_mut(),
                ) != 0
            };
        }
        unsafe {
            let event = CreateEventW(null(), 1, 0, null());
            if event.is_null() {
                return false;
            }
            let mut ov: OVERLAPPED = std::mem::zeroed();
            ov.hEvent = event;
            let mut written = 0u32;
            let ok = WriteFile(
                self.handle,
                data.as_ptr(),
                data.len() as u32,
                &mut written,
                &mut ov,
            );
            let res = if ok != 0 {
                true
            } else if GetLastError() == ERROR_IO_PENDING {
                if WaitForSingleObject(event, timeout_ms) == WAIT_OBJECT_0 {
                    GetOverlappedResult(self.handle, &ov, &mut written, 0) != 0
                } else {
                    CancelIo(self.handle);
                    false
                }
            } else {
                false
            };
            CloseHandle(event);
            res
        }
    }

    pub fn read_timeout(&self, buf: &mut [u8], timeout_ms: u32) -> Option<usize> {
        unsafe {
            let event = CreateEventW(null(), 1, 0, null());
            if event.is_null() {
                return None;
            }
            let mut ov: OVERLAPPED = std::mem::zeroed();
            ov.hEvent = event;
            let mut read = 0u32;
            let ok = ReadFile(
                self.handle,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut read,
                &mut ov,
            );
            let result = if ok != 0 {
                Some(read as usize)
            } else if GetLastError() == ERROR_IO_PENDING {
                if WaitForSingleObject(event, timeout_ms) == WAIT_OBJECT_0 {
                    if GetOverlappedResult(self.handle, &ov, &mut read, 0) != 0 {
                        Some(read as usize)
                    } else {
                        None
                    }
                } else {
                    CancelIo(self.handle);
                    None
                }
            } else {
                None
            };
            CloseHandle(event);
            result
        }
    }
}

impl Drop for HidHandle {
    fn drop(&mut self) {
        unsafe {
            if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
                CloseHandle(self.handle);
            }
        }
    }
}
