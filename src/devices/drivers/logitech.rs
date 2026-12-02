use std::time::{Duration, Instant};

use crate::devices::drivers::{DriverReading, from_voltage, infer_hid_kind, pad};
use crate::devices::hid_win::{HidDeviceInfo, HidHandle, LogicalHidDevice, hid_exchange};
use crate::devices::{ConnectionMode, PeripheralKind};

const LOGITECH: u16 = 0x046D;
const ASTRO_VID: u16 = 0x9886;

const LONG_REPORT: u8 = 0x11;
const SHORT_REPORT: u8 = 0x10;
const LONG_LEN: usize = 20;
const SOFTWARE_ID: u8 = 0x0B;
const ROOT_INDEX: u8 = 0x00;
const ERROR_INDEX: u8 = 0xFF;
const OLD_ERROR_INDEX: u8 = 0x8F;
const DIRECT_SLOT: u8 = 0xFF;

const FEAT_UNIFIED_BATTERY: u16 = 0x1004;
const FEAT_BATTERY_STATUS: u16 = 0x1000;
const FEAT_BATTERY_VOLTAGE: u16 = 0x1001;

const CELL_CURVE: &[(u16, u8)] = &[
    (4190, 100),
    (4060, 90),
    (3980, 80),
    (3920, 70),
    (3870, 60),
    (3830, 50),
    (3790, 40),
    (3760, 30),
    (3730, 20),
    (3690, 10),
    (3500, 0),
];

const G533_CURVE: &[(u16, u8)] = &[
    (4200, 100),
    (3850, 50),
    (3790, 30),
    (3750, 20),
    (3680, 5),
    (3330, 0),
];
const G535_CURVE: &[(u16, u8)] = &[
    (4175, 100),
    (3817, 50),
    (3766, 30),
    (3730, 20),
    (3664, 5),
    (3310, 0),
];
const G633_CURVE: &[(u16, u8)] = &[
    (4100, 100),
    (3950, 80),
    (3850, 60),
    (3750, 40),
    (3650, 20),
    (3500, 10),
    (3450, 5),
    (3300, 0),
];
const GPRO_CURVE: &[(u16, u8)] = &[
    (4150, 100),
    (3830, 50),
    (3780, 30),
    (3740, 20),
    (3670, 5),
    (3320, 0),
];

