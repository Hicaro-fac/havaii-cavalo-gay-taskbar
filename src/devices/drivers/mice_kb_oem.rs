use std::collections::HashMap;
use std::thread;
use std::time::{Duration, Instant};

use crate::devices::drivers::{DriverReading, infer_hid_kind, pad};
use crate::devices::hid_win::{
    HidDeviceInfo, HidHandle, LogicalHidDevice, hid_exchange, hid_feature_exchange, hidapi_slice,
};
use crate::devices::{ConnectionMode, PeripheralKind, PeripheralState};

pub fn try_poll(
    dev: &LogicalHidDevice,
    previous_by_id: &HashMap<String, PeripheralState>,
) -> Option<DriverReading> {
    // 1. Sinowealth / Attack Shark R5 Ultra / LAMZU / Glorious / WLmouse / MCHOSE A5
    if let Some(r) = try_sinowealth(dev, previous_by_id) {
        return Some(r);
    }

    // 2. Beken OEM 2.4G receivers (1D57:FA60/FA61/FA55/FA65/2015 — Attack Shark X3/X6/X11/R1/V3 Pro/V6, Delux M900 Pro, Inphic, IO Nova SE, ARDOR Fury V2)
    if let Some(r) = try_beken(dev, previous_by_id) {
        return Some(r);
    }

    // 3. Compx 2.4G Keyboards (3554:FA09 AULA F87/F99/Lingbao K98/MCHOSE G75, 41E4:2001/2004 MCHOSE K87/G98 Pro, VGN, HATOR)
    if let Some(r) = try_compx_kb(dev) {
        return Some(r);
    }

    // 4. Kysona / VXE / ATK / Pulsar / HATOR / VGN / G-Wolves / Endgame Gear XM2we / iRocks / Redragon M719/M901/M913 / VSG
    if let Some(r) = try_kysona(dev, previous_by_id) {
        return Some(r);
    }

    // 5. GearHub / YICHIP / MicLink / Rongyuan (3151:* + 48 MonsGeek/MSI/Trust/VGN dongles)
    if let Some(r) = try_gearhub(dev) {
        return Some(r);
    }

    // 6. CHERRY XTRFY K63W (046A:0144) & Akko / Telink / Wobkey / CHERRY MX 3.0S (0xFF1C:0x0092)
    if let Some(r) = try_cherry_or_akko(dev) {
        return Some(r);
    }

    // 7. ATK Holtek (373B:10F0/10F1/1178) & ATK BitMouse (373B 0xFF05:01)
    if let Some(r) = try_atk_holtek_or_bitmouse(dev) {
        return Some(r);
    }

    // 8. MCHOSE RealTek XOR 0xFF mice & MCHOSE V9 Turbo+ headset
    if let Some(r) = try_mchose_mouse_or_v9(dev, previous_by_id) {
        return Some(r);
    }

    // 9. YJX mice (A8A4..A8A6, 249A, MCHOSE G3A, VGN YJX)
    if let Some(r) = try_yjx(dev) {
        return Some(r);
    }

    // 10. Rapoo VT Gen 2 mice (24AE:1413/1417/14A9/4613)
    if let Some(r) = try_rapoo(dev, previous_by_id) {
        return Some(r);
    }

    // 11. Darmoshark M3 (248A:FF10..FF31 on 0x008C:0x01)
    if let Some(r) = try_darmoshark_m3(dev) {
        return Some(r);
    }

    // 12. BY Tech mice (372E with 0xFF00:01 + 0xFF06)
    if let Some(r) = try_bytech(dev) {
        return Some(r);
    }

    // 13. Bloody / A4Tech (1956 with 0xFF02:01 + 0xFF01:01)
    if let Some(r) = try_bloody(dev) {
        return Some(r);
    }

    // 14. ELECOM BlueLED Bluetooth mouse (056E:00E5 via HidD_GetInputReport)
    if let Some(r) = try_elecom(dev) {
        return Some(r);
    }

    None
}

// ============================================================================
// 1. Sinowealth / Attack Shark R5 Ultra / LAMZU / Glorious / WLmouse / MCHOSE A5
// ============================================================================
fn try_sinowealth(
    dev: &LogicalHidDevice,
    previous_by_id: &HashMap<String, PeripheralState>,
) -> Option<DriverReading> {
    let is_r5_ultra = dev.vendor_id == 0x373E && matches!(dev.product_id, 0x0046 | 0x0047);
    let is_glorious = dev.vendor_id == 0x258A
        && matches!(
            dev.product_id,
            0x2011 | 0x2022 | 0x2013 | 0x2024 | 0x2012 | 0x2023 | 0x2014 | 0x2025
        );
    let is_wlmouse = dev.vendor_id == 0x36A7;
    let is_layout_vendor = matches!(dev.vendor_id, 0x373E | 0x37B0 | 0x2023)
        && dev.channels.iter().any(|c| c.usage_page == 0xFFA0)
        && dev.channels.iter().any(|c| c.usage_page == 0xFFFF);

    if !(is_r5_ultra || is_glorious || is_wlmouse || is_layout_vendor) {
        return None;
    }

    let mut candidates: Vec<&HidDeviceInfo> = dev
        .channels
        .iter()
        .filter(|c| {
            c.feature_len >= 65
                && (c.usage_page == 0xFFFF
                    || (is_glorious && c.interface_num == Some(2))
                    || (is_r5_ultra && c.usage_page >= 0xFF00))
        })
        .collect();

    if candidates.is_empty() {
        return None;
    }

    candidates.sort_by_key(|c| {
        (
            !(c.usage_page == 0xFFFF && c.usage == 0x0000),
            !(c.interface_num == Some(2)),
            !(c.usage_page == 0xFFFF),
        )
    });

    let is_wired = (is_r5_ultra && dev.product_id == 0x0046)
        || (is_glorious && matches!(dev.product_id, 0x2011 | 0x2012 | 0x2013 | 0x2014));
    let conn = if is_wired {
        ConnectionMode::Usb
    } else {
        ConnectionMode::Wireless24G
    };

    let model = if is_r5_ultra {
        "Attack Shark R5 Ultra".to_string()
    } else if is_glorious {
        dev.display_name("Glorious Wireless Mouse")
    } else if is_wlmouse {
        dev.display_name("WLmouse Wireless")
    } else if dev.vendor_id == 0x2023 {
        dev.display_name("MCHOSE A5 Wireless")
    } else {
        dev.display_name("LAMZU / Attack Shark Mouse")
    };

    let stable_id = if is_r5_ultra {
        "attack_shark:r5_ultra".to_string()
    } else {
        dev.id.clone()
    };

    let prev = previous_by_id.get(&stable_id);

    for ch in candidates {
        let len = (ch.feature_len as usize).max(65);
        let handle = match HidHandle::open_feature(&ch.path) {
            Some(h) => h,
            None => continue,
        };
        let mut req = vec![0u8; len];
        req[..7].copy_from_slice(&[0x00, 0x00, 0x00, 0x02, 0x02, 0x00, 0x83]);
        if !handle.set_feature(&req) {
            continue;
        }
        for attempt in 0..5 {
            thread::sleep(Duration::from_millis(if attempt == 0 { 30 } else { 40 }));
            let mut resp = vec![0u8; len];
            resp[0] = 0x00;
            if !handle.get_feature(&mut resp) {
                continue;
            }
            if resp[1] == 0xA4 {
                // Mouse entered wireless sleep — preserve last valid reading cleanly
                let last_pct = prev.and_then(|p| p.percentage);
                return Some(DriverReading {
                    id: stable_id,
                    kind: PeripheralKind::Mouse,
                    model_name: model,
                    connection: conn,
                    percentage: last_pct,
                    charging: false,
                    asleep_or_off: last_pct.is_none(),
                    detail: match last_pct {
                        Some(p) => format!("Em repouso (2.4GHz) — última leitura: {}%", p),
                        None => "Conectado em repouso (mova o mouse para atualizar)".into(),
                    },
                    driver_name: "sinowealth",
                });
            }
            if resp[1] == 0xA3 {
                continue;
            }
            let mchose_ok = dev.vendor_id == 0x2023 && (1..=100).contains(&resp[8]);
            let status_ok = resp[1] == 0xA1
                || (resp[1] == 0xA2 && is_wlmouse)
                || mchose_ok;
            if status_ok && resp[6] == 0x83 && resp[8] <= 100 {
                let mut pct = resp[8];
                let chg = resp[7] == 1 || (is_wired && pct < 100);
                // Filter transient wireless link-blink 0% glitches
                if pct == 0 && !is_wired {
                    if let Some(lp) = prev.and_then(|p| p.percentage).filter(|&p| p > 5) {
                        pct = lp;
                    } else {
                        continue;
                    }
                }
                let detail = if is_wired {
                    if chg {
                        format!("USB-C (Carregando) — {}%", pct)
                    } else if pct == 100 {
                        "USB-C (Carga completa) — 100%".into()
                    } else {
                        format!("USB-C — {}%", pct)
                    }
                } else if chg {
                    format!("2.4GHz (Carregando) — {}%", pct)
                } else {
                    format!("2.4GHz Wireless — {}%", pct)
                };
                return Some(DriverReading {
                    id: stable_id,
                    kind: PeripheralKind::Mouse,
                    model_name: model,
                    connection: conn,
                    percentage: Some(pct),
                    charging: chg,
                    asleep_or_off: false,
                    detail,
                    driver_name: "sinowealth",
                });
            }
        }
    }

    let last_pct = prev.and_then(|p| p.percentage);
    Some(DriverReading {
        id: stable_id,
        kind: PeripheralKind::Mouse,
        model_name: model,
        connection: conn,
        percentage: last_pct,
        charging: is_wired,
        asleep_or_off: last_pct.is_none() && !is_wired,
        detail: if is_wired {
            "Conectado via USB-C (aguardando leitura)".into()
        } else {
            "Dongle 2.4GHz conectado (mouse em repouso)".into()
        },
        driver_name: "sinowealth",
    })
}

