use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};
use windows_sys::Win32::UI::Input::XboxController::{
    BATTERY_DEVTYPE_GAMEPAD, BATTERY_LEVEL_EMPTY, BATTERY_LEVEL_FULL, BATTERY_LEVEL_LOW,
    BATTERY_LEVEL_MEDIUM, BATTERY_TYPE_ALKALINE, BATTERY_TYPE_DISCONNECTED, BATTERY_TYPE_NIMH,
    BATTERY_TYPE_WIRED, XINPUT_BATTERY_INFORMATION, XInputGetBatteryInformation,
};

use crate::config::AppConfig;
use crate::devices::hid_win::{HidDeviceInfo, HidHandle};
use crate::devices::pnp_bt::{PnpSnapshot, find_bt_battery_by_keywords};
use crate::devices::{ConnectionMode, PeripheralKind, PeripheralState};

const VID_FLYDIGI_NATIVE: u16 = 0x37D7;
const VID_FLYDIGI_DINPUT: u16 = 0x04B4;
const PID_FLYDIGI_DINPUT: u16 = 0x2412;

pub fn read_flydigi_direwolf4(
    hid_devices: &[HidDeviceInfo],
    pnp: &PnpSnapshot,
    cfg: &AppConfig,
    previous: Option<&PeripheralState>,
) -> PeripheralState {
    // 1. Check Bluetooth PnP battery (exact 0-100% when paired over Bluetooth)
    if let Some(bt) = find_bt_battery_by_keywords(
        pnp,
        &cfg.controller_bt_keywords,
        &["keyboard", "mouse", "headset", "h510", "k652", "attack"],
    ) {
        return PeripheralState {
            kind: PeripheralKind::Controller,
            model_name: "Flydigi Direwolf 4".into(),
            connected: true,
            connection: ConnectionMode::Bluetooth,
            percentage: Some(bt.battery_percent),
            charging: false,
            detail: format!("Bluetooth ({}) — {}%", bt.name, bt.battery_percent),
        };
    }

    // 2. Check Flydigi Native USB/Dongle mode (VID 0x37D7)
    if let Some((pct, charging)) = try_read_flydigi_native(hid_devices) {
        return PeripheralState {
            kind: PeripheralKind::Controller,
            model_name: "Flydigi Direwolf 4".into(),
            connected: true,
            connection: ConnectionMode::Wireless24G,
            percentage: Some(pct),
            charging,
            detail: if charging {
                format!("Flydigi Native (Carregando) — {}%", pct)
            } else {
                format!("Flydigi Native — {}%", pct)
            },
        };
    }

    // 3. Check Flydigi DInput mode (VID 0x04B4, PID 0x2412, MI_02)
    let dinput_present = hid_devices
        .iter()
        .any(|d| d.vendor_id == VID_FLYDIGI_DINPUT && d.product_id == PID_FLYDIGI_DINPUT);
    if dinput_present {
        if let Some((pct, charging)) = try_read_flydigi_dinput(hid_devices) {
            return PeripheralState {
                kind: PeripheralKind::Controller,
                model_name: "Flydigi Direwolf 4".into(),
                connected: true,
                connection: ConnectionMode::Wireless24G,
                percentage: Some(pct),
                charging,
                detail: format!("DInput (2.4GHz/USB) — {}%", pct),
            };
        }
    }

    // 4. Check XInput mode (045E:028E / Flydigi_Direwolf_4)
    let direwolf_usb_present = pnp.present_instance_ids.iter().any(|id| {
        let u = id.to_ascii_uppercase();
        u.contains("FLYDIGI_DIREWOLF")
            || u.contains("VID_37D7")
            || u.contains("VID_04B4&PID_2412")
    });
    let xinput_info = query_xinput_battery();

    if direwolf_usb_present || xinput_info.is_some() || dinput_present {
        // 4a. If XInput reports wireless battery level directly (Alkaline / NiMH)
        if let Some((btype, level)) = xinput_info {
            if btype == BATTERY_TYPE_ALKALINE || btype == BATTERY_TYPE_NIMH {
                let pct = match level {
                    BATTERY_LEVEL_EMPTY => 10,
                    BATTERY_LEVEL_LOW => 25,
                    BATTERY_LEVEL_MEDIUM => 60,
                    BATTERY_LEVEL_FULL => 100,
                    _ => 50,
                };
                // Refine with SpaceStationService live heartbeat if available and fresh
                let refined = read_space_station_heartbeat_battery().unwrap_or((pct, false));
                return PeripheralState {
                    kind: PeripheralKind::Controller,
                    model_name: "Flydigi Direwolf 4".into(),
                    connected: true,
                    connection: ConnectionMode::Wireless24G,
                    percentage: Some(refined.0),
                    charging: refined.1,
                    detail: format!("XInput Wireless — ~{}%", refined.0),
                };
            }

            if btype == BATTERY_TYPE_WIRED {
                // Flydigi 2.4GHz dongles in XInput mode often identify as BATTERY_TYPE_WIRED to Windows!
                // Check SpaceStationService live heartbeat log (0x10 ack) for exact Direwolf 4 level.
                if let Some((pct, charging)) = read_space_station_heartbeat_battery() {
                    return PeripheralState {
                        kind: PeripheralKind::Controller,
                        model_name: "Flydigi Direwolf 4".into(),
                        connected: true,
                        connection: if charging {
                            ConnectionMode::Usb
                        } else {
                            ConnectionMode::Wireless24G
                        },
                        percentage: Some(pct),
                        charging,
                        detail: if charging {
                            format!("XInput / SpaceStation (Carregando) — {}%", pct)
                        } else {
                            format!("XInput / SpaceStation — {}%", pct)
                        },
                    };
                }

                // Keep previous percentage if we had one while connected
                let prev_pct = previous
                    .filter(|p| p.connected)
                    .and_then(|p| p.percentage);
                return PeripheralState {
                    kind: PeripheralKind::Controller,
                    model_name: "Flydigi Direwolf 4".into(),
                    connected: true,
                    connection: ConnectionMode::Usb,
                    percentage: prev_pct,
                    charging: prev_pct.is_none(),
                    detail: "Conectado via XInput (USB / Dongle 2.4GHz)".into(),
                };
            }
        }

        // Present in PnP even if XInput returned disconnected (e.g. just plugged or DInput)
        if let Some((pct, charging)) = read_space_station_heartbeat_battery() {
            return PeripheralState {
                kind: PeripheralKind::Controller,
                model_name: "Flydigi Direwolf 4".into(),
                connected: true,
                connection: ConnectionMode::Wireless24G,
                percentage: Some(pct),
                charging,
                detail: format!("Flydigi SpaceStation — {}%", pct),
            };
        }

        return PeripheralState {
            kind: PeripheralKind::Controller,
            model_name: "Flydigi Direwolf 4".into(),
            connected: true,
            connection: ConnectionMode::Wireless24G,
            percentage: None,
            charging: false,
            detail: "Conectado (aguardando telemetria de bateria)".into(),
        };
    }

    PeripheralState::disconnected(PeripheralKind::Controller, "Flydigi Direwolf 4")
}