pub fn try_poll(dev: &LogicalHidDevice) -> Option<Vec<DriverReading>> {
    // 1. Astro A30 (9886:0062) & Logitech G735 (046D:0AD8) — Logitech F2 protocol
    if (dev.vendor_id == LOGITECH && dev.product_id == 0x0AD8)
        || (dev.vendor_id == ASTRO_VID && dev.product_id == 0x0062)
    {
        if let Some(ch) = dev.find_channel(0xFF03, Some(0x01)) {
            let name = if dev.vendor_id == ASTRO_VID {
                dev.display_name("Astro A30")
            } else {
                dev.display_name("Logitech G735")
            };
            return Some(vec![poll_logitech_f2(dev, ch, &name)]);
        }
    }

    // 2. Astro A50 Gen 4 (9886:002C)
    if dev.vendor_id == ASTRO_VID && dev.product_id == 0x002C {
        if let Some(ch) = dev.find_channel(0xFF32, Some(0x74)) {
            return Some(vec![poll_astro_a50_gen4(dev, ch)]);
        }
    }

    if dev.vendor_id != LOGITECH {
        return None;
    }

    // 3. Astro A50 Gen 5 (046D:0B1C)
    if dev.product_id == 0x0B1C {
        if let Some(ch) = dev.find_channel(0xFF32, None) {
            return Some(vec![poll_astro_a50_gen5(dev, ch)]);
        }
    }

    // 4. Logitech Centurion headsets (G325 0B21, G PRO X 2 0AF7)
    if matches!(dev.product_id, 0x0B21 | 0x0AF7) {
        if let Some(ch) = dev
            .find_channel_iface(Some(0xFFA0), Some(0x01), Some(3))
            .or_else(|| dev.find_channel(0xFFA0, Some(0x01)))
        {
            return Some(vec![poll_centurion_headset(dev, ch)]);
        }
    }

    // 5. Classic Logitech Voltage Headsets (G533, G535, G633/G733/G933, G PRO)
    if let Some((default_name, cmd, curve)) = match_voltage_headset(dev.product_id) {
        let ch = if dev.product_id == 0x0A66 {
            dev.find_channel_iface(Some(0xFF43), Some(0x0202), Some(3))
                .or_else(|| dev.find_channel(0xFF43, Some(0x0202)))
        } else if dev.product_id == 0x0AC4 {
            dev.find_channel(0xFF43, Some(0x0202))
                .or_else(|| dev.find_channel_iface(Some(0x000C), Some(0x0001), Some(3)))
        } else {
            dev.find_channel(0xFF43, Some(0x0202))
        };
        if let Some(ch) = ch {
            return Some(vec![poll_voltage_headset(dev, ch, default_name, cmd, curve)]);
        }
    }

    // 6. Universal Logitech HID++ 2.0 (Mice, Keyboards, Unifying, Bolt, Lightspeed Receivers)
    let long_ch = hidpp_long_channel(dev)?;
    let mut readings = Vec::new();

    // 6a. Multi-device Lightspeed receiver expansion (046D:C547, plus Unifying/Bolt C52B/C548)
    let is_receiver = dev.product.to_ascii_lowercase().contains("receiver")
        || matches!(
            dev.product_id,
            0xC52B | 0xC532 | 0xC534 | 0xC539 | 0xC53D | 0xC53F | 0xC545 | 0xC547 | 0xC548 | 0xC54D | 0xC54F
        );

    if is_receiver {
        // Try 0xB5 pairing scan on Lightspeed C547 / Unifying if both short (FF00:01) & long (FF00:02) exist
        let mut paired = if dev.product_id == 0xC547 {
            scan_lightspeed_pairings(dev)
        } else {
            Vec::new()
        };

        if !paired.is_empty() {
            for (slot, wpid, kind_code, opt_name) in paired.drain(..) {
                let kind = match kind_code {
                    1 => PeripheralKind::Keyboard,
                    2 => PeripheralKind::Mouse,
                    _ => infer_hid_kind(dev, PeripheralKind::Mouse),
                };
                let model = opt_name.unwrap_or_else(|| match kind {
                    PeripheralKind::Keyboard => "Logitech Keyboard".into(),
                    _ => "Logitech Mouse".into(),
                });
                let id = format!("{}:{:04x}", dev.id, wpid);
                if let Some((pct, chg)) = poll_hidpp_slot(long_ch, slot) {
                    readings.push(DriverReading {
                        id,
                        kind,
                        model_name: model,
                        connection: ConnectionMode::Wireless24G,
                        percentage: Some(pct),
                        charging: chg,
                        asleep_or_off: false,
                        detail: if chg {
                            format!("Logitech Lightspeed (Carregando) — {}%", pct)
                        } else {
                            format!("Logitech Lightspeed — {}%", pct)
                        },
                        driver_name: "logitech-hidpp",
                    });
                } else {
                    readings.push(DriverReading {
                        id,
                        kind,
                        model_name: model,
                        connection: ConnectionMode::Wireless24G,
                        percentage: None,
                        charging: false,
                        asleep_or_off: true,
                        detail: "Logitech Lightspeed (em repouso / desligado)".into(),
                        driver_name: "logitech-hidpp",
                    });
                }
            }
            return Some(readings);
        }

        // Generic Unifying / Bolt / Lightspeed receiver: scan slots 1..=6
        let short_ch = dev.find_channel(0xFF00, Some(0x01));
        for slot in 1..=6u8 {
            let mut reading_opt = poll_hidpp_slot(long_ch, slot);
            let mut is_hidpp1 = false;
            if reading_opt.is_none() {
                if let Some(sc) = short_ch {
                    if let Some(r1) = poll_hidpp10_slot(sc, slot) {
                        reading_opt = Some(r1);
                        is_hidpp1 = true;
                    }
                }
            }
            if let Some((pct, chg)) = reading_opt {
                let (slot_name, slot_kind) = if !is_hidpp1 {
                    query_hidpp_device_name_kind(long_ch, slot).unwrap_or_else(|| {
                        (
                            dev.display_name(&format!("Logitech Device #{}", slot)),
                            infer_hid_kind(dev, PeripheralKind::Mouse),
                        )
                    })
                } else {
                    (
                        dev.display_name(&format!("Logitech Unifying #{}", slot)),
                        infer_hid_kind(dev, PeripheralKind::Mouse),
                    )
                };
                readings.push(DriverReading {
                    id: format!("{}:slot{}", dev.id, slot),
                    kind: slot_kind,
                    model_name: slot_name,
                    connection: ConnectionMode::Wireless24G,
                    percentage: Some(pct),
                    charging: chg,
                    asleep_or_off: false,
                    detail: if chg {
                        format!("Logitech HID++ (Carregando) — {}%", pct)
                    } else {
                        format!("Logitech HID++ (2.4GHz) — {}%", pct)
                    },
                    driver_name: "logitech-hidpp",
                });
            }
        }
        return if readings.is_empty() { None } else { Some(readings) };
    }

    // 6b. Direct USB or Bluetooth HID++ 2.0 Logitech device (try 0xFF first, then slot 1)
    let is_bt = dev.channels.iter().any(|c| {
        let l = c.path.to_ascii_lowercase();
        l.contains("bth") || l.contains("00001812") || l.contains("00001124")
    });
    let conn = if is_bt {
        ConnectionMode::Bluetooth
    } else {
        ConnectionMode::Usb
    };

    for slot in [DIRECT_SLOT, 1] {
        if let Some((pct, chg)) = poll_hidpp_slot(long_ch, slot) {
            let kind = infer_hid_kind(dev, PeripheralKind::Mouse);
            let name = dev.display_name("Logitech Wireless");
            readings.push(DriverReading {
                id: dev.id.clone(),
                kind,
                model_name: name,
                connection: conn,
                percentage: Some(pct),
                charging: chg,
                asleep_or_off: false,
                detail: if chg {
                    format!("Logitech HID++ (Carregando) — {}%", pct)
                } else if is_bt {
                    format!("Logitech Bluetooth HID++ — {}%", pct)
                } else {
                    format!("Logitech USB HID++ — {}%", pct)
                },
                driver_name: "logitech-hidpp",
            });
            return Some(readings);
        }
    }

    None
}

