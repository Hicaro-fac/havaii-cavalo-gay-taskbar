use std::sync::atomic::{AtomicU8, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::devices::drivers::{DriverReading, from_voltage, pad};
use crate::devices::hid_win::{
    HidDeviceInfo, HidHandle, LogicalHidDevice, hid_exchange, hid_feature_exchange,
};
use crate::devices::{ConnectionMode, PeripheralKind};

const RAZER: u16 = 0x1532;
const REPORT_SIZE: usize = 90;
const CLASS_MISC: u8 = 0x07;
const CMD_BATTERY: u8 = 0x80;
const CMD_CHARGING: u8 = 0x84;
const STATUS_BUSY: u8 = 0x01;
const STATUS_OK: u8 = 0x02;
const STATUS_TIMEOUT: u8 = 0x04;

const LI_ION: &[(u16, u8)] = &[
    (4150, 100),
    (4000, 85),
    (3900, 70),
    (3800, 55),
    (3700, 35),
    (3600, 20),
    (3500, 8),
    (3320, 0),
];

/// Full OpenRazer wireless battery table: (PID, transaction_id, model_name) — 79 mice & keyboards.
const RAZER_DEVICES: &[(u16, u8, &str)] = &[
    (0x001F, 0xFF, "Razer Naga Epic"),
    (0x0024, 0xFF, "Razer Mamba 2012"),
    (0x0025, 0xFF, "Razer Mamba 2012 Wireless"),
    (0x0032, 0xFF, "Razer Ouroboros"),
    (0x003E, 0xFF, "Razer Naga Epic Chroma"),
    (0x003F, 0xFF, "Razer Naga Epic Chroma Dock"),
    (0x0044, 0xFF, "Razer Mamba"),
    (0x0045, 0xFF, "Razer Mamba Wireless"),
    (0x0059, 0x3F, "Razer Lancehead"),
    (0x005A, 0x3F, "Razer Lancehead Wireless"),
    (0x0062, 0x1F, "Razer Atheris"),
    (0x006F, 0x3F, "Razer Lancehead Wireless"),
    (0x0070, 0x3F, "Razer Lancehead Wireless"),
    (0x0072, 0x3F, "Razer Mamba Wireless"),
    (0x0073, 0x3F, "Razer Mamba Wireless"),
    (0x0077, 0x1F, "Razer Pro Click"),
    (0x007A, 0xFF, "Razer Viper Ultimate"),
    (0x007B, 0xFF, "Razer Viper Ultimate"),
    (0x007C, 0x3F, "Razer DeathAdder V2 Pro"),
    (0x007D, 0x3F, "Razer DeathAdder V2 Pro"),
    (0x0080, 0x1F, "Razer Pro Click"),
    (0x0083, 0xFF, "Razer Basilisk X HyperSpeed"),
    (0x0086, 0x1F, "Razer Basilisk Ultimate"),
    (0x0088, 0x1F, "Razer Basilisk Ultimate"),
    (0x008F, 0x1F, "Razer Naga Pro"),
    (0x0090, 0x1F, "Razer Naga Pro"),
    (0x0094, 0x1F, "Razer Orochi V2"),
    (0x0095, 0x1F, "Razer Orochi V2"),
    (0x009A, 0x1F, "Razer Pro Click Mini"),
    (0x009C, 0x1F, "Razer DeathAdder V2 X HyperSpeed"),
    (0x009E, 0x1F, "Razer Viper Mini SE"),
    (0x009F, 0x1F, "Razer Viper Mini SE"),
    (0x00A5, 0x1F, "Razer Viper V2 Pro"),
    (0x00A6, 0x1F, "Razer Viper V2 Pro"),
    (0x00A7, 0x1F, "Razer Naga V2 Pro"),
    (0x00A8, 0x1F, "Razer Naga V2 Pro"),
    (0x00AA, 0x1F, "Razer Basilisk V3 Pro"),
    (0x00AB, 0x1F, "Razer Basilisk V3 Pro"),
    (0x00AF, 0x1F, "Razer Cobra Pro"),
    (0x00B0, 0x1F, "Razer Cobra Pro"),
    (0x00B3, 0x1F, "Razer HyperPolling Wireless"),
    (0x00B4, 0x1F, "Razer Naga V2 HyperSpeed"),
    (0x00B6, 0x1F, "Razer DeathAdder V3 Pro"),
    (0x00B7, 0x1F, "Razer DeathAdder V3 Pro"),
    (0x00B8, 0x1F, "Razer Viper V3 HyperSpeed"),
    (0x00B9, 0x1F, "Razer Basilisk V3 X HyperSpeed"),
    (0x00BE, 0x1F, "Razer DeathAdder V4 Pro"),
    (0x00BF, 0x1F, "Razer DeathAdder V4 Pro"),
    (0x00C0, 0x1F, "Razer Viper V3 Pro"),
    (0x00C1, 0x1F, "Razer Viper V3 Pro"),
    (0x00C2, 0x1F, "Razer DeathAdder V3 Pro"),
    (0x00C3, 0x1F, "Razer DeathAdder V3 Pro"),
    (0x00C4, 0x1F, "Razer DeathAdder V3 HyperSpeed"),
    (0x00C5, 0x1F, "Razer DeathAdder V3 HyperSpeed"),
    (0x00C7, 0x1F, "Razer Pro Click V2 Vertical"),
    (0x00C8, 0x1F, "Razer Pro Click V2 Vertical"),
    (0x00CC, 0x1F, "Razer Basilisk V3 Pro 35K"),
    (0x00CD, 0x1F, "Razer Basilisk V3 Pro 35K"),
    (0x00D0, 0x1F, "Razer Pro Click V2"),
    (0x00D1, 0x1F, "Razer Pro Click V2"),
    (0x00D3, 0x1F, "Razer Basilisk Mobile"),
    (0x00D4, 0x1F, "Razer Basilisk Mobile"),
    (0x00D6, 0x1F, "Razer Basilisk V3 Pro 35K"),
    (0x00D7, 0x1F, "Razer Basilisk V3 Pro 35K"),
    (0x00DA, 0x1F, "Razer Cobra HyperSpeed"),
    (0x00DB, 0x1F, "Razer Cobra HyperSpeed"),
    (0x00DE, 0x1F, "Razer Viper V3 Pro SE"),
    (0x00DF, 0x1F, "Razer Viper V3 Pro SE"),
    (0x00E0, 0x1F, "Razer Orochi V2 (2026)"),
    (0x00E2, 0x1F, "Razer Basilisk V4 Pro"),
    (0x00E3, 0x1F, "Razer Basilisk V4 Pro"),
    (0x00E5, 0x1F, "Razer Viper V4 Pro"),
    (0x00E6, 0x1F, "Razer Viper V4 Pro"),
    (0x00E7, 0x1F, "Razer Naga V3 Pro"),
    (0x00E8, 0x1F, "Razer Naga V3 Pro"),
    (0x00EA, 0x1F, "Razer Basilisk V4 HyperSpeed"),
    (0x00EB, 0x1F, "Razer Basilisk V4 HyperSpeed"),
    // Keyboards (PID >= 0x0258)
    (0x0258, 0x1F, "Razer BlackWidow V3 Mini HyperSpeed"),
    (0x025A, 0x3F, "Razer BlackWidow V3 Pro"),
    (0x025C, 0x9F, "Razer BlackWidow V3 Pro"),
    (0x0271, 0x9F, "Razer BlackWidow V3 Mini HyperSpeed"),
    (0x0290, 0x9F, "Razer DeathStalker V2 Pro"),
    (0x0292, 0x1F, "Razer DeathStalker V2 Pro"),
    (0x0296, 0x9F, "Razer DeathStalker V2 Pro TKL"),
    (0x0298, 0x1F, "Razer DeathStalker V2 Pro TKL"),
    (0x02B9, 0x1F, "Razer BlackWidow V4 Mini HyperSpeed"),
    (0x02BA, 0x9F, "Razer BlackWidow V4 Mini HyperSpeed"),
    (0x02CD, 0x1F, "Razer Joro"),
    (0x02D2, 0x9F, "Razer BlackWidow V4 Low Profile TKL"),
    (0x02D4, 0x1F, "Razer BlackWidow V4 Low Profile TKL"),
    (0x02D5, 0x9F, "Razer BlackWidow V4 TKL HyperSpeed"),
    (0x02D7, 0x1F, "Razer BlackWidow V4 TKL HyperSpeed"),
];

pub fn try_poll(dev: &LogicalHidDevice) -> Option<DriverReading> {
    if dev.vendor_id != RAZER {
        return None;
    }

    // 1. Standard Razer 90-byte feature report mice & keyboards
    if let Some(&(_, tx_id, model_name)) = RAZER_DEVICES.iter().find(|&&(p, _, _)| p == dev.product_id) {
        let kind = if dev.product_id >= 0x0258 {
            PeripheralKind::Keyboard
        } else {
            PeripheralKind::Mouse
        };
        return Some(poll_razer_feature(dev, tx_id, model_name, kind));
    }

    // 2. Razer Barracuda X (2022) — Airoha RACE (0550 YS-Tech, 0552 Macronix)
    if matches!(dev.product_id, 0x0550 | 0x0552) {
        if let Some(ch) = dev.find_channel(0xFF00, None) {
            return Some(poll_barracuda_x_2022(dev, ch));
        }
    }

    // 3. Razer BlackShark V3 / V3 Pro (0576, 0577, 0579, 057A)
    if matches!(dev.product_id, 0x0576 | 0x0577 | 0x0579 | 0x057A) {
        if let Some(ch) = dev.find_channel(0xFF14, Some(0x01)) {
            return Some(poll_razer_mediatek(dev, ch, 0x80, "Razer BlackShark V3", false));
        }
    }

    // 4. Razer BlackShark V2 HyperSpeed / Kraken V4 / V4 Pro (dongle & cable)
    if matches!(dev.product_id, 0x0565 | 0x056C | 0x056E | 0x056B | 0x0567) {
        if let Some(ch) = dev.find_channel(0xFF14, Some(0x01)) {
            let domain = if matches!(dev.product_id, 0x0565 | 0x056C) { 0x80 } else { 0x00 };
            let default_name = match dev.product_id {
                0x0565 | 0x056E => "Razer BlackShark V2 HyperSpeed",
                0x0567 => "Razer Kraken V4 Pro",
                _ => "Razer Kraken V4",
            };
            return Some(poll_razer_mediatek(dev, ch, domain, default_name, false));
        }
    }

    // 5. Razer Barracuda X Chroma (0574)
    if dev.product_id == 0x0574 {
        if let Some(ch) = dev.find_channel(0xFF14, Some(0x01)) {
            return Some(poll_razer_mediatek(dev, ch, 0x80, "Razer Barracuda X Chroma", true));
        }
    }

    // 6. Razer BlackShark V2 Pro (2020) / Nari / Barracuda X (2021) — Avnera feature 0xFF
    if matches!(dev.product_id, 0x0528 | 0x051C | 0x0536) {
        if let Some(ch) = dev.find_channel(0xFF00, Some(0x01)) {
            let default_name = match dev.product_id {
                0x0528 => "Razer BlackShark V2 Pro",
                0x051C => "Razer Nari",
                _ => "Razer Barracuda X",
            };
            return Some(poll_razer_avnera(dev, ch, default_name));
        }
    }

    // 7. Razer BlackShark V3 X HyperSpeed (057D dongle, 057C cable) — feature report 0x07
    if matches!(dev.product_id, 0x057D | 0x057C) {
        if let Some(ch) = dev.find_channel(0xFF82, Some(0x01)) {
            return Some(poll_blackshark_v3x(dev, ch));
        }
    }

    None
}

fn build_razer_req(tx_id: u8, cmd_id: u8) -> Vec<u8> {
    let mut r = vec![0u8; REPORT_SIZE + 1];
    r[0] = 0x00; // report ID 0
    r[2] = tx_id; // report[1]
    r[6] = 0x02; // report[5] data size
    r[7] = CLASS_MISC; // report[6]
    r[8] = cmd_id; // report[7]
    let mut xor = 0u8;
    for b in &r[3..89] {
        xor ^= *b;
    }
    r[89] = xor; // report[88]
    r
}

fn ask_razer_feature(handle: &HidHandle, tx_id: u8, cmd_id: u8) -> Result<Vec<u8>, bool> {
    let req = build_razer_req(tx_id, cmd_id);
    if !handle.set_feature(&req) {
        return Err(false);
    }
    for _ in 0..8 {
        thread::sleep(Duration::from_millis(35));
        let mut raw = vec![0u8; REPORT_SIZE + 1];
        raw[0] = 0x00;
        if !handle.get_feature(&mut raw) {
            return Err(false);
        }
        let rep = &raw[1..];
        if rep[0] == STATUS_BUSY {
            continue;
        }
        if rep[0] == STATUS_TIMEOUT && rep[6] == CLASS_MISC && rep[7] == cmd_id {
            return Err(true); // Receiver answered: device sleeping/off
        }
        if rep[0] == STATUS_OK && rep[6] == CLASS_MISC && rep[7] == cmd_id {
            return Ok(rep[8..88].to_vec());
        }
        return Err(false);
    }
    Err(false)
}

fn poll_razer_feature(
    dev: &LogicalHidDevice,
    tx_id: u8,
    model_name: &str,
    kind: PeripheralKind,
) -> DriverReading {
    let mut channels: Vec<&HidDeviceInfo> = dev.channels.iter().collect();
    channels.sort_by_key(|c| (c.feature_len < 91, c.interface_num.unwrap_or(99)));
    let display = dev.display_name(model_name);

    for ch in channels {
        let handle = match HidHandle::open_feature(&ch.path) {
            Some(h) => h,
            None => continue,
        };
        match ask_razer_feature(&handle, tx_id, CMD_BATTERY) {
            Ok(args) if args.len() >= 2 => {
                if args[1] == 0 {
                    return DriverReading {
                        id: dev.id.clone(),
                        kind,
                        model_name: display,
                        connection: ConnectionMode::Wireless24G,
                        percentage: None,
                        charging: false,
                        asleep_or_off: true,
                        detail: "Razer (em repouso / desligado)".into(),
                        driver_name: "razer",
                    };
                }
                let pct = (((args[1] as u32) * 100 + 127) / 255).clamp(1, 100) as u8;
                let charging = ask_razer_feature(&handle, tx_id, CMD_CHARGING)
                    .ok()
                    .and_then(|a| a.get(1).copied())
                    .map(|v| v != 0)
                    .unwrap_or(false);
                return DriverReading {
                    id: dev.id.clone(),
                    kind,
                    model_name: display,
                    connection: if charging {
                        ConnectionMode::Usb
                    } else {
                        ConnectionMode::Wireless24G
                    },
                    percentage: Some(pct),
                    charging,
                    asleep_or_off: false,
                    detail: if charging {
                        format!("Razer Synapse HID (Carregando) — {}%", pct)
                    } else {
                        format!("Razer Wireless — {}%", pct)
                    },
                    driver_name: "razer",
                };
            }
            Err(true) => break,
            _ => continue,
        }
    }

    DriverReading {
        id: dev.id.clone(),
        kind,
        model_name: display,
        connection: ConnectionMode::Wireless24G,
        percentage: None,
        charging: false,
        asleep_or_off: true,
        detail: "Razer (em repouso / sem resposta)".into(),
        driver_name: "razer",
    }
}

fn razer_headset_req(cmd: u8, domain: u8) -> Vec<u8> {
    let mut r = pad(&[0x02, 0x00, 0x60, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, domain, cmd], 64);
    let mut xor = 0u8;
    for b in &r[..62] {
        xor ^= *b;
    }
    r[62] = xor;
    r
}

fn poll_razer_mediatek(
    dev: &LogicalHidDevice,
    ch: &HidDeviceInfo,
    domain: u8,
    default_name: &str,
    query_cable: bool,
) -> DriverReading {
    let model = dev.display_name(default_name);
    let req = razer_headset_req(0x21, domain);
    let res = hid_exchange(ch, &req, 600, |f| {
        if f.len() < 14
            || f[0] != 0x02
            || (f[2] & 0xE0) != 0x60
            || (f[9] != domain && f[9] != 0x80)
            || f[10] != 0x21
            || (f[11] != 0x01 && f[11] != 0x02)
            || f[12] != 0x01
        {
            return None;
        }
        if f[13] == 0 || f[13] > 100 {
            Some(None)
        } else {
            Some(Some(f[13]))
        }
    });

    if let Some(Some(pct)) = res {
        let charging = if query_cable {
            let creq = razer_headset_req(0x2A, domain);
            hid_exchange(ch, &creq, 450, |f| {
                if f.len() >= 14 && f[0] == 0x02 && f[10] == 0x2A && f[12] == 0x01 && f[13] <= 1 {
                    Some(f[13] == 1)
                } else {
                    None
                }
            })
            .unwrap_or(false)
        } else {
            domain == 0x00
        };
        return DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Headset,
            model_name: model,
            connection: if domain == 0x00 {
                ConnectionMode::Usb
            } else {
                ConnectionMode::Wireless24G
            },
            percentage: Some(pct),
            charging,
            asleep_or_off: false,
            detail: if charging {
                format!("Razer Audio (Carregando) — {}%", pct)
            } else {
                format!("Razer Audio — {}%", pct)
            },
            driver_name: "razer-headset",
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
        detail: "Headset desligado".into(),
        driver_name: "razer-headset",
    }
}

fn poll_razer_avnera(dev: &LogicalHidDevice, ch: &HidDeviceInfo, default_name: &str) -> DriverReading {
    let model = dev.display_name(default_name);
    let req = pad(&[0xFF, 0x0A, 0x00, 0xFD, 0x04, 0x12, 0xF1, 0x02, 0x05], 64);
    let res = hid_feature_exchange(ch, Some(&req), 0xFF, 64, 90, 5, |f| {
        if f.len() < 14 || f[0] != 0xFF || f[1] != 0x0F || f[3] != 0xFE {
            return None;
        }
        let mv = ((f[12] as u16) << 8) | (f[13] as u16);
        if mv == 0 {
            return Some(None);
        }
        if f[11] == 0x06 {
            return Some(Some((100, false)));
        }
        Some(Some((from_voltage(mv, LI_ION), f[11] == 0x09)))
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
                format!("Razer Wireless (Carregando) — {}%", pct)
            } else {
                format!("Razer Wireless — {}%", pct)
            },
            driver_name: "razer-avnera",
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
            driver_name: "razer-avnera",
        },
    }
}