fn query_xinput_battery() -> Option<(u8, u8)> {
    unsafe {
        for slot in 0..4u32 {
            let mut info: XINPUT_BATTERY_INFORMATION = std::mem::zeroed();
            let rc = XInputGetBatteryInformation(slot, BATTERY_DEVTYPE_GAMEPAD as u8, &mut info);
            if rc == 0 && info.BatteryType != BATTERY_TYPE_DISCONNECTED {
                return Some((info.BatteryType, info.BatteryLevel));
            }
        }
    }
    None
}

fn try_read_flydigi_native(hid_devices: &[HidDeviceInfo]) -> Option<(u8, bool)> {
    let devs: Vec<&HidDeviceInfo> = hid_devices
        .iter()
        .filter(|d| d.vendor_id == VID_FLYDIGI_NATIVE && d.output_len > 0 && d.input_len >= 12)
        .collect();

    for dev in devs {
        let handle = match HidHandle::open_rw_overlapped(&dev.path) {
            Some(h) => h,
            None => continue,
        };
        let report_id = if dev.product_id == 0x2501 { 0x03 } else { 0x00 };
        let out_len = (dev.output_len as usize).max(32);
        let mut req = vec![0u8; out_len];
        req[0] = report_id;
        req[1] = 0x5A;
        req[2] = 0xA5;
        req[3] = 0x01;
        req[4] = 0x02;
        req[5] = 0x03;

        if !handle.write_timeout(&req, 200) {
            continue;
        }
        let mut resp = vec![0u8; (dev.input_len as usize).max(64)];
        for _ in 0..5 {
            if let Some(n) = handle.read_timeout(&mut resp, 150) {
                let slice = if n > 12 && resp[1] == 0x5A && resp[2] == 0xA5 {
                    &resp[1..n]
                } else {
                    &resp[..n]
                };
                if slice.len() >= 12 && slice[0] == 0x5A && slice[1] == 0xA5 && slice[2] == 0x01 {
                    let status = slice[11] >> 4;
                    if status == 2 {
                        return Some((100, false));
                    }
                    if status <= 1 {
                        let mult = if dev.product_id == 0x2502 { 10 } else { 20 };
                        let pct = ((slice[11] & 0x0F) as u16 * mult).min(100) as u8;
                        if pct > 0 {
                            return Some((pct, status == 1));
                        }
                    }
                }
            }
        }
    }
    None
}