fn hidpp_long_channel(dev: &LogicalHidDevice) -> Option<&HidDeviceInfo> {
    dev.find_channel(0xFF00, Some(0x02))
        .or_else(|| dev.find_channel(0xFF43, Some(0x0202)))
        .or_else(|| dev.find_channel(0xFF43, Some(0x0302)))
}

fn hidpp_call(
    ch: &HidDeviceInfo,
    device_slot: u8,
    feature_index: u8,
    func: u8,
    params: &[u8],
) -> Result<Vec<u8>, bool> {
    let mut req = vec![0u8; LONG_LEN];
    req[0] = LONG_REPORT;
    req[1] = device_slot;
    req[2] = feature_index;
    req[3] = (func << 4) | SOFTWARE_ID;
    let n = params.len().min(LONG_LEN - 4);
    req[4..4 + n].copy_from_slice(&params[..n]);

    enum Reply {
        Ok(Vec<u8>),
        Unreachable,
        Refused,
    }

    let res = hid_exchange(ch, &req, 320, |f| {
        if f.len() < 6 || f[1] != device_slot {
            return None;
        }
        if f[2] == ERROR_INDEX || f[2] == OLD_ERROR_INDEX {
            if f[3] != feature_index || f[4] != ((func << 4) | SOFTWARE_ID) {
                return None;
            }
            if f[2] == OLD_ERROR_INDEX && matches!(f[5], 0x04 | 0x08 | 0x09) {
                return Some(Reply::Unreachable);
            }
            return Some(Reply::Refused);
        }
        if f[2] != feature_index || f[3] != ((func << 4) | SOFTWARE_ID) {
            return None;
        }
        Some(Reply::Ok(f[4..].to_vec()))
    });

    match res {
        Some(Reply::Ok(p)) => Ok(p),
        Some(Reply::Unreachable) => Err(true),
        Some(Reply::Refused) | None => Err(false),
    }
}

