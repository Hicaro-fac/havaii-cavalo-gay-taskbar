use std::collections::HashMap;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Devices::Bluetooth::{
    BLUETOOTH_GATT_FLAG_FORCE_READ_FROM_DEVICE, BTH_LE_GATT_CHARACTERISTIC,
    BTH_LE_GATT_CHARACTERISTIC_VALUE, BluetoothGATTGetCharacteristicValue,
    BluetoothGATTGetCharacteristics,
};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_ALLCLASSES, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInfo, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceInterfaceDetailW, SetupDiGetDevicePropertyW,
};
use windows_sys::Win32::Devices::Properties::{
    DEVPKEY_Device_ContainerId, DEVPKEY_Device_FriendlyName, DEVPKEY_NAME, DEVPROP_TYPE_BOOLEAN,
    DEVPROP_TYPE_BYTE, DEVPROP_TYPE_GUID, DEVPROP_TYPE_STRING, DEVPROPKEY,
};
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::core::GUID;

use crate::config::to_wide;

/// Windows Bluetooth / Hands-Free / BLE Battery Property:
/// {104EA319-6EE2-4701-BD47-8DDBF425BBE5}, pid = 2
const DEVPKEY_DEVICE_BATTERY_LIFE_PERCENT: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID {
        data1: 0x104EA319,
        data2: 0x6EE2,
        data3: 0x4701,
        data4: [0xBD, 0x47, 0x8D, 0xDB, 0xF4, 0x25, 0xBB, 0xE5],
    },
    pid: 2,
};

/// Windows PnP IsConnected Property (crucial to distinguish active BLE devices from cached ones):
/// {83DA6326-97A6-4088-9453-A1923F573B29}, pid = 15
const DEVPKEY_DEVICE_IS_CONNECTED: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID {
        data1: 0x83DA6326,
        data2: 0x97A6,
        data3: 0x4088,
        data4: [0x94, 0x53, 0xA1, 0x92, 0x3F, 0x57, 0x3B, 0x29],
    },
    pid: 15,
};

/// Standard Bluetooth LE GATT Battery Service UUID: {0000180F-0000-1000-8000-00805F9B34FB}
const GUID_BLE_BATTERY_SERVICE: GUID = GUID {
    data1: 0x0000180F,
    data2: 0x0000,
    data3: 0x1000,
    data4: [0x80, 0x00, 0x00, 0x80, 0x5F, 0x9B, 0x34, 0xFB],
};

#[derive(Debug, Clone)]
pub struct BluetoothBatteryDevice {
    pub name: String,
    pub instance_id: String,
    pub battery_percent: u8,
    pub is_bluetooth: bool,
    pub inferred_kind: crate::devices::PeripheralKind,
}

#[derive(Debug, Clone)]
pub struct PnpSnapshot {
    pub battery_devices: Vec<BluetoothBatteryDevice>,
    pub present_instance_ids: Vec<String>,
}

fn guid_to_key(g: &GUID) -> [u8; 16] {
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&g.data1.to_le_bytes());
    out[4..6].copy_from_slice(&g.data2.to_le_bytes());
    out[6..8].copy_from_slice(&g.data3.to_le_bytes());
    out[8..16].copy_from_slice(&g.data4);
    out
}

unsafe fn get_dev_string_prop(
    dev_info: HDEVINFO,
    dev_data: &SP_DEVINFO_DATA,
    key: &DEVPROPKEY,
) -> Option<String> {
    let mut prop_type = 0u32;
    let mut req_size = 0u32;
    unsafe {
        SetupDiGetDevicePropertyW(
            dev_info,
            dev_data,
            key,
            &mut prop_type,
            null_mut(),
            0,
            &mut req_size,
            0,
        );
        if req_size < 2 || prop_type != DEVPROP_TYPE_STRING {
            return None;
        }
        let mut buf = vec![0u8; req_size as usize];
        if SetupDiGetDevicePropertyW(
            dev_info,
            dev_data,
            key,
            &mut prop_type,
            buf.as_mut_ptr(),
            req_size,
            null_mut(),
            0,
        ) == 0
        {
            return None;
        }
        let u16s: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let end = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
        let s = String::from_utf16_lossy(&u16s[..end]).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }
}