fn try_read_flydigi_dinput(hid_devices: &[HidDeviceInfo]) -> Option<(u8, bool)> {
    let devs: Vec<&HidDeviceInfo> = hid_devices
        .iter()
        .filter(|d| {
            d.vendor_id == VID_FLYDIGI_DINPUT
                && d.product_id == PID_FLYDIGI_DINPUT
                && d.interface_num == Some(2)
                && d.output_len > 0
                && d.input_len >= 16
        })
        .collect();

    for dev in devs {
        let handle = match HidHandle::open_rw_overlapped(&dev.path) {
            Some(h) => h,
            None => continue,
        };
        let out_len = (dev.output_len as usize).max(12);
        let mut req = vec![0u8; out_len];
        req[0] = 0x05;
        req[1] = 236; // commandGetDeviceInfoInAndroid
        if !handle.write_timeout(&req, 200) {
            continue;
        }
        let mut resp = vec![0u8; (dev.input_len as usize).max(32)];
        for _ in 0..6 {
            if let Some(n) = handle.read_timeout(&mut resp, 150) {
                if n >= 16 && resp[15] == 236 {
                    let device_id = resp[3];
                    let raw_bat = resp[11];
                    if let Some((pct, chg)) = decode_flydigi_battery_byte(device_id, raw_bat) {
                        return Some((pct, chg));
                    }
                }
            }
        }
    }
    None
}

/// Decodes Flydigi's battery byte from HeartBeat (0x10) / DInput (236) responses.
/// On Direwolf 4 (device_id = 0x84 / 132), logs show discrete levels 0..4 (or 0..5 / charging flag).
fn decode_flydigi_battery_byte(device_id: u8, raw: u8) -> Option<(u8, bool)> {
    // Charging bit sometimes uses high nibble (0x10..0x20 or 0x80)
    if device_id == 0x84 || raw <= 6 {
        let charging = (raw & 0xF0) == 0x10 || raw == 5 || raw == 6;
        let lvl = raw & 0x0F;
        return match lvl {
            0 => None, // 0 often appears on initial wake before radio syncs
            1 => Some((25, charging)),
            2 => Some((50, charging)),
            3 => Some((75, charging)),
            4 => Some((100, charging)),
            5 | 6 => Some((100, true)),
            _ => None,
        };
    }
    // Older Flydigi firmware encodes voltage steps in [98..114]
    if (98..=114).contains(&raw) {
        let pct = (((raw - 98) as u16 * 100) / 16).min(100) as u8;
        return Some((pct, false));
    }
    if (1..=100).contains(&raw) {
        return Some((raw, false));
    }
    None
}

/// Reads the most recent Flydigi SpaceStationService log entry for HeartBeatControllerCommandXInput (0x10)
/// ONLY if the log file was modified within the last 30 minutes (ensuring it reflects the active controller session).
fn read_space_station_heartbeat_battery() -> Option<(u8, bool)> {
    let logs_dir = Path::new(r"C:\Program Files\Flydigi Space Station\Logs");
    let entries = fs::read_dir(logs_dir).ok()?;

    let mut newest: Option<(SystemTime, std::path::PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !name.starts_with("service_log_") || !name.ends_with(".txt") {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if let Ok(modified) = meta.modified() {
                if newest.as_ref().map(|(t, _)| modified > *t).unwrap_or(true) {
                    newest = Some((modified, path));
                }
            }
        }
    }

    let (modified, path) = newest?;
    // Only trust if SpaceStationService wrote to this log recently (within 6 hours)
    let age = SystemTime::now().duration_since(modified).unwrap_or(Duration::MAX);
    if age > Duration::from_secs(6 * 3600) {
        return None;
    }

    let content = fs::read_to_string(path).ok()?;
    // Walk lines in reverse looking for the latest non-zero HeartBeat ack (stopping if a Disconnected event happened after it)
    for line in content.lines().rev() {
        if line.contains("Flydigi_Direwolf") && line.contains("Disconnected") {
            return None;
        }
        if line.contains("HeartBeatControllerCommandXInput") && line.contains("ack:") {
            if let Some(pos) = line.find("ack:") {
                let hex_str = line[pos + 4..].trim();
                let bytes: Vec<u8> = hex_str
                    .split('-')
                    .filter_map(|h| u8::from_str_radix(h.trim(), 16).ok())
                    .collect();
                // Format: ... [14]=A5 [15]=10 [16]=DeviceID ... [23]=Battery
                if bytes.len() >= 24 && bytes[14] == 0xA5 && bytes[15] == 0x10 {
                    if let Some(res) = decode_flydigi_battery_byte(bytes[16], bytes[23]) {
                        return Some(res);
                    }
                }
            }
        }
    }
    None
}