fn poll_hidpp_slot(ch: &HidDeviceInfo, slot: u8) -> Option<(u8, bool)> {
    // 1. Unified Battery (0x1004)
    match hidpp_call(ch, slot, ROOT_INDEX, 0, &[(FEAT_UNIFIED_BATTERY >> 8) as u8, (FEAT_UNIFIED_BATTERY & 0xFF) as u8]) {
        Ok(p) if !p.is_empty() && p[0] != 0 => {
            if let Ok(b) = hidpp_call(ch, slot, p[0], 1, &[]) {
                if b.len() >= 3 {
                    let mut cap = b[0];
                    if cap == 0 {
                        cap = if (b[1] & 8) != 0 {
                            100
                        } else if (b[1] & 4) != 0 {
                            50
                        } else if (b[1] & 2) != 0 {
                            20
                        } else if (b[1] & 1) != 0 {
                            5
                        } else {
                            0
                        };
                    }
                    let full = b[2] == 3;
                    let pct = if full { 100 } else { cap.min(100) };
                    let chg = b[2] == 1 || b[2] == 2 || full;
                    if pct > 0 {
                        return Some((pct, chg));
                    }
                }
            }
        }
        Err(true) => return None, // Slot unreachable / device off
        _ => {}
    }

    // 2. Battery Status (0x1000)
    if let Ok(p) = hidpp_call(ch, slot, ROOT_INDEX, 0, &[(FEAT_BATTERY_STATUS >> 8) as u8, (FEAT_BATTERY_STATUS & 0xFF) as u8]) {
        if !p.is_empty() && p[0] != 0 {
            if let Ok(b) = hidpp_call(ch, slot, p[0], 0, &[]) {
                if b.len() >= 3 {
                    let full = b[2] == 3;
                    let pct = if full { 100 } else { b[0].min(100) };
                    let chg = matches!(b[2], 1 | 2 | 3 | 4);
                    if pct > 0 {
                        return Some((pct, chg));
                    }
                }
            }
        }
    }

    // 3. Battery Voltage (0x1001)
    if let Ok(p) = hidpp_call(ch, slot, ROOT_INDEX, 0, &[(FEAT_BATTERY_VOLTAGE >> 8) as u8, (FEAT_BATTERY_VOLTAGE & 0xFF) as u8]) {
        if !p.is_empty() && p[0] != 0 {
            if let Ok(b) = hidpp_call(ch, slot, p[0], 0, &[]) {
                if b.len() >= 3 {
                    let mv = ((b[0] as u16) << 8) | (b[1] as u16);
                    let chg = (b[2] & 0x80) != 0 && (b[2] & 0x07) < 2;
                    let pct = if chg && (b[2] & 0x07) == 1 {
                        100
                    } else {
                        from_voltage(mv, CELL_CURVE)
                    };
                    if pct > 0 {
                        return Some((pct, chg));
                    }
                }
            }
        }
    }

    None
}

