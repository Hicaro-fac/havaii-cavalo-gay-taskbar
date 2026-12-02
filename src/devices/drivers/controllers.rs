use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant, SystemTime};
use windows_sys::Win32::UI::Input::XboxController::{
    BATTERY_DEVTYPE_GAMEPAD, BATTERY_LEVEL_EMPTY, BATTERY_LEVEL_FULL, BATTERY_LEVEL_LOW,
    BATTERY_LEVEL_MEDIUM, BATTERY_TYPE_ALKALINE, BATTERY_TYPE_DISCONNECTED, BATTERY_TYPE_NIMH,
    BATTERY_TYPE_WIRED, XINPUT_BATTERY_INFORMATION, XInputGetBatteryInformation,
};

use crate::devices::drivers::DriverReading;
use crate::devices::hid_win::{HidDeviceInfo, HidHandle, LogicalHidDevice, hid_exchange, hidapi_slice};
use crate::devices::pnp_bt::PnpSnapshot;
use crate::devices::{ConnectionMode, PeripheralKind, PeripheralState};

static NINTENDO_SEQ: AtomicU8 = AtomicU8::new(0);
static SHIELD_SEQ: AtomicU8 = AtomicU8::new(0);

pub fn try_poll_hid(dev: &LogicalHidDevice) -> Option<DriverReading> {
    // 1. Sony PlayStation DualSense / DualSense Edge / DualShock 4
    if dev.vendor_id == 0x054C
        && matches!(dev.product_id, 0x0CE6 | 0x0DF2 | 0x05C4 | 0x09CC | 0x0BA0)
    {
        if let Some(ch) = dev.find_channel(0x01, Some(0x05)) {
            return Some(poll_playstation(dev, ch));
        }
    }

    // 2. Nintendo Switch Pro Controller & Joy-Con (L)/(R)
    if dev.vendor_id == 0x057E && matches!(dev.product_id, 0x2009 | 0x2006 | 0x2007) {
        if let Some(ch) = dev
            .find_channel(0x01, Some(0x05))
            .or_else(|| dev.find_channel(0x01, Some(0x04)))
        {
            return Some(poll_nintendo(dev, ch));
        }
    }

    // 3. Flydigi Native (37D7:2401/2501/2502 or any 37D7 with output+input)
    if dev.vendor_id == 0x37D7 {
        if let Some(ch) = dev
            .find_channel(0xFFA0, Some(0x01))
            .or_else(|| dev.channels.iter().find(|c| c.output_len > 0 && c.input_len >= 12))
        {
            return Some(poll_flydigi_native(dev, ch));
        }
    }

    // 4. Flydigi DInput (04B4:2412 MI_02)
    if dev.vendor_id == 0x04B4 && dev.product_id == 0x2412 {
        if let Some(ch) = dev
            .channels
            .iter()
            .find(|c| c.interface_num == Some(2) && c.output_len > 0 && c.input_len >= 16)
        {
            return Some(poll_flydigi_dinput(dev, ch));
        }
    }

    // 5. 8BitDo Ultimate 2 Wireless/BT/Dongle & Ultimate 3
    if dev.vendor_id == 0x2DC8
        && matches!(dev.product_id, 0x6012 | 0x6011 | 0x202F | 0x310B)
    {
        if let Some(r) = poll_8bitdo(dev) {
            return Some(r);
        }
    }

    // 6. Steam Controller (2015 receiver 28DE:1142 & 2026 Triton 28DE:1302..1305)
    if dev.vendor_id == 0x28DE && (dev.product_id == 0x1142 || (0x1302..=0x1305).contains(&dev.product_id)) {
        if let Some(r) = poll_steam_controller(dev) {
            return Some(r);
        }
    }

    // 7. NVIDIA SHIELD Controller (0955:7210/7214)
    if dev.vendor_id == 0x0955 && matches!(dev.product_id, 0x7210 | 0x7214) {
        if let Some(ch) = dev
            .find_channel(0x01, Some(0x05))
            .or_else(|| dev.find_channel(0x01, Some(0x04)))
            .or_else(|| dev.channels.first())
        {
            return Some(poll_shield(dev, ch));
        }
    }

    // 8. Amazon Luna Bluetooth (0171:0419)
    if dev.vendor_id == 0x0171 && dev.product_id == 0x0419 {
        if let Some(ch) = dev
            .find_channel(0x01, Some(0x05))
            .or_else(|| dev.find_channel(0x01, Some(0x04)))
        {
            return Some(poll_luna(dev, ch));
        }
    }

    // 9. SInput controllers (Hand Held Legend ProGCC etc.)
    if matches!(
        dev.vid_pid(),
        (0x2E8A, 0x10C6)
            | (0x2E8A, 0x10DF)
            | (0x2E8A, 0x10DD)
            | (0x2E8A, 0x10E0)
            | (0x2E8A, 0x10E5)
            | (0x38D2, 0x1014)
    ) {
        if let Some(ch) = dev
            .find_channel(0x01, Some(0x05))
            .or_else(|| dev.find_channel(0x01, Some(0x04)))
        {
            return Some(poll_sinput(dev, ch));
        }
    }

    None
}