// ============================================================================
// 2. Beken OEM 2.4G Receivers (1D57:FA60/FA61/FA55/FA65/2015)
// ============================================================================
fn try_beken(
    dev: &LogicalHidDevice,
    previous_by_id: &HashMap<String, PeripheralState>,
) -> Option<DriverReading> {
    if dev.vendor_id != 0x1D57
        || !matches!(dev.product_id, 0xFA60 | 0xFA61 | 0xFA55 | 0xFA65 | 0x2015)
    {
        return None;
    }
    let mut channels: Vec<&HidDeviceInfo> = dev
        .channels
        .iter()
        .filter(|c| c.usage_page != 0x01 && c.usage_page != 0x0C && c.input_len >= 5)
        .collect();
    if channels.is_empty() {
        return None;
    }
    channels.sort_by_key(|c| c.usage_page != 0x000A);
    let model = dev.display_name("Attack Shark / Delux Wireless Mouse");

    let parse_beken = |f: &[u8], pid: u16| -> Option<(u8, bool)> {
        if f.len() < 5 || f[0] != 0x03 {
            return None;
        }
        // ARDOR GAMING Fury V2 (model 0x00)
        if f[1] == 0x00
            && f[2] == 0x40
            && matches!(f[3], 0x13 | 0x33 | 0x73 | 0xF3 | 0x17 | 0x37 | 0x77 | 0xF7)
        {
            let cap = match f[3] >> 4 {
                0x1 => 25,
                0x3 => 50,
                0x7 => 75,
                _ => 100,
            };
            return Some((cap, false));
        }
        if (f[2] != 0x40 && f[2] != 0x41) || f[4] > 100 {
            return None;
        }
        let mut lvl = f[4];
        if matches!(pid, 0xFA60 | 0xFA61) && f[1] == 0x10 && lvl <= 10 {
            lvl *= 10;
        }
        if pid == 0xFA65 && f[3] == 0x02 {
            return Some((100, false));
        }
        if lvl < 1 {
            return None;
        }
        Some((lvl, f[3] == 0x03))
    };

    for ch in channels {
        let handle = match HidHandle::open_read_overlapped(&ch.path) {
            Some(h) => h,
            None => continue,
        };
        let mut buf = vec![0u8; (ch.input_len as usize).max(32)];
        let mut frames: Vec<(u8, bool)> = Vec::new();
        // Beken broadcasts every ~2s; listen up to 2.4s (short enough to stay snappy)
        let deadline = Instant::now() + Duration::from_millis(2400);
        while Instant::now() < deadline {
            if let Some(n) = handle.read_timeout(&mut buf, 100) {
                if let Some(r) = parse_beken(&buf[..n], dev.product_id) {
                    if let Some(&prev_f) = frames.last() {
                        if prev_f == r {
                            return Some(DriverReading {
                                id: dev.id.clone(),
                                kind: PeripheralKind::Mouse,
                                model_name: model,
                                connection: if dev.product_id == 0x2015 {
                                    ConnectionMode::Usb
                                } else {
                                    ConnectionMode::Wireless24G
                                },
                                percentage: Some(r.0),
                                charging: r.1,
                                asleep_or_off: false,
                                detail: if r.1 {
                                    format!("2.4GHz Beken (Carregando) — {}%", r.0)
                                } else {
                                    format!("2.4GHz Wireless — {}%", r.0)
                                },
                                driver_name: "beken",
                            });
                        }
                    }
                    frames.push(r);
                    // Non-100% single frame is immediately trustworthy
                    if r.0 < 100 || r.1 {
                        return Some(DriverReading {
                            id: dev.id.clone(),
                            kind: PeripheralKind::Mouse,
                            model_name: model,
                            connection: ConnectionMode::Wireless24G,
                            percentage: Some(r.0),
                            charging: r.1,
                            asleep_or_off: false,
                            detail: if r.1 {
                                format!("2.4GHz Beken (Carregando) — {}%", r.0)
                            } else {
                                format!("2.4GHz Wireless — {}%", r.0)
                            },
                            driver_name: "beken",
                        });
                    }
                }
            }
        }
    }

    // Preserve previous battery if mouse is temporarily idle
    if let Some(prev) = previous_by_id.get(&dev.id).filter(|p| p.percentage.is_some()) {
        return Some(DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Mouse,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: prev.percentage,
            charging: false,
            asleep_or_off: false,
            detail: format!("2.4GHz (última leitura: {}%)", prev.percentage.unwrap()),
            driver_name: "beken",
        });
    }

    Some(DriverReading {
        id: dev.id.clone(),
        kind: PeripheralKind::Mouse,
        model_name: model,
        connection: ConnectionMode::Wireless24G,
        percentage: None,
        charging: false,
        asleep_or_off: true,
        detail: "Mouse 2.4GHz em repouso".into(),
        driver_name: "beken",
    })
}