/// Classic Logitech HID++ 1.0 battery query (register 0x0D Battery Mileage, fallback 0x07 Battery Status)
/// for Unifying receivers & legacy wireless mice/keyboards (M705, M510, K800, K750, K400, G602, G700, etc.).
fn poll_hidpp10_slot(short_ch: &HidDeviceInfo, slot: u8) -> Option<(u8, bool)> {
    // Register 0x0D: Battery Mileage (exact 1..100% in byte 4, charging state in byte 6)
    let req_mileage = [SHORT_REPORT, slot, 0x81, 0x0D, 0x00, 0x00, 0x00];
    if let Some(Some((pct, chg))) = hid_exchange(short_ch, &req_mileage, 180, |f| {
        if f.len() < 7 || f[0] != SHORT_REPORT || f[1] != slot {
            return None;
        }
        if f[2] == OLD_ERROR_INDEX {
            return Some(None);
        }
        if f[2] == 0x81 && f[3] == 0x0D && (1..=100).contains(&f[4]) {
            let chg = matches!(f[6] & 0x03, 1 | 2);
            return Some(Some((f[4], chg)));
        }
        None
    }) {
        return Some((pct, chg));
    }

    // Register 0x07: Battery Status (coarse levels: 1=10%, 3=30%, 5=60%, 7=90%, charging in byte 5)
    let req_status = [SHORT_REPORT, slot, 0x81, 0x07, 0x00, 0x00, 0x00];
    if let Some(Some((pct, chg))) = hid_exchange(short_ch, &req_status, 180, |f| {
        if f.len() < 7 || f[0] != SHORT_REPORT || f[1] != slot {
            return None;
        }
        if f[2] == OLD_ERROR_INDEX {
            return Some(None);
        }
        if f[2] == 0x81 && f[3] == 0x07 {
            let pct = match f[4] {
                1 => 10,
                3 => 30,
                5 => 60,
                7 => 90,
                9 => 100,
                _ => return None,
            };
            let chg = matches!(f[5], 0x21 | 0x22 | 0x24 | 0x25);
            return Some(Some((pct, chg)));
        }
        None
    }) {
        return Some((pct, chg));
    }

    None
}

/// Queries HID++ 2.0 feature 0x0005 (Device Name & Type) so devices on Bolt/Unifying show their real model name!
fn query_hidpp_device_name_kind(ch: &HidDeviceInfo, slot: u8) -> Option<(String, PeripheralKind)> {
    let idx = hidpp_call(ch, slot, ROOT_INDEX, 0, &[0x00, 0x05]).ok()?.first().copied()?;
    if idx == 0 {
        return None;
    }
    let kind_resp = hidpp_call(ch, slot, idx, 2, &[]).ok();
    let kind = match kind_resp.and_then(|v| v.first().copied()) {
        Some(0) => PeripheralKind::Keyboard,
        Some(3) | Some(4) | Some(6) => PeripheralKind::Mouse,
        Some(7) => PeripheralKind::Controller,
        Some(8) => PeripheralKind::Headset,
        _ => PeripheralKind::Mouse,
    };

    let len_resp = hidpp_call(ch, slot, idx, 0, &[]).ok()?;
    let total_len = (*len_resp.first()? as usize).min(48);
    if total_len == 0 {
        return None;
    }
    let mut name_bytes = Vec::with_capacity(total_len);
    let mut offset = 0usize;
    while offset < total_len {
        let chunk = hidpp_call(ch, slot, idx, 1, &[offset as u8]).ok()?;
        let take = (total_len - offset).min(chunk.len());
        if take == 0 {
            break;
        }
        name_bytes.extend_from_slice(&chunk[..take]);
        offset += take;
    }
    let raw = String::from_utf8_lossy(&name_bytes).trim_matches('\0').trim().to_string();
    if raw.is_empty() {
        None
    } else if raw.to_ascii_lowercase().starts_with("logitech") {
        Some((raw, kind))
    } else {
        Some((format!("Logitech {}", raw), kind))
    }
}