fn poll_playstation(dev: &LogicalHidDevice, ch: &HidDeviceInfo) -> DriverReading {
    let is_ds = matches!(dev.product_id, 0x0CE6 | 0x0DF2);
    let is_adapter = dev.product_id == 0x0BA0;
    let is_bt = ch.path.to_ascii_lowercase().contains("00001124-0000-1000-8000-00805f9b34fb");
    let default_name = match dev.product_id {
        0x0DF2 => "DualSense Edge",
        0x0CE6 => "PlayStation DualSense",
        _ => "PlayStation DualShock 4",
    };
    let model = dev.display_name(default_name);

    let level_fn = |units: u8| -> u8 { ((units as u16) * 10 + 5).min(100) as u8 };

    let handle = match HidHandle::open_read_overlapped(&ch.path)
        .or_else(|| HidHandle::open_rw_overlapped(&ch.path))
    {
        Some(h) => h,
        None => {
            return DriverReading {
                id: dev.id.clone(),
                kind: PeripheralKind::Controller,
                model_name: model,
                connection: if is_bt { ConnectionMode::Bluetooth } else { ConnectionMode::Usb },
                percentage: None,
                charging: false,
                asleep_or_off: true,
                detail: "Controle sem resposta".into(),
                driver_name: "playstation",
            };
        }
    };

    let in_len = (ch.input_len as usize).max(78);
    handle.drain_input(in_len);
    let mut buf = vec![0u8; in_len];
    let deadline = Instant::now() + Duration::from_millis(900);
    let mut asked_full = false;

    while Instant::now() < deadline {
        let n = match handle.read_timeout(&mut buf, 90) {
            Some(n) if n > 0 => n,
            _ => continue,
        };
        let f = &buf[..n];
        if is_ds {
            let expected_rid = if is_bt { 0x31 } else { 0x01 };
            let off = if is_bt { 54 } else { 53 };
            if f[0] == expected_rid && f.len() > off {
                let st = f[off];
                let units = st & 0x0F;
                let state = st >> 4;
                if state <= 2 {
                    let (pct, chg) = match state {
                        0 => (level_fn(units), false),
                        1 => (level_fn(units), true),
                        _ => (100, true),
                    };
                    return DriverReading {
                        id: dev.id.clone(),
                        kind: PeripheralKind::Controller,
                        model_name: model,
                        connection: if is_bt { ConnectionMode::Bluetooth } else { ConnectionMode::Usb },
                        percentage: Some(pct),
                        charging: chg,
                        asleep_or_off: false,
                        detail: if chg {
                            format!("PlayStation (Carregando) — {}%", pct)
                        } else if is_bt {
                            format!("PlayStation Bluetooth — {}%", pct)
                        } else {
                            format!("PlayStation USB — {}%", pct)
                        },
                        driver_name: "playstation",
                    };
                }
            }
        } else {
            let expected_rid = if is_bt { 0x11 } else { 0x01 };
            let off = if is_bt { 32 } else { 30 };
            if f[0] == expected_rid && f.len() > off {
                if is_adapter && !is_bt && f.len() > 31 && (f[31] & 0x04) != 0 {
                    break; // Adapter has no controller linked
                }
                let st = f[off];
                let units = st & 0x0F;
                let cable = (st & 0x10) != 0;
                let parsed = if !cable {
                    Some((level_fn(units.min(10)), false))
                } else if units <= 10 {
                    Some((level_fn(units), true))
                } else if units == 11 {
                    Some((100, true))
                } else {
                    None
                };
                if let Some((pct, chg)) = parsed {
                    return DriverReading {
                        id: dev.id.clone(),
                        kind: PeripheralKind::Controller,
                        model_name: model,
                        connection: if is_bt { ConnectionMode::Bluetooth } else { ConnectionMode::Usb },
                        percentage: Some(pct),
                        charging: chg,
                        asleep_or_off: false,
                        detail: if chg {
                            format!("DualShock 4 (Carregando) — {}%", pct)
                        } else if is_bt {
                            format!("DualShock 4 Bluetooth — {}%", pct)
                        } else {
                            format!("DualShock 4 USB — {}%", pct)
                        },
                        driver_name: "playstation",
                    };
                }
            }
        }

        // Over Bluetooth, DualSense/DS4 starts in short report 0x01 until calibration feature 0x05 is read
        if is_bt && f[0] == 0x01 && !asked_full {
            asked_full = true;
            if let Some(fh) = HidHandle::open_feature(&ch.path) {
                let mut cal = vec![0u8; 41];
                cal[0] = 0x05;
                let _ = fh.get_feature(&mut cal);
            }
        }
    }

    DriverReading {
        id: dev.id.clone(),
        kind: PeripheralKind::Controller,
        model_name: model,
        connection: if is_bt { ConnectionMode::Bluetooth } else { ConnectionMode::Usb },
        percentage: None,
        charging: false,
        asleep_or_off: true,
        detail: "Controle desligado / aguardando relatório".into(),
        driver_name: "playstation",
    }
}

