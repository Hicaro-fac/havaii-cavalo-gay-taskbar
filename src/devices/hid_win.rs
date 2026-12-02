use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDD_ATTRIBUTES, HIDP_CAPS, HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetFeature,
    HidD_GetHidGuid, HidD_GetInputReport, HidD_GetManufacturerString, HidD_GetPreparsedData,
    HidD_GetProductString, HidD_GetSerialNumberString, HidD_SetFeature, HidD_SetOutputReport,
    HidP_GetCaps,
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
    pub serial: String,
    pub interface_num: Option<i32>,
}

/// Groups all HID collections belonging to the same physical USB/Bluetooth peripheral.
#[derive(Debug, Clone)]
pub struct LogicalHidDevice {
    pub id: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub manufacturer: String,
    pub product: String,
    #[allow(dead_code)]
    pub serial: String,
    pub channels: Vec<HidDeviceInfo>,
}

impl LogicalHidDevice {
    pub fn vid_pid(&self) -> (u16, u16) {
        (self.vendor_id, self.product_id)
    }

    pub fn display_name(&self, fallback: &str) -> String {
        let p = self.product.trim();
        let m = self.manufacturer.trim();
        if !p.is_empty()
            && !p.eq_ignore_ascii_case("2.4G Wireless Receiver")
            && !p.eq_ignore_ascii_case("USB Receiver")
            && !p.eq_ignore_ascii_case("Gaming Mouse")
            && !p.eq_ignore_ascii_case("Gaming Keyboard")
        {
            if !m.is_empty()
                && !p.to_ascii_lowercase().contains(&m.to_ascii_lowercase())
                && !m.eq_ignore_ascii_case("Compx")
                && !m.eq_ignore_ascii_case("BY Tech")
                && !m.eq_ignore_ascii_case("XiiSound Technology Corporation")
            {
                return format!("{} {}", m, p);
            }
            return p.to_string();
        }
        fallback.to_string()
    }

    pub fn find_channel(&self, usage_page: u16, usage: Option<u16>) -> Option<&HidDeviceInfo> {
        self.channels
            .iter()
            .find(|c| c.usage_page == usage_page && usage.map(|u| c.usage == u).unwrap_or(true))
    }

    pub fn find_channel_iface(
        &self,
        usage_page: Option<u16>,
        usage: Option<u16>,
        iface: Option<i32>,
    ) -> Option<&HidDeviceInfo> {
        self.channels.iter().find(|c| {
            usage_page.map(|p| c.usage_page == p).unwrap_or(true)
                && usage.map(|u| c.usage == u).unwrap_or(true)
                && iface.map(|i| c.interface_num == Some(i)).unwrap_or(true)
        })
    }

    pub fn has_collection(&self, usage_page: u16, usage: u16) -> bool {
        self.channels
            .iter()
            .any(|c| c.usage_page == usage_page && c.usage == usage)
    }

    pub fn vendor_channels(&self) -> Vec<&HidDeviceInfo> {
        self.channels
            .iter()
            .filter(|c| c.usage_page >= 0xFF00 || (c.usage_page != 0x01 && c.usage_page != 0x0C))
            .collect()
    }
}

fn parse_interface_num(path: &str) -> Option<i32> {
    let lower = path.to_ascii_lowercase();
    for tag in ["mi_", "ig_"] {
        if let Some(pos) = lower.find(tag) {
            let slice = &lower[pos + 3..];
            let hex: String = slice.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
            if let Ok(v) = i32::from_str_radix(&hex, 16) {
                return Some(v);
            }
        }
    }
    None
}

fn utf16_buf_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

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
            let mut s_buf = [0u16; 128];
            let manufacturer =
                if HidD_GetManufacturerString(handle, m_buf.as_mut_ptr() as *mut c_void, 256) != 0 {
                    utf16_buf_to_string(&m_buf)
                } else {
                    String::new()
                };
            let product =
                if HidD_GetProductString(handle, p_buf.as_mut_ptr() as *mut c_void, 256) != 0 {
                    utf16_buf_to_string(&p_buf)
                } else {
                    String::new()
                };
            let serial =
                if HidD_GetSerialNumberString(handle, s_buf.as_mut_ptr() as *mut c_void, 256) != 0 {
                    utf16_buf_to_string(&s_buf)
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
                serial,
            });
        }

        SetupDiDestroyDeviceInfoList(dev_info);
    }
    results
}