/// Scans Lightspeed receiver 0xB5 pairings (mouse + keyboard sharing one dongle).
fn scan_lightspeed_pairings(dev: &LogicalHidDevice) -> Vec<(u8, u16, u8, Option<String>)> {
    let (short_ch, long_ch) = match (
        dev.find_channel(0xFF00, Some(0x01)),
        dev.find_channel(0xFF00, Some(0x02)),
    ) {
        (Some(s), Some(l)) => (s, l),
        _ => return Vec::new(),
    };
    let short_h = match HidHandle::open_rw_overlapped(&short_ch.path) {
        Some(h) => h,
        None => return Vec::new(),
    };
    let long_h = match HidHandle::open_rw_overlapped(&long_ch.path) {
        Some(h) => h,
        None => return Vec::new(),
    };

    let ask_reg = |sub: u8| -> Option<Vec<u8>> {
        short_h.drain_input(short_ch.input_len as usize);
        long_h.drain_input(long_ch.input_len as usize);
        let req = [SHORT_REPORT, 0xFF, 0x83, 0xB5, sub, 0x00, 0x00];
        if !short_h.write_padded(&req, short_ch.output_len as usize, 150) {
            return None;
        }
        let deadline = Instant::now() + Duration::from_millis(260);
        let mut sbuf = vec![0u8; (short_ch.input_len as usize).max(16)];
        let mut lbuf = vec![0u8; (long_ch.input_len as usize).max(24)];
        while Instant::now() < deadline {
            if let Some(n) = long_h.read_timeout(&mut lbuf, 35) {
                if n >= 8 && lbuf[0] == LONG_REPORT && lbuf[1] == 0xFF && lbuf[2] == 0x83 && lbuf[3] == 0xB5 && lbuf[4] == sub {
                    return Some(lbuf[4..n].to_vec());
                }
            }
            if let Some(n) = short_h.read_timeout(&mut sbuf, 20) {
                if n >= 6 && sbuf[0] == SHORT_REPORT && sbuf[1] == 0xFF && sbuf[2] == 0x8F && sbuf[3] == 0x83 && sbuf[4] == 0xB5 {
                    return None;
                }
            }
        }
        None
    };

    let mut out = Vec::new();
    for slot in 1..=6u8 {
        if let Some(p) = ask_reg(0x20 + slot - 1) {
            if p.len() >= 8 {
                let wpid = ((p[3] as u16) << 8) | (p[4] as u16);
                if wpid != 0 {
                    let kind = p[7];
                    let name = ask_reg(0x40 + slot - 1).and_then(|np| {
                        let len = *np.get(1)? as usize;
                        if len > 0 && np.len() >= 2 + len {
                            let s = String::from_utf8_lossy(&np[2..2 + len]).trim().to_string();
                            if !s.is_empty() {
                                return Some(if s.to_ascii_lowercase().starts_with("logitech") {
                                    s
                                } else {
                                    format!("Logitech {}", s)
                                });
                            }
                        }
                        None
                    });
                    out.push((slot, wpid, kind, name));
                }
            }
        }
    }
    out
}

fn match_voltage_headset(pid: u16) -> Option<(&'static str, [u8; 2], &'static [(u16, u8)])> {
    match pid {
        0x0A66 => Some(("Logitech G533", [0x07, 0x01], G533_CURVE)),
        0x0AC4 => Some(("Logitech G535", [0x05, 0x0D], G535_CURVE)),
        0x0A5C | 0x0A89 | 0x0A5B | 0x0A87 | 0x0AB5 | 0x0AFE | 0x0B1F => {
            Some(("Logitech G633/G733/G933", [0x08, 0x0A], G633_CURVE))
        }
        0x0AA7 | 0x0AAA | 0x0ABA | 0x0AFB | 0x0AFC => {
            Some(("Logitech G PRO Wireless", [0x06, 0x0D], GPRO_CURVE))
        }
        _ => None,
    }
}

fn poll_voltage_headset(
    dev: &LogicalHidDevice,
    ch: &HidDeviceInfo,
    default_name: &str,
    cmd: [u8; 2],
    curve: &[(u16, u8)],
) -> DriverReading {
    let req = pad(&[0x11, 0xFF, cmd[0], cmd[1]], 20);
    let model = dev.display_name(default_name);
    let res = hid_exchange(ch, &req, 450, |f| {
        if f.len() < 7 || f[0] != 0x11 {
            return None;
        }
        if f[2] == 0xFF && f[3] == cmd[0] && f[4] == cmd[1] {
            return Some(None);
        }
        if f[2] != cmd[0] || f[3] != cmd[1] {
            return None;
        }
        let mv = ((f[4] as u16) << 8) | (f[5] as u16);
        let min_mv = curve.last().map(|x| x.0).unwrap_or(3300);
        if mv < min_mv {
            return Some(None);
        }
        Some(Some((from_voltage(mv, curve), f[6] == 0x03)))
    });

    match res {
        Some(Some((pct, chg))) => DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Headset,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: Some(pct),
            charging: chg,
            asleep_or_off: false,
            detail: if chg {
                format!("Logitech Lightspeed (Carregando) — {}%", pct)
            } else {
                format!("Logitech Lightspeed — {}%", pct)
            },
            driver_name: "logitech-headset",
        },
        _ => DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Headset,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: None,
            charging: false,
            asleep_or_off: true,
            detail: "Headset desligado / fora de alcance".into(),
            driver_name: "logitech-headset",
        },
    }
}