fn poll_nintendo(dev: &LogicalHidDevice, ch: &HidDeviceInfo) -> DriverReading {
    const LEVELS: [u8; 5] = [10, 25, 50, 75, 100];
    let default_name = match dev.product_id {
        0x2006 => "Nintendo Joy-Con (L)",
        0x2007 => "Nintendo Joy-Con (R)",
        _ => "Nintendo Switch Pro Controller",
    };
    let model = dev.display_name(default_name);
    let cnt = NINTENDO_SEQ.fetch_add(1, Ordering::Relaxed) & 0x0F;
    let req = [0x01, cnt, 0x00, 0x01, 0x40, 0x40, 0x00, 0x01, 0x40, 0x40, 0x02];

    if let Some((pct, chg)) = hid_exchange(ch, &req, 900, |f| {
        if f.len() >= 3 && (f[0] == 0x21 || f[0] == 0x30) {
            let lvl = (f[2] >> 5) as usize;
            if lvl <= 4 {
                return Some((LEVELS[lvl], (f[2] & 0x10) != 0));
            }
        }
        None
    }) {
        return DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Controller,
            model_name: model,
            connection: ConnectionMode::Bluetooth,
            percentage: Some(pct),
            charging: chg,
            asleep_or_off: false,
            detail: if chg {
                format!("Nintendo Switch (Carregando) — {}%", pct)
            } else {
                format!("Nintendo Switch — {}%", pct)
            },
            driver_name: "nintendo",
        };
    }

    DriverReading {
        id: dev.id.clone(),
        kind: PeripheralKind::Controller,
        model_name: model,
        connection: ConnectionMode::Bluetooth,
        percentage: None,
        charging: false,
        asleep_or_off: true,
        detail: "Controle Nintendo sem resposta".into(),
        driver_name: "nintendo",
    }
}