/// Groups flat Win32 HID interfaces into logical physical devices by (VID, PID, serial/product).
pub fn group_logical_devices(raw: &[HidDeviceInfo]) -> Vec<LogicalHidDevice> {
    let mut map: HashMap<String, LogicalHidDevice> = HashMap::new();
    let mut order: Vec<String> = Vec::new();

    for ch in raw {
        // Distinguish wired vs wireless devices that share VID:PID (e.g., H510-PRO USB vs Wireless)
        let disambig = if !ch.serial.is_empty() {
            ch.serial.to_ascii_lowercase()
        } else if !ch.product.is_empty() {
            ch.product.to_ascii_lowercase()
        } else {
            String::new()
        };
        let key = format!("{:04x}:{:04x}:{}", ch.vendor_id, ch.product_id, disambig);

        if let Some(dev) = map.get_mut(&key) {
            if dev.manufacturer.is_empty() && !ch.manufacturer.is_empty() {
                dev.manufacturer = ch.manufacturer.clone();
            }
            if dev.product.is_empty() && !ch.product.is_empty() {
                dev.product = ch.product.clone();
            }
            dev.channels.push(ch.clone());
        } else {
            order.push(key.clone());
            map.insert(
                key.clone(),
                LogicalHidDevice {
                    id: key,
                    vendor_id: ch.vendor_id,
                    product_id: ch.product_id,
                    manufacturer: ch.manufacturer.clone(),
                    product: ch.product.clone(),
                    serial: ch.serial.clone(),
                    channels: vec![ch.clone()],
                },
            );
        }
    }

    order.into_iter().filter_map(|k| map.remove(&k)).collect()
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

    pub fn open_read_overlapped(path: &str) -> Option<Self> {
        let wide = to_wide(path);
        unsafe {
            let h = CreateFileW(
                wide.as_ptr(),
                GENERIC_READ,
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

    pub fn set_output_report(&self, data: &[u8]) -> bool {
        unsafe {
            HidD_SetOutputReport(self.handle, data.as_ptr() as *const c_void, data.len() as u32) != 0
        }
    }

    pub fn get_input_report(&self, buf: &mut [u8]) -> bool {
        unsafe {
            HidD_GetInputReport(self.handle, buf.as_mut_ptr() as *mut c_void, buf.len() as u32) != 0
        }
    }

    pub fn write_padded(&self, data: &[u8], output_len: usize, timeout_ms: u32) -> bool {
        let len = if output_len > 0 { output_len } else { data.len() };
        if len == 0 {
            return false;
        }
        let mut buf = vec![0u8; len];
        let n = data.len().min(len);
        buf[..n].copy_from_slice(&data[..n]);
        self.write_timeout(&buf, timeout_ms)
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

    /// Drains any stale queued input reports without blocking.
    pub fn drain_input(&self, in_len: usize) {
        let len = in_len.max(64);
        let mut buf = vec![0u8; len];
        for _ in 0..8 {
            if self.read_timeout(&mut buf, 1).is_none() {
                break;
            }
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

/// Normalizes a raw Win32 ReadFile HID buffer to match hidapi's convention:
/// when the collection uses unnumbered reports (report ID 0), Win32 prepends a `0x00` byte,
/// whereas hidapi strips it. This helper passes BOTH views or strips leading 0x00 cleanly.
pub fn hidapi_slice(raw: &[u8], strip_zero_rid: bool) -> &[u8] {
    if strip_zero_rid && raw.len() > 1 && raw[0] == 0x00 {
        &raw[1..]
    } else {
        raw
    }
}

/// Performs a standard HID output-request -> input-reply exchange with safe timeout.
pub fn hid_exchange<T, F>(
    ch: &HidDeviceInfo,
    request: &[u8],
    timeout_ms: u64,
    mut parse: F,
) -> Option<T>
where
    F: FnMut(&[u8]) -> Option<T>,
{
    let handle = HidHandle::open_rw_overlapped(&ch.path)?;
    let in_len = (ch.input_len as usize).max(64);
    let out_len = (ch.output_len as usize).max(request.len());
    handle.drain_input(in_len);

    if !handle.write_padded(request, out_len, 250) {
        // Fallback to HidD_SetOutputReport if WriteFile refused
        let mut out = vec![0u8; out_len];
        let n = request.len().min(out_len);
        out[..n].copy_from_slice(&request[..n]);
        if !handle.set_output_report(&out) {
            return None;
        }
    }

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut buf = vec![0u8; in_len];
    let strip_zero = request.first().copied() == Some(0x00);

    while Instant::now() < deadline {
        let rem = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(80) as u32;
        if let Some(n) = handle.read_timeout(&mut buf, rem.max(10)) {
            if n == 0 {
                continue;
            }
            let raw = &buf[..n];
            if let Some(res) = parse(hidapi_slice(raw, strip_zero)) {
                return Some(res);
            }
            if strip_zero {
                if let Some(res) = parse(raw) {
                    return Some(res);
                }
            }
        }
    }
    None
}

/// Performs a feature-report set (optional) + get exchange with retries.
pub fn hid_feature_exchange<T, F>(
    ch: &HidDeviceInfo,
    request: Option<&[u8]>,
    report_id: u8,
    report_len: usize,
    wait_ms: u64,
    tries: usize,
    mut parse: F,
) -> Option<T>
where
    F: FnMut(&[u8]) -> Option<T>,
{
    let handle = HidHandle::open_feature(&ch.path)?;
    let feat_len = (ch.feature_len as usize).max(report_len).max(2);

    if let Some(req) = request {
        let mut out = vec![0u8; feat_len];
        let n = req.len().min(feat_len);
        out[..n].copy_from_slice(&req[..n]);
        if !handle.set_feature(&out) {
            return None;
        }
    }

    for i in 0..tries.max(1) {
        if wait_ms > 0 {
            thread::sleep(Duration::from_millis(if i == 0 { wait_ms } else { wait_ms.max(25) }));
        }
        let mut resp = vec![0u8; feat_len];
        resp[0] = report_id;
        if handle.get_feature(&mut resp) {
            if let Some(res) = parse(&resp) {
                return Some(res);
            }
        }
    }
    None
}