fn poll_logitech_f2(dev: &LogicalHidDevice, ch: &HidDeviceInfo, name: &str) -> DriverReading {
    const HEADER: [u8; 16] = [
        0xF2, 0x01, 0x05, 0x1E, 0xFA, 0x82, 0x40, 0xCE, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x00,
    ];
    let make_req = |index: u8, func: u8, params: &[u8]| -> Vec<u8> {
        let mut r = Vec::with_capacity(18 + params.len());
        r.extend_from_slice(&HEADER);
        r.push(index);
        r.push((func << 4) | SOFTWARE_ID);
        r.extend_from_slice(params);
        r
    };
    let call_f2 = |index: u8, func: u8, params: &[u8]| -> Option<Vec<u8>> {
        let req = make_req(index, func, params);
        let fnsw = (func << 4) | SOFTWARE_ID;
        hid_exchange(ch, &req, 700, |f| {
            if f.len() < 20 || f[0] != 0xF2 || f[1] != 0x00 {
                return None;
            }
            let m = &f[16..];
            if m[0] == index && m[1] == fnsw {
                return Some(Some(m[2..].to_vec()));
            }
            if m[0] == 0xFF && m[1] == index && m[2] == fnsw {
                return Some(None);
            }
            None
        })?
    };

    if let Some(feat) = call_f2(0x00, 0, &[0x01, 0x04]) {
        if let Some(&idx) = feat.first() {
            if idx != 0 {
                if let Some(bat) = call_f2(idx, 0, &[]) {
                    if bat.len() >= 3 && (1..=100).contains(&bat[0]) {
                        let pct = bat[0];
                        let chg = bat[2] == 1 || bat[2] == 2;
                        return DriverReading {
                            id: dev.id.clone(),
                            kind: PeripheralKind::Headset,
                            model_name: name.into(),
                            connection: ConnectionMode::Wireless24G,
                            percentage: Some(pct),
                            charging: chg,
                            asleep_or_off: false,
                            detail: if chg {
                                format!("Lightspeed (Carregando) — {}%", pct)
                            } else {
                                format!("Lightspeed — {}%", pct)
                            },
                            driver_name: "logitech-f2",
                        };
                    }
                }
            }
        }
    }

    DriverReading {
        id: dev.id.clone(),
        kind: PeripheralKind::Headset,
        model_name: name.into(),
        connection: ConnectionMode::Wireless24G,
        percentage: None,
        charging: false,
        asleep_or_off: true,
        detail: "Headset desligado".into(),
        driver_name: "logitech-f2",
    }
}

fn poll_centurion_headset(dev: &LogicalHidDevice, ch: &HidDeviceInfo) -> DriverReading {
    let is_g325 = dev.product_id == 0x0B21;
    let model = dev.display_name(if is_g325 {
        "Logitech G325"
    } else {
        "Logitech G PRO X 2"
    });

    let res = if is_g325 {
        let req = pad(&[0x50, 0x23, 0x0B, 0x00, 0x03, 0x1A, 0x00, 0x03, 0x00, 0x07, 0x0A], 64);
        hid_exchange(ch, &req, 600, |f| {
            if f.len() >= 14
                && f[0] == 0x50
                && f[1] == 0x23
                && f[2] == 0x0B
                && f[5] == 0x10
                && f[9] == 0x07
                && (1..=100).contains(&f[12])
            {
                Some(Some((f[12], f[13] == 0x02)))
            } else {
                None
            }
        })
    } else {
        let req = pad(&[0x51, 0x08, 0x00, 0x03, 0x1A, 0x00, 0x03, 0x00, 0x04, 0x0A], 64);
        hid_exchange(ch, &req, 600, |f| {
            if f.len() < 13 || f[0] != 0x51 {
                return None;
            }
            if f[1] == 0x05 && f[6] == 0x00 {
                return Some(None);
            }
            if f[1] == 0x0B && f[8] == 0x04 && (1..=100).contains(&f[10]) {
                return Some(Some((f[10], f[12] == 0x02)));
            }
            None
        })
    };

    match res {
        Some(Some((pct, chg))) => DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Headset,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: Some(pct),
            charging: chg,
            asleep_or_off: false,
            detail: if chg {
                format!("Logitech Lightspeed (Carregando) — {}%", pct)
            } else {
                format!("Logitech Lightspeed — {}%", pct)
            },
            driver_name: "logitech-centurion",
        },
        _ => DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Headset,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: None,
            charging: false,
            asleep_or_off: true,
            detail: "Headset desligado".into(),
            driver_name: "logitech-centurion",
        },
    }
}