// ============================================================================
// 3. Compx 2.4G Keyboards (3554:FA09, 41E4:2001/2004, VGN, HATOR)
// ============================================================================
fn is_compx_kb_device(dev: &LogicalHidDevice) -> bool {
    matches!(
        dev.vid_pid(),
        (0x3554, 0xFA09)
            | (0x41E4, 0x2001)
            | (0x41E4, 0x2004)
            | (0x391D, 0x2A01)
            | (0x391D, 0x2A02)
            | (0x258A, 0x027B)
            | (0x258A, 0x024F)
            | (0x258A, 0x027F)
            | (0x379A, 0xA006)
    )
}

fn compx_kb_frame(cmd: u8, arg: u8) -> [u8; 20] {
    let mut f = [0u8; 20];
    f[0] = 0x13;
    f[1] = cmd;
    f[2] = arg;
    let sum: u32 = f[..19].iter().map(|&b| b as u32).sum();
    f[19] = (sum & 0xFF) as u8;
    f
}

fn try_compx_kb(dev: &LogicalHidDevice) -> Option<DriverReading> {
    if !is_compx_kb_device(dev) {
        return None;
    }
    let ch = dev
        .find_channel(0xFF02, Some(0x0002))
        .or_else(|| dev.find_channel(0xFF02, None))?;
    let handle = HidHandle::open_rw_overlapped(&ch.path)?;
    let in_len = (ch.input_len as usize).max(20);
    let out_len = (ch.output_len as usize).max(20);
    handle.drain_input(in_len);

    let reqs = [
        compx_kb_frame(0x05, 0x01),
        compx_kb_frame(0x4A, 0x01),
        compx_kb_frame(0x4A, 0x00),
    ];

    let parse = |f: &[u8]| -> Option<Result<(u8, bool), bool>> {
        if f.len() < 20 || f[0] != 0x13 {
            return None;
        }
        let sum: u32 = f[..19].iter().map(|&b| b as u32).sum();
        if (sum & 0xFF) as u8 != f[19] {
            return None;
        }
        if (f[1] & 0x7F) == 0x4A && f[2] == 0x01 && f[3] == 0x00 && f[4] == 0x02 {
            let lvl = f[5];
            let fl = f[6];
            if (1..=100).contains(&lvl) {
                return Some(Ok((lvl, (fl & 0xF0) != 0 && (fl & 0x0F) == 0)));
            }
        } else if f[1] == 0x0A && f[2] == 0x01 && f[4] == 0x04 && f[5] == 0x05 {
            let lvl = f[6];
            let fl = f[7];
            if (1..=100).contains(&lvl) {
                return Some(Ok((lvl, (fl & 0xF0) != 0 && (fl & 0x0F) == 0)));
            }
        } else if f[1] == 0x0A && f[2] == 0x01 && f[4] == 0x04 && f[5] == 0x02 && f[6] == 0x00 {
            return Some(Err(true)); // offline
        }
        None
    };

    // Pass 1: standard WriteFile; Pass 2: HidD_SetOutputReport (AULA F87 Pro needs this on battery!)
    for use_control in [false, true] {
        for r in &reqs {
            if use_control {
                let mut out = vec![0u8; out_len];
                out[..20].copy_from_slice(r);
                let _ = handle.set_output_report(&out);
            } else {
                let _ = handle.write_padded(r, out_len, 150);
            }
        }
        let mut buf = vec![0u8; in_len];
        let deadline = Instant::now() + Duration::from_millis(650);
        while Instant::now() < deadline {
            if let Some(n) = handle.read_timeout(&mut buf, 70) {
                if let Some(res) = parse(&buf[..n]) {
                    let model = dev.display_name("Wireless 2.4G Keyboard");
                    return match res {
                        Ok((pct, chg)) => Some(DriverReading {
                            id: dev.id.clone(),
                            kind: PeripheralKind::Keyboard,
                            model_name: model,
                            connection: ConnectionMode::Wireless24G,
                            percentage: Some(pct),
                            charging: chg,
                            asleep_or_off: false,
                            detail: if chg {
                                format!("2.4GHz Wireless (Carregando) — {}%", pct)
                            } else {
                                format!("2.4GHz Wireless — {}%", pct)
                            },
                            driver_name: "compx-kb",
                        }),
                        Err(_) => Some(DriverReading {
                            id: dev.id.clone(),
                            kind: PeripheralKind::Keyboard,
                            model_name: model,
                            connection: ConnectionMode::Wireless24G,
                            percentage: None,
                            charging: false,
                            asleep_or_off: true,
                            detail: "Teclado desligado / em repouso".into(),
                            driver_name: "compx-kb",
                        }),
                    };
                }
            }
        }
    }

    // 3554:FA09 can also carry a VXE/Compx mouse — fall through to Kysona if KB didn't reply!
    if dev.vid_pid() == (0x3554, 0xFA09) {
        return None;
    }

    Some(DriverReading {
        id: dev.id.clone(),
        kind: PeripheralKind::Keyboard,
        model_name: dev.display_name("Wireless 2.4G Keyboard"),
        connection: ConnectionMode::Wireless24G,
        percentage: None,
        charging: false,
        asleep_or_off: true,
        detail: "Teclado 2.4GHz em repouso".into(),
        driver_name: "compx-kb",
    })
}