fn poll_blackshark_v3x(dev: &LogicalHidDevice, ch: &HidDeviceInfo) -> DriverReading {
    let model = dev.display_name("Razer BlackShark V3 X HyperSpeed");
    let ask = |cmd: u8| -> Option<u8> {
        let mut req = pad(&[0x07, 0x00, 0x03, 0x00, 0x00, 0x00, 0x02, 0x07, cmd], 64);
        let mut xor = 0u8;
        for b in &req[3..61] {
            xor ^= *b;
        }
        req[62] = xor;
        hid_feature_exchange(ch, Some(&req), 0x07, 64, 50, 4, |f| {
            if f.len() < 63 || f[0] != 0x07 || f[1] != 0x02 || f[2] != 0x03 || f[7] != 0x07 || f[8] != cmd {
                return None;
            }
            let mut rxor = 0u8;
            for b in &f[3..61] {
                rxor ^= *b;
            }
            if f[62] != rxor {
                return None;
            }
            Some(f[10])
        })
    };

    if let Some(pct) = ask(0x80) {
        if (1..=100).contains(&pct) {
            let chg = ask(0x84).map(|v| v == 1).unwrap_or(false);
            return DriverReading {
                id: dev.id.clone(),
                kind: PeripheralKind::Headset,
                model_name: model,
                connection: if dev.product_id == 0x057C {
                    ConnectionMode::Usb
                } else {
                    ConnectionMode::Wireless24G
                },
                percentage: Some(pct),
                charging: chg,
                asleep_or_off: false,
                detail: if chg {
                    format!("Razer HyperSpeed (Carregando) — {}%", pct)
                } else {
                    format!("Razer HyperSpeed — {}%", pct)
                },
                driver_name: "razer-v3x",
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
        detail: "Headset desligado".into(),
        driver_name: "razer-v3x",
    }
}

static RACE_SEQ: AtomicU8 = AtomicU8::new(1);

fn crc16_xmodem(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &b in bytes {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

fn poll_barracuda_x_2022(dev: &LogicalHidDevice, ch: &HidDeviceInfo) -> DriverReading {
    const MACRONIX: u16 = 0x0552;
    const BARRACUDA_CURVE: &[(u16, u8)] = &[
        (4150, 100),
        (4080, 90),
        (4020, 80),
        (3960, 70),
        (3910, 60),
        (3870, 50),
        (3830, 40),
        (3790, 30),
        (3750, 20),
        (3680, 10),
        (3300, 0),
    ];

    let model = dev.display_name("Razer Barracuda X (2022)");
    let pid = dev.product_id;
    let handle = match HidHandle::open_rw_overlapped(&ch.path) {
        Some(h) => h,
        None => {
            return DriverReading {
                id: dev.id.clone(),
                kind: PeripheralKind::Headset,
                model_name: model,
                connection: ConnectionMode::Wireless24G,
                percentage: None,
                charging: false,
                asleep_or_off: true,
                detail: "Headset sem resposta".into(),
                driver_name: "razer-barracuda-x",
            };
        }
    };

    let out_len = (ch.output_len as usize).max(64);
    let in_len = (ch.input_len as usize).max(64);
    handle.drain_input(in_len);

    // Macronix needs app mode first
    if pid == MACRONIX {
        let mut ok_app = false;
        if handle.write_padded(&[0x01, 0x40], out_len, 200) {
            let mut buf = vec![0u8; in_len];
            let deadline = Instant::now() + Duration::from_millis(600);
            while Instant::now() < deadline {
                if let Some(n) = handle.read_timeout(&mut buf, 80) {
                    if n >= 4 && buf[0] == 0x01 && buf[1] == 0x40 {
                        ok_app = buf[2] == 0x01 && buf[3] == 0x01;
                        break;
                    }
                }
            }
        }
        if !ok_app {
            return DriverReading {
                id: dev.id.clone(),
                kind: PeripheralKind::Headset,
                model_name: model,
                connection: ConnectionMode::Wireless24G,
                percentage: None,
                charging: false,
                asleep_or_off: true,
                detail: "Headset sem resposta".into(),
                driver_name: "razer-barracuda-x",
            };
        }
    }

    let send_race = |group: u8, body: &[u8], custom_cmd: Option<u8>| -> Option<Vec<u8>> {
        let seq = (RACE_SEQ.fetch_add(1, Ordering::Relaxed) % 126) + 1;
        let mut race = Vec::with_capacity(4 + body.len());
        race.extend_from_slice(&[0x50, 0x41, group, seq]);
        race.extend_from_slice(body);

        let frame = if pid == MACRONIX {
            let mut f = vec![0x01, 0x80, race.len() as u8];
            f.extend_from_slice(&race);
            f
        } else {
            let mut f = vec![0u8; 64];
            f[0] = 0x02;
            f[1] = 0x80;
            f[2] = race.len() as u8;
            let n = race.len().min(59);
            f[5..5 + n].copy_from_slice(&race[..n]);
            let crc = crc16_xmodem(&f);
            f[3] = (crc & 0xFF) as u8;
            f[4] = (crc >> 8) as u8;
            f
        };

        let mut buf = vec![0u8; in_len];
        for _ in 0..2 {
            if !handle.write_padded(&frame, out_len, 200) {
                continue;
            }
            let deadline = Instant::now() + Duration::from_millis(650);
            while Instant::now() < deadline {
                let n = match handle.read_timeout(&mut buf, 80) {
                    Some(n) if n >= 3 => n,
                    _ => continue,
                };
                let (off, len) = if pid == MACRONIX {
                    if buf[0] != 0x01 || buf[1] != 0x80 {
                        continue;
                    }
                    (3usize, buf[2] as usize)
                } else {
                    if buf[0] != 0x02 {
                        continue;
                    }
                    (2usize, buf[1] as usize)
                };
                let end = (off + len).min(n);
                let mut pos = off;
                while pos + 10 <= end {
                    if buf[pos] != 0x50 || buf[pos + 1] != 0x49 {
                        break;
                    }
                    let flen = (buf[pos + 8] as usize) | ((buf[pos + 9] as usize) << 8);
                    let fend = pos + 10 + flen;
                    if fend > end {
                        break;
                    }
                    let fr = &buf[pos..fend];
                    if fr.len() >= 13 {
                        let matched = match custom_cmd {
                            Some(cmd) => fr[2] == 0x08 && fr[10] == cmd && fr[11] == 0x01,
                            None => fr[10] == group && fr[11] == (0x80 | seq),
                        };
                        if matched {
                            return Some(fr.to_vec());
                        }
                    }
                    pos = fend;
                }
            }
        }
        None
    };

    let mut result: Option<(u8, bool)> = None;
    if let Some(remote) = send_race(0x0E, &[0x02, 0xE1, 0x01], None) {
        if remote.get(12) == Some(&0x00) {
            if let Some(pct_rep) = send_race(0x08, &[0x03, 0x21, 0x00, 0x00], Some(0x21)) {
                if pct_rep.len() >= 14 && pct_rep[12] >= 1 && pct_rep[13] <= 100 {
                    let chg = send_race(0x08, &[0x03, 0x2A, 0x00, 0x00], Some(0x2A))
                        .and_then(|r| if r.len() >= 14 && r[12] >= 1 { Some(r[13] == 1) } else { None })
                        .unwrap_or(false);
                    result = Some((pct_rep[13].max(1), chg));
                }
            }
            if result.is_none() {
                if let Some(vrep) = send_race(0x06, &[0x01, 0x00, 0x31], None) {
                    if vrep.len() >= 15 && vrep[12] == 0x00 {
                        let mv = (vrep[13] as u16) | ((vrep[14] as u16) << 8);
                        if (2500..=4500).contains(&mv) {
                            result = Some((from_voltage(mv, BARRACUDA_CURVE).max(1), mv >= 4180));
                        }
                    }
                }
            }
        }
        // Always switch dongle back to LOCAL_MODE cleanly
        let _ = send_race(0x0E, &[0x02, 0xE1, 0x00], None);
    }

    match result {
        Some((pct, chg)) => DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Headset,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: Some(pct),
            charging: chg,
            asleep_or_off: false,
            detail: if chg {
                format!("Razer Barracuda (Carregando) — {}%", pct)
            } else {
                format!("Razer Barracuda 2.4GHz — {}%", pct)
            },
            driver_name: "razer-barracuda-x",
        },
        None => DriverReading {
            id: dev.id.clone(),
            kind: PeripheralKind::Headset,
            model_name: model,
            connection: ConnectionMode::Wireless24G,
            percentage: None,
            charging: false,
            asleep_or_off: true,
            detail: "Headset desligado".into(),
            driver_name: "razer-barracuda-x",
        },
    }
}