unsafe fn get_dev_guid_prop(
    dev_info: HDEVINFO,
    dev_data: &SP_DEVINFO_DATA,
    key: &DEVPROPKEY,
) -> Option<[u8; 16]> {
    let mut prop_type = 0u32;
    let mut guid: GUID = unsafe { std::mem::zeroed() };
    let mut req_size = 0u32;
    let ok = unsafe {
        SetupDiGetDevicePropertyW(
            dev_info,
            dev_data,
            key,
            &mut prop_type,
            &mut guid as *mut GUID as *mut u8,
            std::mem::size_of::<GUID>() as u32,
            &mut req_size,
            0,
        )
    };
    if ok != 0 && prop_type == DEVPROP_TYPE_GUID {
        let k = guid_to_key(&guid);
        if k.iter().any(|&b| b != 0) {
            return Some(k);
        }
    }
    None
}

unsafe fn get_dev_battery_byte(dev_info: HDEVINFO, dev_data: &SP_DEVINFO_DATA) -> Option<u8> {
    let mut prop_type = 0u32;
    let mut val = 0u8;
    let mut req_size = 0u32;
    let ok = unsafe {
        SetupDiGetDevicePropertyW(
            dev_info,
            dev_data,
            &DEVPKEY_DEVICE_BATTERY_LIFE_PERCENT,
            &mut prop_type,
            &mut val,
            1,
            &mut req_size,
            0,
        )
    };
    if ok != 0 && prop_type == DEVPROP_TYPE_BYTE && val <= 100 {
        Some(val)
    } else {
        None
    }
}

unsafe fn get_dev_is_connected(dev_info: HDEVINFO, dev_data: &SP_DEVINFO_DATA) -> Option<bool> {
    let mut prop_type = 0u32;
    let mut val = 0u8;
    let mut req_size = 0u32;
    let ok = unsafe {
        SetupDiGetDevicePropertyW(
            dev_info,
            dev_data,
            &DEVPKEY_DEVICE_IS_CONNECTED,
            &mut prop_type,
            &mut val,
            1,
            &mut req_size,
            0,
        )
    };
    if ok != 0 && prop_type == DEVPROP_TYPE_BOOLEAN {
        Some(val != 0)
    } else {
        None
    }
}

fn is_generic_bt_child_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.contains("hands-free")
        || l.contains("mãos livres")
        || l.contains("maos livres")
        || l.contains("battery service")
        || l.contains("serviço de bateria")
        || l.contains("servico de bateria")
        || l.contains("serviço de atributo")
        || l.contains("serviço de informações")
        || l.contains("perfil de acesso")
        || l.contains("dispositivo de entrada")
        || l.contains("dispositivo hid")
        || l.contains("hid-compliant")
        || l.contains("bluetooth device")
        || l.contains("enumerador")
        || l.contains("avrcp")
        || l.contains("generic attribute")
}