// ============================================================================
// 4. Kysona / VXE / ATK / Pulsar / HATOR / VGN / G-Wolves / Endgame / Redragon
// ============================================================================
fn try_kysona(
    dev: &LogicalHidDevice,
    previous_by_id: &HashMap<String, PeripheralState>,
) -> Option<DriverReading> {
    const STATUS_REQ: [u8; 17] = [
        0x08, 0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x4A,
    ];
    const BAT_REQ: [u8; 17] = [
        0x08, 0x04, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x49,
    ];

    let has_ff02_02 = dev.has_collection(0xFF02, 0x0002);
    let has_compx_layout = has_ff02_02 && dev.has_collection(0xFF04, 0x0002);
    let answer_ch = dev.find_channel(0xFF01, None);

    let vgn_compx = dev.vendor_id == 0x391D
        && matches!(
            dev.product_id,
            0x1005
                | 0x1A05
                | 0x101D
                | 0x1A1A
                | 0x1032
                | 0x102D
                | 0x1034
                | 0x1A2F
                | 0x1035
                | 0x1A30
                | 0x1036
                | 0x1A31
                | 0x1038
                | 0x1A32
                | 0x1039
                | 0x1A33
        );
    let other_brand = matches!(
        dev.vid_pid(),
        (0x3710, 0x5406)
            | (0x3710, 0x3414)
            | (0x3710, 0x3510)
            | (0x3710, 0x3527)
            | (0x3710, 0x5504)
            | (0x3710, 0x7507)
            | (0x33E4, 0x3854)
            | (0x3367, 0x1961)
            | (0x14A5, 0xC009)
            | (0x14A5, 0xC010)
    );

    let matched = (vgn_compx && has_ff02_02)
        || (other_brand && has_ff02_02)
        || (dev.vendor_id == 0x3554 && dev.find_channel(0xFF02, None).is_some())
        || (matches!(dev.vendor_id, 0x373B | 0x25A7 | 0x260D | 0x379A) && has_compx_layout)
        || (dev.vendor_id == 0x25A7 && has_ff02_02 && answer_ch.is_some());

    if !matched {
        return None;
    }

    let cmd_ch = dev
        .find_channel(0xFF02, Some(0x0002))
        .or_else(|| dev.find_channel(0xFF02, None))?;

    // CRITICAL SAFETY GUARD: Redragon Azure K652 2.4G dongle (25A7:FA70) has feature_len == 8 and output_len == 0!
    // Skip Kysona 17-byte protocol if the command channel cannot even accept a 17-byte output or feature report.
    if cmd_ch.output_len < 17 && cmd_ch.feature_len < 17 {
        return None;
    }

    let tenths = dev.vendor_id == 0x25A7 && matches!(dev.product_id, 0xFA3F | 0xFA07 | 0xFA08);
    let model = dev.display_name("VXE / Kysona / Pulsar Mouse");

    let parse_bat = |arr: &[u8]| -> Option<(u8, bool)> {
        if arr.len() < 8 || arr[1] != 0x04 {
            return None;
        }
        if arr[0] == 0x08 {
            let mut cap = arr[6];
            if cap == 0 || cap > 100 {
                return None;
            }
            if tenths && cap <= 10 {
                cap *= 10;
            }
            return Some((cap, cap < 100 && arr[7] == 1));
        }
        if arr[0] == 0x09 {
            let mut cap = arr[6] & 0x7F;
            if (tenths || arr[5] == 0x01 || arr[4] == 0x0A) && cap <= 10 {
                cap *= 10;
            }
            if cap == 0 || cap > 100 {
                return None;
            }
            return Some((cap, cap < 100 && (arr[7] != 0 || (arr[6] & 0x80) != 0)));
        }
        None
    };

    let parse_status = |arr: &[u8]| -> Option<bool> {
        if arr.len() < 17 || (arr[0] != 0x08 && arr[0] != 0x09) || arr[1] != 0x03 || arr[6] > 1 {
            return None;
        }
        let sum: u32 = arr[..16].iter().map(|&b| b as u32).sum();
        if ((0x55u32.wrapping_sub(sum)) & 0xFF) as u8 != arr[16] {
            return None;
        }
        Some(arr[6] == 1)
    };

    // Method A: Direct input/output on 0xFF02
    if cmd_ch.input_len >= 17 && cmd_ch.output_len >= 17 {
        if let Some(h) = HidHandle::open_rw_overlapped(&cmd_ch.path) {
            h.drain_input(cmd_ch.input_len as usize);
            let mut buf = vec![0u8; (cmd_ch.input_len as usize).max(17)];
            let mut asleep = false;
            for attempt in 0..3 {
                let _ = h.write_padded(&STATUS_REQ, cmd_ch.output_len as usize, 150);
                if attempt > 0 {
                    let _ = h.write_padded(&BAT_REQ, cmd_ch.output_len as usize, 150);
                }
                let end = Instant::now() + Duration::from_millis(350);
                while Instant::now() < end {
                    if let Some(n) = h.read_timeout(&mut buf, 70) {
                        if let Some((pct, chg)) = parse_bat(&buf[..n]) {
                            return Some(DriverReading {
                                id: dev.id.clone(),
                                kind: infer_hid_kind(dev, PeripheralKind::Mouse),
                                model_name: model,
                                connection: ConnectionMode::Wireless24G,
                                percentage: Some(pct),
                                charging: chg,
                                asleep_or_off: false,
                                detail: if chg {
                                    format!("2.4GHz Wireless (Carregando) — {}%", pct)
                                } else {
                                    format!("2.4GHz Wireless — {}%", pct)
                                },
                                driver_name: "kysona",
                            });
                        }
                        if let Some(conn) = parse_status(&buf[..n]) {
                            if conn {
                                let _ = h.write_padded(&BAT_REQ, cmd_ch.output_len as usize, 150);
                            } else {
                                asleep = true;
                            }
                        }
                    }
                }
            }
            if asleep {
                let prev_pct = previous_by_id.get(&dev.id).and_then(|p| p.percentage);
                return Some(DriverReading {
                    id: dev.id.clone(),
                    kind: infer_hid_kind(dev, PeripheralKind::Mouse),
                    model_name: model,
                    connection: ConnectionMode::Wireless24G,
                    percentage: prev_pct,
                    charging: false,
                    asleep_or_off: prev_pct.is_none(),
                    detail: match prev_pct {
                        Some(p) => format!("Em repouso (2.4GHz) — última leitura: {}%", p),
                        None => "Mouse em repouso".into(),
                    },
                    driver_name: "kysona",
                });
            }
        }
    }

    // Method B: Split-channel (Redragon M719/M913/VSG/XM2we/iRocks: send feature 8 on FF02, read report 9 on FF01)
    if let Some(ans) = answer_ch {
        if ans.input_len >= 8 {
            if let (Some(out_h), Some(in_h)) = (
                HidHandle::open_feature(&cmd_ch.path),
                HidHandle::open_read_overlapped(&ans.path),
            ) {
                in_h.drain_input(ans.input_len as usize);
                let _ = out_h.set_feature(&BAT_REQ);
                let mut buf = vec![0u8; (ans.input_len as usize).max(17)];
                let end = Instant::now() + Duration::from_millis(700);
                while Instant::now() < end {
                    if let Some(n) = in_h.read_timeout(&mut buf, 70) {
                        if let Some((pct, chg)) = parse_bat(&buf[..n]) {
                            return Some(DriverReading {
                                id: dev.id.clone(),
                                kind: PeripheralKind::Mouse,
                                model_name: model,
                                connection: ConnectionMode::Wireless24G,
                                percentage: Some(pct),
                                charging: chg,
                                asleep_or_off: false,
                                detail: format!("2.4GHz Wireless — {}%", pct),
                                driver_name: "kysona-split",
                            });
                        }
                    }
                }
            }
        }
    }

    // Method C: Feature-only (25A7:FA07 / FA7C)
    if cmd_ch.feature_len >= 17 {
        if let Some((pct, chg)) =
            hid_feature_exchange(cmd_ch, Some(&BAT_REQ), 0x08, 17, 120, 4, |f| {
                if f.len() >= 17 && f[..17] == BAT_REQ {
                    None
                } else {
                    parse_bat(f)
                }
            })
        {
            return Some(DriverReading {
                id: dev.id.clone(),
                kind: PeripheralKind::Mouse,
                model_name: model,
                connection: ConnectionMode::Wireless24G,
                percentage: Some(pct),
                charging: chg,
                asleep_or_off: false,
                detail: format!("2.4GHz Wireless — {}%", pct),
                driver_name: "kysona-feature",
            });
        }
    }

    let prev_pct = previous_by_id.get(&dev.id).and_then(|p| p.percentage);
    Some(DriverReading {
        id: dev.id.clone(),
        kind: infer_hid_kind(dev, PeripheralKind::Mouse),
        model_name: model,
        connection: ConnectionMode::Wireless24G,
        percentage: prev_pct,
        charging: false,
        asleep_or_off: prev_pct.is_none(),
        detail: "Dongle 2.4GHz conectado (em repouso)".into(),
        driver_name: "kysona",
    })
}