fn poll_flydigi_native(dev: &LogicalHidDevice, ch: &HidDeviceInfo) -> DriverReading {
    let model = dev.display_name("Flydigi Controller");
    let rid = if dev.product_id == 0x2501 { 0x03 } else { 0x00 };
    let requests = [
        [rid, 0x5A, 0xA5, 0x01, 0x02, 0x03],
        [rid, 0x5A, 0xA5, 0x01, 0x02, 0x00],
    ];
    let pid = dev.product_id;

    for req in &requests {
        if let Some((pct, chg)) = hid_exchange(ch, req, 550, |f| {
            let r = if f.len() > 12 && f[1] == 0x5A && f[2] == 0xA5 {
                &f[1..]
            } else {
                f
            };
            if r.len() < 12 || r[0] != 0x5A || r[1] != 0xA5 || r[2] != 0x01 {
                return None;
            }
            let status = r[11] >> 4;
            if status == 2 {
                return Some((100, false));
            }
            if status <= 1 {
                let mult = if pid == 0x2502 { 10u16 } else { 20u16 };
                let pct = ((r[11] & 0x0F) as u16 * mult).min(100) as u8;
                if pct > 0 {
                    return Some((pct, status == 1));
                }
            }
            None
        }) {
            return DriverReading {
                id: dev.id.clone(),
                kind: PeripheralKind::Controller,
                model_name: model,
                connection: ConnectionMode::Wireless24G,
                percentage: Some(pct),
                charging: chg,
                asleep_or_off: false,
                detail: if chg {
                    format!("Flydigi Native (Carregando) — {}%", pct)
                } else {
                    format!("Flydigi Native — {}%", pct)
                },
                driver_name: "flydigi-native",
            };
        }
    }

    DriverReading {
        id: dev.id.clone(),
        kind: PeripheralKind::Controller,
        model_name: model,
        connection: ConnectionMode::Wireless24G,
        percentage: None,
        charging: false,
        asleep_or_off: true,
        detail: "Flydigi sem resposta".into(),
        driver_name: "flydigi-native",
    }
}

fn poll_flydigi_dinput(dev: &LogicalHidDevice, ch: &HidDeviceInfo) -> DriverReading {
    let model = dev.display_name("Flydigi Direwolf 4");
    let req = [0x05, 236];
    if let Some((pct, chg)) = hid_exchange(ch, &req, 650, |f| {
        if f.len() >= 16 && f[15] == 236 {
            decode_flydigi_battery_byte(f[3], f[11])
        } else {
            None
        }
    }) {
        return DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Controller,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: Some(pct),
            charging: chg,
            asleep_or_off: false,
            detail: format!("Flydigi DInput — {}%", pct),
            driver_name: "flydigi-dinput",
        };
    }

    DriverReading {
        id: dev.id.clone(),
        kind: PeripheralKind::Controller,
        model_name: model,
        connection: ConnectionMode::Wireless24G,
        percentage: None,
        charging: false,
        asleep_or_off: true,
        detail: "Flydigi DInput sem resposta".into(),
        driver_name: "flydigi-dinput",
    }
}