/// Reads live BLE Battery Level (characteristic 0x2A19) directly from all active
/// GATT Battery Service (0x180F) interfaces and returns a map of lowercase device path -> live %.
fn read_live_ble_gatt_batteries() -> Vec<(String, u8)> {
    let mut results = Vec::new();
    unsafe {
        let dev_info = SetupDiGetClassDevsW(
            &GUID_BLE_BATTERY_SERVICE,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if dev_info == -1 || dev_info == 0 {
            return results;
        }

        let mut idx = 0u32;
        loop {
            let mut iface_data: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            iface_data.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(
                dev_info,
                null(),
                &GUID_BLE_BATTERY_SERVICE,
                idx,
                &mut iface_data,
            ) == 0
            {
                break;
            }
            idx += 1;

            let mut req_size = 0u32;
            SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                null_mut(),
                0,
                &mut req_size,
                null_mut(),
            );
            if req_size == 0 {
                continue;
            }
            let mut detail_buf = vec![0u8; req_size as usize];
            let detail_ptr = detail_buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail_ptr).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                detail_ptr,
                req_size,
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
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                continue;
            }

            let mut char_count = 0u16;
            BluetoothGATTGetCharacteristics(handle, null(), 0, null_mut(), &mut char_count, 0);
            if char_count > 0 {
                let mut chars: Vec<BTH_LE_GATT_CHARACTERISTIC> =
                    vec![std::mem::zeroed(); char_count as usize];
                let mut actual = 0u16;
                let hr = BluetoothGATTGetCharacteristics(
                    handle,
                    null(),
                    char_count,
                    chars.as_mut_ptr(),
                    &mut actual,
                    0,
                );
                if hr == 0 {
                    for ch in chars.iter_mut().take(actual as usize) {
                        let is_battery_level = ch.CharacteristicUuid.IsShortUuid != 0
                            && ch.CharacteristicUuid.Value.ShortUuid == 0x2A19;
                        if !is_battery_level {
                            continue;
                        }
                        // Try live read from device first, then default/cache
                        for flags in [BLUETOOTH_GATT_FLAG_FORCE_READ_FROM_DEVICE, 0u32] {
                            let mut val_size = 0u16;
                            BluetoothGATTGetCharacteristicValue(
                                handle,
                                ch,
                                0,
                                null_mut(),
                                &mut val_size,
                                flags,
                            );
                            if val_size as usize >= std::mem::size_of::<BTH_LE_GATT_CHARACTERISTIC_VALUE>() {
                                let mut buf = vec![0u8; val_size as usize];
                                let val_ptr = buf.as_mut_ptr() as *mut BTH_LE_GATT_CHARACTERISTIC_VALUE;
                                let hr2 = BluetoothGATTGetCharacteristicValue(
                                    handle,
                                    ch,
                                    val_size as u32,
                                    val_ptr,
                                    &mut val_size,
                                    flags,
                                );
                                if hr2 == 0 && (*val_ptr).DataSize >= 1 {
                                    let pct = (*val_ptr).Data[0];
                                    if pct <= 100 {
                                        results.push((path.to_ascii_lowercase(), pct));
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }

            CloseHandle(handle);
        }

        SetupDiDestroyDeviceInfoList(dev_info);
    }
    results
}

/// Extracts a 12-hex-digit Bluetooth MAC token from a BTHLE / BTHLEDEVICE instance ID, if present.
fn extract_ble_mac(s: &str) -> Option<String> {
    let lower = s.to_ascii_lowercase();
    if let Some(pos) = lower.find("dev_") {
        let rest = &lower[pos + 4..];
        // Either "dev_<12hex>\" or "dev_vid&..._<12hex>\"
        let seg = rest.split(['\\', '#']).next().unwrap_or("");
        if let Some(tail) = seg.rsplit('_').next() {
            if tail.len() == 12 && tail.chars().all(|c| c.is_ascii_hexdigit()) {
                return Some(tail.to_string());
            }
        }
    }
    None
}

/// Scans all currently present PnP devices to extract:
/// 1. All active Bluetooth Classic (HFP) & Bluetooth LE (GATT 0x180F) battery readings,
///    correlating child nodes with their parent Bluetooth friendly name via ContainerId,
///    filtering out disconnected BLE cached nodes via `DEVPKEY_Device_IsConnected`, and
///    refreshing active BLE devices live via `BluetoothGATTGetCharacteristicValue`.
/// 2. Present USB/BTH instance IDs for quick device presence checks.
pub fn scan_pnp_snapshot() -> PnpSnapshot {
    let mut present_instance_ids = Vec::new();
    let mut container_best_name: HashMap<[u8; 16], String> = HashMap::new();
    let mut container_instance_ids: HashMap<[u8; 16], Vec<String>> = HashMap::new();
    let mut container_ble_connected: HashMap<[u8; 16], bool> = HashMap::new();
    let mut raw_batteries: Vec<(Option<[u8; 16]>, String, String, u8, bool, Option<bool>)> =
        Vec::new();

    unsafe {
        let dev_info = SetupDiGetClassDevsW(
            null(),
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_ALLCLASSES,
        );
        if dev_info == -1 || dev_info == 0 {
            return PnpSnapshot {
                battery_devices: Vec::new(),
                present_instance_ids,
            };
        }

        let mut idx = 0u32;
        loop {
            let mut dev_data: SP_DEVINFO_DATA = std::mem::zeroed();
            dev_data.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;
            if SetupDiEnumDeviceInfo(dev_info, idx, &mut dev_data) == 0 {
                break;
            }
            idx += 1;

            let mut id_buf = [0u16; 512];
            let mut id_len = 0u32;
            let instance_id = if SetupDiGetDeviceInstanceIdW(
                dev_info,
                &dev_data,
                id_buf.as_mut_ptr(),
                id_buf.len() as u32,
                &mut id_len,
            ) != 0
            {
                let end = id_buf.iter().position(|&c| c == 0).unwrap_or(id_len as usize);
                String::from_utf16_lossy(&id_buf[..end])
            } else {
                continue;
            };

            let upper_id = instance_id.to_ascii_uppercase();
            let relevant = upper_id.starts_with("BTH")
                || upper_id.starts_with("USB\\VID_")
                || upper_id.starts_with("HID\\VID_")
                || upper_id.starts_with("HID\\{00001812");
            if !relevant {
                continue;
            }

            present_instance_ids.push(instance_id.clone());

            let container = get_dev_guid_prop(dev_info, &dev_data, &DEVPKEY_Device_ContainerId);
            let name = get_dev_string_prop(dev_info, &dev_data, &DEVPKEY_Device_FriendlyName)
                .or_else(|| get_dev_string_prop(dev_info, &dev_data, &DEVPKEY_NAME))
                .unwrap_or_default();
            let is_connected = get_dev_is_connected(dev_info, &dev_data);

            if let Some(cid) = container {
                container_instance_ids
                    .entry(cid)
                    .or_default()
                    .push(instance_id.clone());

                if is_connected == Some(true) {
                    container_ble_connected.insert(cid, true);
                } else {
                    container_ble_connected.entry(cid).or_insert(false);
                }

                if !name.is_empty() {
                    let replace = match container_best_name.get(&cid) {
                        None => true,
                        Some(existing) => {
                            let existing_generic = is_generic_bt_child_name(existing);
                            let new_generic = is_generic_bt_child_name(&name);
                            (existing_generic && !new_generic)
                                || (upper_id.starts_with("BTHENUM\\DEV_")
                                    || upper_id.starts_with("BTHLE\\DEV_"))
                        }
                    };
                    if replace {
                        container_best_name.insert(cid, name.clone());
                    }
                }
            }

            if let Some(pct) = get_dev_battery_byte(dev_info, &dev_data) {
                let is_ble = upper_id.starts_with("BTHLE");
                raw_batteries.push((container, name, instance_id, pct, is_ble, is_connected));
            }
        }

        SetupDiDestroyDeviceInfoList(dev_info);
    }

    // Only poll live BLE GATT if we have at least one connected BLE battery candidate
    let has_connected_ble = raw_batteries.iter().any(|(cid, _, _, _, is_ble, node_conn)| {
        *is_ble
            && (*node_conn == Some(true)
                || cid
                    .and_then(|c| container_ble_connected.get(&c).copied())
                    .unwrap_or(false))
    });
    let live_ble = if has_connected_ble {
        read_live_ble_gatt_batteries()
    } else {
        Vec::new()
    };

    let mut seen_containers: HashMap<[u8; 16], BluetoothBatteryDevice> = HashMap::new();
    let mut ungrouped: Vec<BluetoothBatteryDevice> = Vec::new();

    for (cid_opt, node_name, inst_id, mut pct, is_ble, node_conn) in raw_batteries {
        // For BLE devices, skip stale cached battery values when the BLE link is disconnected
        // (e.g., when switching keyboard back from Bluetooth to 2.4GHz dongle).
        if is_ble {
            let active = node_conn == Some(true)
                || cid_opt
                    .and_then(|c| container_ble_connected.get(&c).copied())
                    .unwrap_or(false);
            if !active {
                continue;
            }
            // Refresh with live GATT 0x2A19 read if matched by BLE MAC
            if let Some(mac) = extract_ble_mac(&inst_id) {
                if let Some((_, live_pct)) = live_ble.iter().find(|(p, _)| p.contains(&mac)) {
                    pct = *live_pct;
                }
            }
        }

        let is_bt = inst_id.to_ascii_uppercase().starts_with("BTH");
        if let Some(cid) = cid_opt {
            let best_name = container_best_name
                .get(&cid)
                .cloned()
                .filter(|s| !s.is_empty())
                .unwrap_or(node_name);
            let all_ids = container_instance_ids
                .get(&cid)
                .map(|v| v.join(" | "))
                .unwrap_or(inst_id);
            let inferred_kind = infer_bt_peripheral_kind(&best_name, &all_ids);
            let entry = seen_containers.entry(cid).or_insert(BluetoothBatteryDevice {
                name: best_name,
                instance_id: all_ids,
                battery_percent: pct,
                is_bluetooth: is_bt,
                inferred_kind,
            });
            if entry.battery_percent == 0 && pct > 0 {
                entry.battery_percent = pct;
            }
        } else {
            let inferred_kind = infer_bt_peripheral_kind(&node_name, &inst_id);
            ungrouped.push(BluetoothBatteryDevice {
                name: node_name,
                instance_id: inst_id,
                battery_percent: pct,
                is_bluetooth: is_bt,
                inferred_kind,
            });
        }
    }

    let mut battery_devices: Vec<BluetoothBatteryDevice> = seen_containers.into_values().collect();
    battery_devices.extend(ungrouped);

    PnpSnapshot {
        battery_devices,
        present_instance_ids,
    }
}

/// Automatically classifies ANY Bluetooth device reporting battery on Windows
/// into Mouse, Keyboard, Headset, or Controller using PnP instance signatures & name heuristics.
pub fn infer_bt_peripheral_kind(name: &str, all_ids: &str) -> crate::devices::PeripheralKind {
    use crate::devices::PeripheralKind;
    let l = name.to_ascii_lowercase();
    let ids = all_ids.to_ascii_lowercase();

    // 1. Explicit controller / gamepad signals
    if ids.contains("00001124") && (l.contains("xbox") || l.contains("controller") || l.contains("gamepad") || l.contains("wireless controller") || l.contains("pro controller") || l.contains("joy-con") || l.contains("8bitdo") || l.contains("direwolf") || l.contains("flydigi") || l.contains("dualsense") || l.contains("dualshock"))
        || l.contains("xbox")
        || l.contains("controller")
        || l.contains("gamepad")
        || l.contains("dualsense")
        || l.contains("dualshock")
        || l.contains("joy-con")
        || l.contains("direwolf")
        || l.contains("flydigi")
        || l.contains("8bitdo")
        || l.contains("gamesir")
        || l.contains("gulikit")
        || ids.contains("vid&0002045e_pid&02e0")
        || ids.contains("vid&0002045e_pid&0b13")
        || ids.contains("vid&0002054c_pid&0ce6")
        || ids.contains("vid&0002054c_pid&09cc")
    {
        return PeripheralKind::Controller;
    }

    // 2. Explicit audio / headset signals (HFP 0x111E, A2DP 0x110B, AVRCP 0x110E, Hands-Free)
    if ids.contains("bthhfenum")
        || ids.contains("0000111e")
        || ids.contains("0000110b")
        || ids.contains("0000110e")
        || l.contains("headset")
        || l.contains("headphone")
        || l.contains("buds")
        || l.contains("airpod")
        || l.contains("earbud")
        || l.contains("fone")
        || l.contains("audio")
        || l.contains("h510")
        || l.contains("zeus")
        || l.contains("arctis")
        || l.contains("cloud ")
        || l.contains("barracuda")
        || l.contains("blackshark")
        || l.contains("kraken")
        || l.contains("virtuoso")
        || l.contains("jbl")
        || l.contains("wh-1000")
        || l.contains("wf-1000")
        || l.contains("qcy")
        || l.contains("haylou")
        || l.contains("redmi buds")
        || l.contains("galaxy buds")
        || l.contains("baseus")
        || l.contains("anker")
        || l.contains("g435")
        || l.contains("g735")
        || l.contains("inzone")
        || l.contains("pulse")
        || l.contains("edifier")
        || l.contains("soundcore")
        || l.contains("bose")
        || l.contains("jabra")
        || l.contains("sennheiser")
        || l.contains("epos")
        || l.contains("astro")
        || l.contains("maxwell")
        || l.contains("beats")
        || l.contains("marshall")
        || l.contains("kuba")
        || l.contains("havit")
        || l.contains("fifine")
    {
        return PeripheralKind::Headset;
    }

    // 3. Keyboard signals
    if l.contains("keyboard")
        || l.contains("teclado")
        || l.contains("kb")
        || l.contains("k652")
        || l.contains("azure")
        || l.contains("keychron")
        || l.contains("mx keys")
        || l.contains("g915")
        || l.contains("aula")
        || l.contains("ajazz")
        || l.contains("nuphy")
        || l.contains("lofree")
        || l.contains("akko")
        || l.contains("epomaker")
        || l.contains("blackwidow")
        || l.contains("deathstalker")
        || l.contains("royal kludge")
        || l.contains("rk61")
        || l.contains("rk68")
        || l.contains("rk84")
        || l.contains("rk98")
        || l.contains("anne pro")
        || l.contains("magic keyboard")
        || ids.contains("vid&02000e_pid&3412")
    {
        return PeripheralKind::Keyboard;
    }

    // 4. Mouse signals (default fallback for HID mice)
    if l.contains("mouse")
        || l.contains("mx master")
        || l.contains("mx anywhere")
        || l.contains("mx vertical")
        || l.contains("mx ergo")
        || l.contains("superlight")
        || l.contains("viper")
        || l.contains("deathadder")
        || l.contains("basilisk")
        || l.contains("orochi")
        || l.contains("attack shark")
        || l.contains("r5 ultra")
        || l.contains("lamzu")
        || l.contains("pulsar")
        || l.contains("vxe")
        || l.contains("darmoshark")
        || l.contains("rapoo")
        || l.contains("aerox")
        || l.contains("rival")
        || l.contains("trackball")
        || l.contains("trackpad")
        || l.contains("magic mouse")
        || l.contains("pebble")
        || l.contains("lift")
        || l.contains("g305")
        || l.contains("g502")
        || l.contains("g604")
        || l.contains("m720")
        || l.contains("m650")
    {
        return PeripheralKind::Mouse;
    }

    // Fallback: if it's BLE HID (0x1812) without audio profiles, default to Mouse
    PeripheralKind::Mouse
}

#[allow(dead_code)]
pub fn find_bt_battery_by_keywords<'a>(
    snapshot: &'a PnpSnapshot,
    keywords: &[String],
    exclude_keywords: &[&str],
) -> Option<&'a BluetoothBatteryDevice> {
    for dev in &snapshot.battery_devices {
        let haystack = format!("{} {}", dev.name, dev.instance_id).to_ascii_lowercase();
        if exclude_keywords
            .iter()
            .any(|ex| !ex.is_empty() && haystack.contains(&ex.to_ascii_lowercase()))
        {
            continue;
        }
        if keywords
            .iter()
            .any(|kw| !kw.is_empty() && haystack.contains(&kw.to_ascii_lowercase()))
        {
            return Some(dev);
        }
    }
    None
}