// ============================================================================
// 5. GearHub / YICHIP / MicLink / Rongyuan (3151:* + 48 MonsGeek/VGN/MSI/Trust)
// ============================================================================
fn is_gearhub_dongle(vid: u16, pid: u16) -> bool {
    matches!(
        (vid, pid),
        (0x0DB0, 0x197E)
            | (0x0DB0, 0x8E9A)
            | (0x145F, 0x0376)
            | (0x145F, 0x038D)
            | (0x25AA, 0x2008)
            | (0x25AA, 0x4008)
            | (0x25AA, 0x4018)
            | (0x342D, 0xE3E0)
            | (0x342D, 0xE3E1)
            | (0x342D, 0xE3E2)
            | (0x342D, 0xE3E6)
            | (0x342D, 0xE3E7)
            | (0x342D, 0xE3E8)
            | (0x342D, 0xE3F5)
            | (0x342D, 0xE3F6)
            | (0x342D, 0xE3F7)
            | (0x342D, 0xE3FB)
            | (0x342D, 0xE3FC)
            | (0x342D, 0xE3FD)
            | (0x347A, 0xA302)
            | (0x347A, 0xA305)
            | (0x379A, 0x1804)
            | (0x379A, 0x1807)
            | (0x38A9, 0x0002)
            | (0x374A, 0xA205)
            | (0x374A, 0xA217)
            | (0x374A, 0xA220)
            | (0x374A, 0xA223)
            | (0x374A, 0xA226)
            | (0x374A, 0xA229)
            | (0x374A, 0xA234)
            | (0x374A, 0xA237)
            | (0x374A, 0xA251)
            | (0x374A, 0xA263)
            | (0x374A, 0xA268)
            | (0x374A, 0xA311)
            | (0x374A, 0xA314)
            | (0x374A, 0xA319)
            | (0x374A, 0xA322)
            | (0x374A, 0xA329)
            | (0x391D, 0x1A04)
            | (0x391D, 0x1A08)
            | (0x391D, 0x1A0E)
            | (0x391D, 0x1A13)
            | (0x391D, 0x1A25)
            | (0x391D, 0x1A2B)
            | (0x391D, 0x1A41)
            | (0x391D, 0x1A4E)
            | (0x391D, 0x2A05)
            | (0x391D, 0x2A07)
            | (0x391D, 0x2A0F)
    )
}

fn try_gearhub(dev: &LogicalHidDevice) -> Option<DriverReading> {
    let ch = dev.find_channel(0xFFFF, Some(0x0002))?;
    let matched = is_gearhub_dongle(dev.vendor_id, dev.product_id)
        || (dev.vendor_id == 0x3151 && dev.has_collection(0xFFFF, 0x0001));
    if !matched {
        return None;
    }

    let req = pad(&[0x00, 0xF7, 0, 0, 0, 0, 0, 0, 0x08], 65);
    let default_kind = infer_hid_kind(dev, PeripheralKind::Mouse);
    let model = dev.display_name("Wireless 2.4G Device");

    let res = hid_feature_exchange(ch, Some(&req), 0x00, 65, 25, 5, |f| {
        if f.len() < 8 || f[1] == 0xF7 || f[1..6].iter().all(|&b| b == 0) {
            return None;
        }
        let kind = match f[7] {
            1 => PeripheralKind::Keyboard,
            2 => PeripheralKind::Mouse,
            _ => default_kind,
        };
        let (lvl, link) = if kind == PeripheralKind::Keyboard {
            (f[2], f[4])
        } else {
            (f[3], f[5])
        };
        if link != 0 {
            return Some((kind, None));
        }
        if (1..=100).contains(&lvl) {
            return Some((kind, Some(lvl)));
        }
        None
    });

    match res {
        Some((kind, Some(pct))) => Some(DriverReading {
            id: dev.id.clone(),
            kind,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: Some(pct),
            charging: false,
            asleep_or_off: false,
            detail: format!("2.4GHz Wireless — {}%", pct),
            driver_name: "gearhub",
        }),
        _ => Some(DriverReading {
            id: dev.id.clone(),
            kind: default_kind,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: None,
            charging: false,
            asleep_or_off: true,
            detail: "Periférico em repouso / desligado".into(),
            driver_name: "gearhub",
        }),
    }
}