fn poll_8bitdo(dev: &LogicalHidDevice) -> Option<DriverReading> {
    let model = dev.display_name("8BitDo Controller");
    // 1. Dongle XInput config channel (2DC8:310B on 0xFF7A:0x01)
    if dev.product_id == 0x310B {
        let ch = dev.find_channel(0xFF7A, Some(0x01))?;
        let is_ult2 = hid_exchange(ch, &[0x81, 0x04, 0x00, 0x01], 650, |f| {
            if f.len() >= 24 && f[0] == 0x02 && f[1] == 0x04 && f[4] != 0x21 && f[5] == 0x01 {
                let ty = (f[22] as u16) | ((f[23] as u16) << 8);
                return Some(ty == 0x6013);
            }
            None
        })
        .unwrap_or(false);

        if is_ult2 {
            if let Some((pct, chg)) =
                hid_exchange(ch, &[0x81, 0x04, 0x21, 0x01, 0x00, 0x00, 0x06], 750, |f| {
                    if f.len() >= 19 && f[0] == 0x02 && f[1] == 0x04 && f[4] == 0x21 && f[5] == 0x01
                    {
                        let lvl = f[18] & 0x7F;
                        if (1..=100).contains(&lvl) {
                            return Some((lvl, lvl < 100 && (f[18] & 0x80) != 0));
                        }
                    }
                    None
                })
            {
                return Some(DriverReading {
                    id: dev.id.clone(),
                    kind: PeripheralKind::Controller,
                    model_name: dev.display_name("8BitDo Ultimate 2"),
                    connection: ConnectionMode::Wireless24G,
                    percentage: Some(pct),
                    charging: chg,
                    asleep_or_off: false,
                    detail: if chg {
                        format!("8BitDo 2.4GHz (Carregando) — {}%", pct)
                    } else {
                        format!("8BitDo 2.4GHz — {}%", pct)
                    },
                    driver_name: "8bitdo",
                });
            }
        }
        return None;
    }

    // 2. DInput mode (6012, 6011, 202F) — passive input report byte 14
    let ch = dev
        .find_channel(0x01, Some(0x05))
        .or_else(|| dev.find_channel(0x01, Some(0x04)))?;
    let handle = HidHandle::open_read_overlapped(&ch.path)?;
    let mut buf = vec![0u8; (ch.input_len as usize).max(64)];
    let deadline = Instant::now() + Duration::from_millis(650);
    while Instant::now() < deadline {
        if let Some(n) = handle.read_timeout(&mut buf, 80) {
            let f = &buf[..n];
            if f.len() >= 15 && matches!(f[0], 0x01 | 0x03 | 0x04) {
                let lvl = f[14] & 0x7F;
                if (1..=100).contains(&lvl) {
                    let chg = lvl < 100 && (f[14] & 0x80) != 0;
                    return Some(DriverReading {
                        id: dev.id.clone(),
                        kind: PeripheralKind::Controller,
                        model_name: model,
                        connection: ConnectionMode::Wireless24G,
                        percentage: Some(lvl),
                        charging: chg,
                        asleep_or_off: false,
                        detail: format!("8BitDo — {}%", lvl),
                        driver_name: "8bitdo",
                    });
                }
            }
        }
    }
    None
}

fn poll_steam_controller(dev: &LogicalHidDevice) -> Option<DriverReading> {
    let is_2015 = dev.product_id == 0x1142;
    let ch = if is_2015 {
        dev.find_channel(0xFF00, None)?
    } else {
        dev.channels
            .iter()
            .find(|c| c.usage_page >= 0xFF00)
            .or_else(|| dev.find_channel(0x01, Some(0x05)))?
    };
    let handle = HidHandle::open_read_overlapped(&ch.path)?;
    let mut buf = vec![0u8; (ch.input_len as usize).max(65)];
    let deadline = Instant::now() + Duration::from_millis(800);
    while Instant::now() < deadline {
        if let Some(n) = handle.read_timeout(&mut buf, 80) {
            let f = hidapi_slice(&buf[..n], true);
            if is_2015 {
                if f.len() >= 15 && f[0] == 0x01 && f[1] == 0x00 && f[2] == 0x04 && (1..=100).contains(&f[14]) {
                    return Some(DriverReading {
                        id: dev.id.clone(),
                        kind: PeripheralKind::Controller,
                        model_name: dev.display_name("Steam Controller"),
                        connection: ConnectionMode::Wireless24G,
                        percentage: Some(f[14]),
                        charging: false,
                        asleep_or_off: false,
                        detail: format!("Steam Wireless — {}%", f[14]),
                        driver_name: "steam",
                    });
                }
            } else if f.len() >= 3 && f[0] == 0x43 && matches!(f[1], 1 | 2 | 4) && (1..=100).contains(&f[2]) {
                return Some(DriverReading {
                    id: dev.id.clone(),
                    kind: PeripheralKind::Controller,
                    model_name: dev.display_name("Steam Controller"),
                    connection: ConnectionMode::Wireless24G,
                    percentage: Some(f[2]),
                    charging: f[1] == 2,
                    asleep_or_off: false,
                    detail: format!("Steam Controller — {}%", f[2]),
                    driver_name: "steam",
                });
            }
        }
    }
    None
}