fn poll_astro_a50_gen4(dev: &LogicalHidDevice, ch: &HidDeviceInfo) -> DriverReading {
    let model = dev.display_name("Astro A50 Gen 4");
    let link_req = pad(&[0x02, 0x54, 0x00], 64);
    let linked = hid_exchange(ch, &link_req, 500, |f| {
        if f.len() >= 4 && f[0] == 0x02 && f[1] == 0x02 {
            Some((f[3] & 0x02) != 0)
        } else {
            None
        }
    })
    .unwrap_or(false);

    if linked {
        let bat_req = pad(&[0x02, 0x7C, 0x00], 64);
        if let Some((pct, chg)) = hid_exchange(ch, &bat_req, 500, |f| {
            if f.len() >= 4 && f[0] == 0x02 && f[1] == 0x02 {
                let p = f[3] & 0x7F;
                if p > 3 && p <= 100 {
                    return Some((p, (f[3] & 0x80) != 0));
                }
            }
            None
        }) {
            return DriverReading {
                id: dev.id.clone(),
                kind: PeripheralKind::Headset,
                model_name: model,
                connection: ConnectionMode::Wireless24G,
                percentage: Some(pct),
                charging: chg,
                asleep_or_off: false,
                detail: if chg {
                    format!("Astro Base (Carregando) — {}%", pct)
                } else {
                    format!("Astro Base — {}%", pct)
                },
                driver_name: "astro-a50",
            };
        }
    }

    DriverReading {
        id: dev.id.clone(),
        kind: PeripheralKind::Headset,
        model_name: model,
        connection: ConnectionMode::Wireless24G,
        percentage: None,
        charging: false,
        asleep_or_off: true,
        detail: "Astro A50 desligado".into(),
        driver_name: "astro-a50",
    }
}

fn poll_astro_a50_gen5(dev: &LogicalHidDevice, ch: &HidDeviceInfo) -> DriverReading {
    let model = dev.display_name("Astro A50 Gen 5");
    let req = pad(&[0x02, 0x0C, 0x03, 0x00, 0x06, 0x0C], 64);
    if let Some((pct, chg)) = hid_exchange(ch, &req, 600, |f| {
        if f.len() >= 9 && f[0] == 0x02 && f[1] == 0x0C && f[4] == 0x06 && f[6] <= 100 {
            Some((f[6], f[8] != 0))
        } else {
            None
        }
    }) {
        return DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Headset,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: Some(pct),
            charging: chg,
            asleep_or_off: false,
            detail: if chg {
                format!("Astro A50 Base (Carregando) — {}%", pct)
            } else {
                format!("Astro A50 Base — {}%", pct)
            },
            driver_name: "astro-a50-gen5",
        };
    }

    DriverReading {
        id: dev.id.clone(),
        kind: PeripheralKind::Headset,
        model_name: model,
        connection: ConnectionMode::Wireless24G,
        percentage: None,
        charging: false,
        asleep_or_off: true,
        detail: "Astro A50 desligado".into(),
        driver_name: "astro-a50-gen5",
    }
}