// ============================================================================
// 6. Akko / Telink / Wobkey / CHERRY (0xFF1C:0x0092)
// ============================================================================
fn try_cherry_or_akko(dev: &LogicalHidDevice) -> Option<DriverReading> {
    let ch = dev.find_channel(0xFF1C, Some(0x0092))?;
    let kind = infer_hid_kind(dev, PeripheralKind::Mouse);
    let model = dev.display_name(if dev.vendor_id == 0x046A {
        "CHERRY Wireless Keyboard"
    } else {
        "Akko / Wobkey / Telink Wireless"
    });

    // CHERRY XTRFY K63W Pro (046A:0144)
    if dev.vid_pid() == (0x046A, 0x0144) {
        let online_req = pad(&[0x04, 0xAA, 0x00, 0xAA], 64);
        let online = hid_exchange(ch, &online_req, 500, |f| {
            if f.len() >= 9 && f[0] == 0x04 && f[3] == 0xAA {
                Some(f[7] == 0x00 && f[8] == 0xFF)
            } else {
                None
            }
        })
        .unwrap_or(true);
        if online {
            for (cmd, req) in [
                (0x9Au8, pad(&[0x04, 0xA0, 0x00, 0x9A, 0x06], 64)),
                (0x1Au8, pad(&[0x04, 0x20, 0x00, 0x1A, 0x06], 64)),
            ] {
                if let Some((pct, chg)) = hid_exchange(ch, &req, 650, |f| {
                    if f.len() >= 10 && f[0] == 0x04 && f[3] == cmd && f[7] == 0x00 && (1..=100).contains(&f[8]) {
                        Some((f[8], f[9] == 1))
                    } else {
                        None
                    }
                }) {
                    return Some(DriverReading {
                        id: dev.id.clone(),
                        kind: PeripheralKind::Keyboard,
                        model_name: model,
                        connection: ConnectionMode::Wireless24G,
                        percentage: Some(pct),
                        charging: chg,
                        asleep_or_off: false,
                        detail: format!("CHERRY Wireless — {}%", pct),
                        driver_name: "cherry",
                    });
                }
            }
        }
        return Some(DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Keyboard,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: None,
            charging: false,
            asleep_or_off: true,
            detail: "Teclado desligado".into(),
            driver_name: "cherry",
        });
    }

    // Akko / Telink / Wobkey / CHERRY MX 3.0S
    let req1 = if dev.vendor_id == 0x046A {
        pad(&[0x04, 0x72, 0x00, 0x1A, 0x03, 0x00, 0x00, 0x55], 8)
    } else {
        pad(&[0x04, 0x00, 0x00, 0x1A, 0x06], 8)
    };
    let req2 = pad(&[0x04, 0x20, 0x00, 0x1A, 0x06], 8);

    for req in [&req1, &req2] {
        if let Some(res) = hid_exchange(ch, req, 600, |f| {
            if f.len() >= 10 && f[0] == 0x04 && f[3] == 0x1A && f[8] <= 100 {
                if f[8] == 0 {
                    Some(None)
                } else {
                    Some(Some((f[8], f[9] == 1)))
                }
            } else {
                None
            }
        }) {
            return match res {
                Some((pct, chg)) => Some(DriverReading {
                    id: dev.id.clone(),
                    kind,
                    model_name: model,
                    connection: ConnectionMode::Wireless24G,
                    percentage: Some(pct),
                    charging: chg,
                    asleep_or_off: false,
                    detail: if chg {
                        format!("2.4GHz Wireless (Carregando) — {}%", pct)
                    } else {
                        format!("2.4GHz Wireless — {}%", pct)
                    },
                    driver_name: "akko-telink",
                }),
                None => Some(DriverReading {
                    id: dev.id.clone(),
                    kind,
                    model_name: model,
                    connection: ConnectionMode::Wireless24G,
                    percentage: None,
                    charging: false,
                    asleep_or_off: true,
                    detail: "Dispositivo em repouso / desligado".into(),
                    driver_name: "akko-telink",
                }),
            };
        }
    }

    None
}

// ============================================================================
// 7. ATK Holtek (373B:10F0/10F1/1178) & ATK BitMouse (373B 0xFF05:01)
// ============================================================================
fn try_atk_holtek_or_bitmouse(dev: &LogicalHidDevice) -> Option<DriverReading> {
    if dev.vendor_id != 0x373B {
        return None;
    }

    // ATK Holtek
    if matches!(dev.product_id, 0x10F0 | 0x10F1 | 0x1178) {
        if let Some(ch) = dev.find_channel(0xFF10, Some(0x01)) {
            let model = dev.display_name("ATK Wireless Mouse");
            if let Some(h) = HidHandle::open_rw_overlapped(&ch.path) {
                h.drain_input(ch.input_len as usize);
                let req = [0x00, 0x82, 0, 0, 0, 0, 0, 0, 0];
                if h.set_feature(&req) {
                    let mut buf = vec![0u8; (ch.input_len as usize).max(16)];
                    let end = Instant::now() + Duration::from_millis(750);
                    while Instant::now() < end {
                        if let Some(n) = h.read_timeout(&mut buf, 80) {
                            let f = hidapi_slice(&buf[..n], true);
                            if f.len() >= 9 && f[0] == 0x82 {
                                if f.len() >= 10 && f[9] == 0 {
                                    break;
                                }
                                let lvl = f[8] & 0x7F;
                                if (1..=100).contains(&lvl) {
                                    let chg = f[8] >= 0x80;
                                    return Some(DriverReading {
                                        id: dev.id.clone(),
                                        kind: PeripheralKind::Mouse,
                                        model_name: model,
                                        connection: ConnectionMode::Wireless24G,
                                        percentage: Some(lvl),
                                        charging: chg,
                                        asleep_or_off: false,
                                        detail: format!("ATK 2.4GHz — {}%", lvl),
                                        driver_name: "atk-holtek",
                                    });
                                }
                            }
                        }
                    }
                }
            }
            return Some(DriverReading {
                id: dev.id.clone(),
                kind: PeripheralKind::Mouse,
                model_name: model,
                connection: ConnectionMode::Wireless24G,
                percentage: None,
                charging: false,
                asleep_or_off: true,
                detail: "ATK Mouse em repouso".into(),
                driver_name: "atk-holtek",
            });
        }
    }

    // ATK BitMouse (0xFF05:01)
    if let Some(ch) = dev.find_channel(0xFF05, Some(0x01)) {
        let model = dev.display_name("ATK BitMouse");
        let make_req = |cmd: u8| -> Vec<u8> {
            let mut data = vec![0u8; 63];
            data[1] = 0x72;
            data[2] = 0x02;
            data[4] = 0x01;
            data[5] = cmd;
            data[6] = 0x01;
            data[0] = (data[1..].iter().map(|&b| b as u32).sum::<u32>() & 0xFF) as u8;
            let mut out = Vec::with_capacity(64);
            out.push(0x08);
            out.extend_from_slice(&data);
            out
        };
        if let Some(lvl) = hid_exchange(ch, &make_req(7), 650, |f| {
            if f.len() >= 8 && f[5] == 7 && f[2] != 0xFF && f[2] != 0x02 {
                Some(f[7])
            } else {
                None
            }
        }) {
            if (1..=100).contains(&lvl) {
                let chg = hid_exchange(ch, &make_req(15), 400, |f| {
                    if f.len() >= 8 && f[5] == 15 && f[2] != 0xFF && f[2] != 0x02 {
                        Some(f[7] == 1)
                    } else {
                        None
                    }
                })
                .unwrap_or(false);
                return Some(DriverReading {
                    id: dev.id.clone(),
                    kind: PeripheralKind::Mouse,
                    model_name: model,
                    connection: ConnectionMode::Wireless24G,
                    percentage: Some(lvl),
                    charging: chg,
                    asleep_or_off: false,
                    detail: format!("ATK Wireless — {}%", lvl),
                    driver_name: "atk-bitmouse",
                });
            }
        }
        return Some(DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Mouse,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: None,
            charging: false,
            asleep_or_off: true,
            detail: "ATK Mouse em repouso".into(),
            driver_name: "atk-bitmouse",
        });
    }

    None
}