fn poll_shield(dev: &LogicalHidDevice, ch: &HidDeviceInfo) -> DriverReading {
    let model = dev.display_name("NVIDIA SHIELD Controller");
    let seq = SHIELD_SEQ.fetch_add(1, Ordering::Relaxed);
    if let Some(pct) = hid_exchange(ch, &[0x04, 0x07, seq], 650, |f| {
        if f.len() >= 6 && f[0] == 0x03 && f[1] == 0x07 && f[5] <= 5 {
            Some(f[5] * 20)
        } else {
            None
        }
    }) {
        return DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Controller,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: Some(pct),
            charging: false,
            asleep_or_off: false,
            detail: format!("NVIDIA SHIELD — {}%", pct),
            driver_name: "shield",
        };
    }
    DriverReading {
        id: dev.id.clone(),
        kind: PeripheralKind::Controller,
        model_name: model,
        connection: ConnectionMode::Wireless24G,
        percentage: None,
        charging: false,
        asleep_or_off: true,
        detail: "Controle sem resposta".into(),
        driver_name: "shield",
    }
}

fn poll_luna(dev: &LogicalHidDevice, ch: &HidDeviceInfo) -> DriverReading {
    let model = dev.display_name("Amazon Luna Controller");
    if let Some(handle) = HidHandle::open_read_overlapped(&ch.path) {
        let mut buf = vec![0u8; (ch.input_len as usize).max(32)];
        let deadline = Instant::now() + Duration::from_millis(650);
        while Instant::now() < deadline {
            if let Some(n) = handle.read_timeout(&mut buf, 80) {
                if n >= 2 && buf[0] == 0x04 && buf[1] > 0 {
                    let pct = (((buf[1] as u32) * 100 + 127) / 255).clamp(1, 100) as u8;
                    return DriverReading {
                        id: dev.id.clone(),
                        kind: PeripheralKind::Controller,
                        model_name: model,
                        connection: ConnectionMode::Bluetooth,
                        percentage: Some(pct),
                        charging: false,
                        asleep_or_off: false,
                        detail: format!("Amazon Luna Bluetooth — {}%", pct),
                        driver_name: "luna",
                    };
                }
            }
        }
    }
    DriverReading {
        id: dev.id.clone(),
        kind: PeripheralKind::Controller,
        model_name: model,
        connection: ConnectionMode::Bluetooth,
        percentage: None,
        charging: false,
        asleep_or_off: true,
        detail: "Controle sem resposta".into(),
        driver_name: "luna",
    }
}