// ============================================================================
// 8. MCHOSE RealTek XOR 0xFF mice & MCHOSE V9 Turbo+ headset
// ============================================================================
fn try_mchose_mouse_or_v9(
    dev: &LogicalHidDevice,
    previous_by_id: &HashMap<String, PeripheralState>,
) -> Option<DriverReading> {
    // MCHOSE V9 Turbo+ headset (3837:600A)
    if dev.vid_pid() == (0x3837, 0x600A) {
        let ch = dev
            .find_channel(0xFF90, None)
            .or_else(|| dev.vendor_channels().first().copied())?;
        let model = dev.display_name("MCHOSE V9 Turbo+");
        let req = pad(&[0x55, 0x65, 0x01], 64);
        if let Some((pct, chg)) = hid_exchange(ch, &req, 700, |f| {
            if f.len() >= 4 && f[0] == 0x55 && f[1] == 0x65 {
                let lvl = f[2];
                let st = f[3];
                if lvl >= 1 && lvl <= 100 && (2..=4).contains(&st) {
                    return Some((lvl, st == 3));
                }
            }
            None
        }) {
            return Some(DriverReading {
                id: dev.id.clone(),
                kind: PeripheralKind::Headset,
                model_name: model,
                connection: ConnectionMode::Wireless24G,
                percentage: Some(pct),
                charging: chg,
                asleep_or_off: false,
                detail: format!("MCHOSE 2.4GHz — {}%", pct),
                driver_name: "mchose-v9",
            });
        }
        let prev_pct = previous_by_id.get(&dev.id).and_then(|p| p.percentage);
        return Some(DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Headset,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: prev_pct,
            charging: false,
            asleep_or_off: prev_pct.is_none(),
            detail: "Headset em repouso".into(),
            driver_name: "mchose-v9",
        });
    }

    // MCHOSE RealTek XOR 0xFF mice
    let matched = (dev.vendor_id == 0x3837
        && matches!(
            dev.product_id,
            0x1001 | 0x4150 | 0x4022 | 0x100A | 0x100B | 0x100C | 0x1009
        ))
        || dev.vendor_id == 0x5253
        || matches!(dev.vid_pid(), (0x41E4, 0x1101) | (0x41E4, 0x1102) | (0x0BDA, 0x4762));
    if !matched {
        return None;
    }

    let channels: Vec<&HidDeviceInfo> = dev
        .channels
        .iter()
        .filter(|c| matches!(c.usage_page, 0xFF01 | 0xFF0B))
        .collect();
    if channels.is_empty() {
        return None;
    }

    let mut req = vec![0xFFu8; 21];
    req[0] = 0x11;
    req[1] = 0x06 ^ 0xFF;
    let model = dev.display_name("MCHOSE Wireless Mouse");

    for ch in channels {
        if let Some(res) = hid_feature_exchange(ch, Some(&req), 0x11, 21, 30, 6, |f| {
            if f.len() < 13 || f[0] != 0x11 || (f[1] ^ 0xFF) != 0x06 {
                return None;
            }
            let lvl = f[11] ^ 0xFF; // data[9]
            let chg = (f[12] ^ 0xFF) == 1; // data[10]
            if lvl == 0 {
                return Some(None);
            }
            if lvl <= 100 {
                return Some(Some((lvl, chg)));
            }
            None
        }) {
            return match res {
                Some((pct, chg)) => Some(DriverReading {
                    id: dev.id.clone(),
                    kind: PeripheralKind::Mouse,
                    model_name: model,
                    connection: ConnectionMode::Wireless24G,
                    percentage: Some(pct),
                    charging: chg,
                    asleep_or_off: false,
                    detail: format!("MCHOSE 2.4GHz — {}%", pct),
                    driver_name: "mchose-realtek",
                }),
                None => Some(DriverReading {
                    id: dev.id.clone(),
                    kind: PeripheralKind::Mouse,
                    model_name: model,
                    connection: ConnectionMode::Wireless24G,
                    percentage: None,
                    charging: false,
                    asleep_or_off: true,
                    detail: "Mouse desligado / em repouso".into(),
                    driver_name: "mchose-realtek",
                }),
            };
        }
    }

    None
}

// ============================================================================
// 9. YJX mice (A8A4..A8A6, 249A, MCHOSE G3A, VGN YJX)
// ============================================================================
fn try_yjx(dev: &LogicalHidDevice) -> Option<DriverReading> {
    let ch = dev.find_channel(0xFF01, Some(0x10))?;
    let is_vgn = (dev.vendor_id == 0x391D
        && matches!(
            dev.product_id,
            0x1001
                | 0x1A01
                | 0x1003
                | 0x1A03
                | 0x100A
                | 0x1A09
                | 0x100B
                | 0x1A0A
                | 0x1017
                | 0x1A14
                | 0x1019
                | 0x1A16
        ))
        || dev.vid_pid() == (0x3837, 0x4042);
    let is_g3a = (matches!(dev.vendor_id, 0x3837 | 0xA8A4 | 0xA8A5)
        || dev.product.to_ascii_lowercase().contains("mchose"))
        && dev.product.to_ascii_lowercase().contains("g3");
    let matched = matches!(dev.vendor_id, 0xA8A4 | 0xA8A5 | 0xA8A6 | 0x249A) || is_vgn || is_g3a;
    if !matched {
        return None;
    }

    let model = dev.display_name("MCHOSE / VGN Wireless Mouse");
    let req1 = pad(&[0x00, 0x55, 0x30, 0xA5, 0x0B, 0x2E, 0x01, 0x01, 0x01], 65);
    let req2 = pad(&[0x00, 0x55, 0x30], 65);

    for req in [&req1, &req2] {
        if let Some(res) = hid_exchange(ch, req, 600, |f| {
            if f.len() >= 10 && f[0] == 0xAA && f[1] == 0x30 {
                if f[8] == 0 || f[8] > 100 {
                    Some(None)
                } else {
                    Some(Some((f[8], f[9] == 1)))
                }
            } else {
                None
            }
        }) {
            return match res {
                Some((pct, chg)) => Some(DriverReading {
                    id: dev.id.clone(),
                    kind: PeripheralKind::Mouse,
                    model_name: model,
                    connection: ConnectionMode::Wireless24G,
                    percentage: Some(pct),
                    charging: chg,
                    asleep_or_off: false,
                    detail: format!("2.4GHz Wireless — {}%", pct),
                    driver_name: "yjx",
                }),
                None => Some(DriverReading {
                    id: dev.id.clone(),
                    kind: PeripheralKind::Mouse,
                    model_name: model,
                    connection: ConnectionMode::Wireless24G,
                    percentage: None,
                    charging: false,
                    asleep_or_off: true,
                    detail: "Mouse desligado / em repouso".into(),
                    driver_name: "yjx",
                }),
            };
        }
        if !is_vgn {
            break;
        }
    }

    None
}