fn poll_sinput(dev: &LogicalHidDevice, ch: &HidDeviceInfo) -> DriverReading {
    let model = dev.display_name("SInput Controller");
    if let Some(handle) = HidHandle::open_read_overlapped(&ch.path) {
        let mut buf = vec![0u8; (ch.input_len as usize).max(64)];
        let deadline = Instant::now() + Duration::from_millis(650);
        while Instant::now() < deadline {
            if let Some(n) = handle.read_timeout(&mut buf, 80) {
                if n >= 3 && buf[0] == 0x01 && matches!(buf[1], 2 | 3 | 4) {
                    let (pct, chg) = if buf[1] == 3 {
                        (100, false)
                    } else if (1..=100).contains(&buf[2]) {
                        (buf[2], buf[1] == 2)
                    } else {
                        continue;
                    };
                    return DriverReading {
                        id: dev.id.clone(),
                        kind: PeripheralKind::Controller,
                        model_name: model,
                        connection: ConnectionMode::Wireless24G,
                        percentage: Some(pct),
                        charging: chg,
                        asleep_or_off: false,
                        detail: format!("SInput — {}%", pct),
                        driver_name: "sinput",
                    };
                }
            }
        }
    }
    DriverReading {
        id: dev.id.clone(),
        kind: PeripheralKind::Controller,
        model_name: model,
        connection: ConnectionMode::Wireless24G,
        percentage: None,
        charging: false,
        asleep_or_off: true,
        detail: "Controle sem resposta".into(),
        driver_name: "sinput",
    }
}