// ============================================================================
// 10. Rapoo VT Gen 2 mice (24AE:1413/1417/14A9/4613)
// ============================================================================
fn try_rapoo(
    dev: &LogicalHidDevice,
    previous_by_id: &HashMap<String, PeripheralState>,
) -> Option<DriverReading> {
    if dev.vendor_id != 0x24AE || !matches!(dev.product_id, 0x1413 | 0x1417 | 0x14A9 | 0x4613) {
        return None;
    }
    let status_ch = dev.find_channel(0xFF00, Some(0x02))?;
    let cmd_ch = dev.find_channel(0xFF00, Some(0x0E));
    let model = dev.display_name("Rapoo VT Wireless Mouse");

    let status_h = HidHandle::open_read_overlapped(&status_ch.path)?;
    let cmd_h = cmd_ch.and_then(|c| HidHandle::open_rw_overlapped(&c.path));
    if let (Some(c), Some(ch_h)) = (cmd_ch, &cmd_h) {
        let unlock = pad(&[0x06, 0xA5, 0xA3], 33);
        let _ = ch_h.write_padded(&unlock, c.output_len as usize, 150);
    }

    let mut buf = vec![0u8; (status_ch.input_len as usize).max(32)];
    let end = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < end {
        if let Some(n) = status_h.read_timeout(&mut buf, 90) {
            let f = &buf[..n];
            if f.len() >= 9 && f[0] == 0x07 && matches!(f[1] & 0xF0, 0x10 | 0x20) && (2..=100).contains(&f[8]) {
                let chg = (f[7] & 0x02) != 0;
                return Some(DriverReading {
                    id: dev.id.clone(),
                    kind: PeripheralKind::Mouse,
                    model_name: model,
                    connection: if (f[1] & 0xF0) == 0x10 {
                        ConnectionMode::Usb
                    } else {
                        ConnectionMode::Wireless24G
                    },
                    percentage: Some(f[8]),
                    charging: chg,
                    asleep_or_off: false,
                    detail: format!("Rapoo VT — {}%", f[8]),
                    driver_name: "rapoo",
                });
            }
        }
    }

    let prev_pct = previous_by_id.get(&dev.id).and_then(|p| p.percentage);
    Some(DriverReading {
        id: dev.id.clone(),
        kind: PeripheralKind::Mouse,
        model_name: model,
        connection: ConnectionMode::Wireless24G,
        percentage: prev_pct,
        charging: false,
        asleep_or_off: prev_pct.is_none(),
        detail: "Rapoo VT em repouso".into(),
        driver_name: "rapoo",
    })
}

// ============================================================================
// 11. Darmoshark M3 (248A:FF10..FF31 on 0x008C:0x01)
// ============================================================================
fn try_darmoshark_m3(dev: &LogicalHidDevice) -> Option<DriverReading> {
    if dev.vendor_id != 0x248A || !(0xFF10..=0xFF31).contains(&dev.product_id) {
        return None;
    }
    let ch = dev.find_channel(0x008C, Some(0x01))?;
    let model = dev.display_name("Darmoshark M3");
    let req = pad(&[0x51, 0x06], 21);
    if let Some(pct) = hid_feature_exchange(ch, Some(&req), 0x51, 21, 80, 3, |f| {
        if f.len() >= 12 && f[0] == 0x51 && f[1] == 0x06 && f[2] == 1 && (1..=100).contains(&f[11]) {
            Some(f[11])
        } else {
            None
        }
    }) {
        return Some(DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Mouse,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: Some(pct),
            charging: false,
            asleep_or_off: false,
            detail: format!("Darmoshark 2.4GHz — {}%", pct),
            driver_name: "darmoshark",
        });
    }
    None
}

// ============================================================================
// 12. BY Tech mice (372E with 0xFF00:01 + 0xFF06)
// ============================================================================
fn try_bytech(dev: &LogicalHidDevice) -> Option<DriverReading> {
    if dev.vendor_id != 0x372E || !dev.channels.iter().any(|c| c.usage_page == 0xFF06) {
        return None;
    }
    let ch = dev.find_channel(0xFF00, Some(0x01))?;
    let model = dev.display_name("BY Tech / EWEADN Wireless Mouse");
    let req = pad(&[0x03, 0x22, 0x50, 0x00, 0x02, 0x4F, 0x81], 64);
    if let Some(pct) = hid_feature_exchange(ch, Some(&req), 0x03, 64, 40, 5, |f| {
        if f.len() < 7 || f[0] != 0x03 || f[4] != 0x02 {
            return None;
        }
        if f[6] == 0xE4 {
            return Some(100);
        }
        if (1..=100).contains(&f[6]) {
            return Some(f[6]);
        }
        None
    }) {
        return Some(DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Mouse,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: Some(pct),
            charging: false,
            asleep_or_off: false,
            detail: format!("2.4GHz Wireless — {}%", pct),
            driver_name: "bytech",
        });
    }
    None
}

// ============================================================================
// 13. Bloody / A4Tech (1956 with 0xFF02:01 + 0xFF01:01)
// ============================================================================
fn try_bloody(dev: &LogicalHidDevice) -> Option<DriverReading> {
    if dev.vendor_id != 0x1956 {
        return None;
    }
    let cmd_ch = dev.find_channel(0xFF02, Some(0x01))?;
    let st_ch = dev.find_channel(0xFF01, Some(0x01))?;
    let model = dev.display_name("Bloody Wireless Mouse");

    let out_h = HidHandle::open_feature(&cmd_ch.path)?;
    let in_h = HidHandle::open_read_overlapped(&st_ch.path)?;
    in_h.drain_input(st_ch.input_len as usize);

    let req1 = [0x00, 0x80, 0, 0, 0, 0, 0, 0, 0x7F];
    let req2 = [0x00, 0x80, 0xFF, 0, 0, 0, 0, 0, 0x80];
    let _ = out_h.set_feature(&req1);
    let _ = out_h.set_feature(&req2);

    let mut buf = vec![0u8; (st_ch.input_len as usize).max(16)];
    let end = Instant::now() + Duration::from_millis(900);
    while Instant::now() < end {
        if let Some(n) = in_h.read_timeout(&mut buf, 90) {
            let f = &buf[..n];
            if f.len() >= 4 && f[0] == 0x06 && f[1] == 0x56 {
                if f[2] == 0xFF {
                    break;
                }
                if (1..=100).contains(&f[2]) {
                    let chg = f[3] == 1 && f[2] < 100;
                    return Some(DriverReading {
                        id: dev.id.clone(),
                        kind: PeripheralKind::Mouse,
                        model_name: model,
                        connection: ConnectionMode::Wireless24G,
                        percentage: Some(f[2]),
                        charging: chg,
                        asleep_or_off: false,
                        detail: format!("Bloody 2.4GHz — {}%", f[2]),
                        driver_name: "bloody",
                    });
                }
            }
        }
    }

    Some(DriverReading {
        id: dev.id.clone(),
        kind: PeripheralKind::Mouse,
        model_name: model,
        connection: ConnectionMode::Wireless24G,
        percentage: None,
        charging: false,
        asleep_or_off: true,
        detail: "Mouse desligado / em repouso".into(),
        driver_name: "bloody",
    })
}

// ============================================================================
// 14. ELECOM BlueLED Bluetooth Mouse (056E:00E5 via HidD_GetInputReport)
// ============================================================================
fn try_elecom(dev: &LogicalHidDevice) -> Option<DriverReading> {
    if dev.vid_pid() != (0x056E, 0x00E5) {
        return None;
    }
    let ch = dev.find_channel(0x000C, Some(0x0001))?;
    let h = HidHandle::open_feature(&ch.path)?;
    let mut buf = [0u8; 8];
    buf[0] = 0x03;
    if h.get_input_report(&mut buf) && buf[0] == 0x03 && (1..=100).contains(&buf[1]) {
        return Some(DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Mouse,
            model_name: dev.display_name("ELECOM Bluetooth Mouse"),
            connection: ConnectionMode::Bluetooth,
            percentage: Some(buf[1]),
            charging: false,
            asleep_or_off: false,
            detail: format!("ELECOM Bluetooth — {}%", buf[1]),
            driver_name: "elecom",
        });
    }
    None
}