/// Universal XInput polling (slots 0..3) — handles Xbox 360 / One / Series X|S controllers
/// AND Flydigi XInput dongles (Direwolf 4, Vader, Apex) enhanced with SpaceStationService logs!
pub fn poll_xinput_and_flydigi_fallback(
    pnp: &PnpSnapshot,
    previous_by_id: &HashMap<String, PeripheralState>,
) -> Vec<DriverReading> {
    let mut out = Vec::new();
    let flydigi_usb_present = pnp.present_instance_ids.iter().any(|id| {
        let u = id.to_ascii_uppercase();
        u.contains("FLYDIGI_") || u.contains("VID_37D7") || u.contains("VID_04B4&PID_2412")
    });
    let flydigi_model = pnp
        .present_instance_ids
        .iter()
        .find_map(|id| {
            let u = id.to_ascii_uppercase();
            if u.contains("FLYDIGI_DIREWOLF_4") {
                Some("Flydigi Direwolf 4")
            } else if u.contains("FLYDIGI_DIREWOLF") {
                Some("Flydigi Direwolf")
            } else if u.contains("FLYDIGI_VADER") {
                Some("Flydigi Vader Pro")
            } else if u.contains("FLYDIGI_APEX") {
                Some("Flydigi Apex")
            } else {
                None
            }
        })
        .unwrap_or("Flydigi Controller");

    let mut active_slots = Vec::new();
    unsafe {
        for slot in 0..4u32 {
            let mut info: XINPUT_BATTERY_INFORMATION = std::mem::zeroed();
            if XInputGetBatteryInformation(slot, BATTERY_DEVTYPE_GAMEPAD as u8, &mut info) == 0
                && info.BatteryType != BATTERY_TYPE_DISCONNECTED
            {
                active_slots.push((slot, info.BatteryType, info.BatteryLevel));
            }
        }
    }

    for (idx, (slot, btype, level)) in active_slots.iter().enumerate() {
        let is_flydigi_slot = flydigi_usb_present && idx == 0;
        let id = if is_flydigi_slot {
            "xinput:flydigi".to_string()
        } else {
            format!("xinput:slot{}", slot)
        };
        let model = if is_flydigi_slot {
            flydigi_model.to_string()
        } else if active_slots.len() > 1 {
            format!("Xbox / XInput Controle #{}", slot + 1)
        } else {
            "Xbox / XInput Controller".to_string()
        };

        if *btype == BATTERY_TYPE_ALKALINE || *btype == BATTERY_TYPE_NIMH {
            let base_pct = match *level {
                BATTERY_LEVEL_EMPTY => 10,
                BATTERY_LEVEL_LOW => 25,
                BATTERY_LEVEL_MEDIUM => 60,
                BATTERY_LEVEL_FULL => 100,
                _ => 50,
            };
            let (pct, chg) = if is_flydigi_slot {
                read_space_station_heartbeat_battery().unwrap_or((base_pct, false))
            } else {
                (base_pct, false)
            };
            out.push(DriverReading {
                id,
                kind: PeripheralKind::Controller,
                model_name: model,
                connection: ConnectionMode::Wireless24G,
                percentage: Some(pct),
                charging: chg,
                asleep_or_off: false,
                detail: if is_flydigi_slot {
                    format!("XInput Wireless / SpaceStation — {}%", pct)
                } else {
                    format!("XInput Wireless — ~{}%", pct)
                },
                driver_name: "xinput",
            });
        } else if *btype == BATTERY_TYPE_WIRED {
            // Flydigi 2.4GHz dongles report BATTERY_TYPE_WIRED to Windows XInput!
            if is_flydigi_slot {
                if let Some((pct, chg)) = read_space_station_heartbeat_battery() {
                    out.push(DriverReading {
                        id,
                        kind: PeripheralKind::Controller,
                        model_name: model,
                        connection: if chg {
                            ConnectionMode::Usb
                        } else {
                            ConnectionMode::Wireless24G
                        },
                        percentage: Some(pct),
                        charging: chg,
                        asleep_or_off: false,
                        detail: if chg {
                            format!("XInput / SpaceStation (Carregando) — {}%", pct)
                        } else {
                            format!("XInput / SpaceStation — {}%", pct)
                        },
                        driver_name: "flydigi-spacestation",
                    });
                    continue;
                }
                let prev_pct = previous_by_id
                    .get(&id)
                    .filter(|p| p.connected)
                    .and_then(|p| p.percentage);
                out.push(DriverReading {
                    id,
                    kind: PeripheralKind::Controller,
                    model_name: model,
                    connection: ConnectionMode::Usb,
                    percentage: prev_pct,
                    charging: prev_pct.is_none(),
                    asleep_or_off: false,
                    detail: "Conectado via XInput (USB / Dongle 2.4GHz)".into(),
                    driver_name: "xinput",
                });
            }
            // Note: pure wired generic Xbox controllers (no battery) are skipped unless it's Flydigi
        }
    }

    // If Flydigi USB is present and SpaceStation has fresh telemetry even when XInput didn't reply
    if out.is_empty() && flydigi_usb_present {
        if let Some((pct, chg)) = read_space_station_heartbeat_battery() {
            out.push(DriverReading {
                id: "xinput:flydigi".into(),
                kind: PeripheralKind::Controller,
                model_name: flydigi_model.into(),
                connection: ConnectionMode::Wireless24G,
                percentage: Some(pct),
                charging: chg,
                asleep_or_off: false,
                detail: format!("Flydigi SpaceStation — {}%", pct),
                driver_name: "flydigi-spacestation",
            });
        }
    }

    out
}

fn decode_flydigi_battery_byte(device_id: u8, raw: u8) -> Option<(u8, bool)> {
    if device_id == 0x84 || raw <= 6 {
        let charging = (raw & 0xF0) == 0x10 || raw == 5 || raw == 6;
        let lvl = raw & 0x0F;
        return match lvl {
            0 => None,
            1 => Some((25, charging)),
            2 => Some((50, charging)),
            3 => Some((75, charging)),
            4 => Some((100, charging)),
            5 | 6 => Some((100, true)),
            _ => None,
        };
    }
    if (98..=114).contains(&raw) {
        let pct = (((raw - 98) as u16 * 100) / 16).min(100) as u8;
        return Some((pct, false));
    }
    if (1..=100).contains(&raw) {
        return Some((raw, false));
    }
    None
}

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
    let age = SystemTime::now()
        .duration_since(modified)
        .unwrap_or(Duration::MAX);
    if age > Duration::from_secs(6 * 3600) {
        return None;
    }

    let content = fs::read_to_string(path).ok()?;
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
