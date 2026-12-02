use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, AtomicU8, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::devices::drivers::{DriverReading, from_voltage, pad, scale};
use crate::devices::hid_win::{
    HidDeviceInfo, HidHandle, LogicalHidDevice, hid_exchange, hid_feature_exchange, hidapi_slice,
};
use crate::devices::{ConnectionMode, PeripheralKind, PeripheralState};

const STEELSERIES: u16 = 0x1038;
const HP: u16 = 0x03F0;
const KINGSTON: u16 = 0x0951;
const CORSAIR: u16 = 0x1B1C;
const ASUS: u16 = 0x0B05;

const CLOUD_FLIGHT_CURVE: &[(u16, u8)] = &[
    (3975, 100),
    (3900, 80),
    (3800, 50),
    (3700, 25),
    (3648, 8),
    (0, 0),
];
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

static INZONE_TID: AtomicU16 = AtomicU16::new(0x4000);
static QHW_SEQ: AtomicU8 = AtomicU8::new(0);
static DELUX_SEQ: AtomicU8 = AtomicU8::new(0);

fn ok_reading(
    dev: &LogicalHidDevice,
    kind: PeripheralKind,
    default_name: &str,
    wired: bool,
    pct: u8,
    charging: bool,
    driver: &'static str,
) -> DriverReading {
    let conn = if wired {
        ConnectionMode::Usb
    } else {
        ConnectionMode::Wireless24G
    };
    let model = dev.display_name(default_name);
    let detail = if charging {
        format!("{} (Carregando) — {}%", if wired { "USB" } else { "2.4GHz" }, pct)
    } else {
        format!("{} — {}%", if wired { "USB" } else { "2.4GHz Wireless" }, pct)
    };
    DriverReading {
        id: dev.id.clone(),
        kind,
        model_name: model,
        connection: conn,
        percentage: Some(pct.min(100)),
        charging,
        asleep_or_off: false,
        detail,
        driver_name: driver,
    }
}

fn off_reading(
    dev: &LogicalHidDevice,
    kind: PeripheralKind,
    default_name: &str,
    driver: &'static str,
) -> DriverReading {
    DriverReading {
        id: dev.id.clone(),
        kind,
        model_name: dev.display_name(default_name),
        connection: ConnectionMode::Wireless24G,
        percentage: None,
        charging: false,
        asleep_or_off: true,
        detail: "Desligado / em repouso".into(),
        driver_name: driver,
    }
}

pub fn try_poll(
    dev: &LogicalHidDevice,
    previous_by_id: &HashMap<String, PeripheralState>,
) -> Option<DriverReading> {
    match dev.vendor_id {
        STEELSERIES => poll_steelseries(dev),
        HP | KINGSTON => poll_hyperx(dev),
        CORSAIR => poll_corsair(dev),
        ASUS => poll_asus(dev),
        0x054C | 0x12BA => poll_sony_audio(dev, previous_by_id),
        0x3329 | 0x34F0 => poll_audeze_skullcandy(dev),
        0x0ECB => poll_jbl(dev),
        0x0B0E => poll_jabra(dev),
        0x047F => poll_poly(dev),
        0x1395 => poll_epos(dev),
        0x17EF => poll_lenovo(dev),
        0x3142 => poll_fifine(dev),
        0x35BB => poll_hecate(dev),
        0x0C45 | 0x05AC | 0x19F5 | 0x3434 | 0x362D | 0x413C | 0x342D => poll_keyboards_extra(dev),
        0x3837 | 0x291D => poll_mchose_extra(dev),
        0x373B | 0x391D | 0x372E | 0x9981 | 0x3710 | 0x3554 | 0x1915 | 0x0DB0 | 0x1E71
        | 0x2516 | 0x3057 | 0x36F9 | 0x3654 | 0x093A | 0x248A | 0x258A | 0x363C | 0x1EA7
        | 0x3537 => poll_mice_and_misc(dev),
        _ => None,
    }
}

/// Non-telemetry USB/2.4G status badges for Redragon K652GG-RGB-PRO & Redragon H510-PRO
/// when Bluetooth isn't active (superseded cleanly by BT in devices/mod.rs whenever BT connects!).
pub fn try_non_telemetry_status(dev: &LogicalHidDevice) -> Option<DriverReading> {
    // Redragon Azure K652GG-RGB-PRO: USB (258A:0049) / Dongle 2.4G (25A7:FA70)
    if dev.vid_pid() == (0x258A, 0x0049) {
        return Some(DriverReading {
            id: "redragon:k652".into(),
            kind: PeripheralKind::Keyboard,
            model_name: "Redragon Azure K652GG-RGB-PRO".into(),
            connection: ConnectionMode::Usb,
            percentage: None,
            charging: true,
            asleep_or_off: false,
            detail: "USB-C (Carregando) • Use Bluetooth p/ % exata".into(),
            driver_name: "redragon-k652",
        });
    }
    if dev.vid_pid() == (0x25A7, 0xFA70) {
        return Some(DriverReading {
            id: "redragon:k652".into(),
            kind: PeripheralKind::Keyboard,
            model_name: "Redragon Azure K652GG-RGB-PRO".into(),
            connection: ConnectionMode::Wireless24G,
            percentage: None,
            charging: false,
            asleep_or_off: false,
            detail: "Dongle 2.4GHz (sem telemetria) • Use Bluetooth p/ % exata".into(),
            driver_name: "redragon-k652",
        });
    }
    // Redragon H510-PRO (Zeus Pro): 040B:0897
    if dev.vid_pid() == (0x040B, 0x0897) {
        let is_usb = dev.product.to_ascii_lowercase().contains("usb")
            || dev.channels.iter().any(|c| c.usage_page == 0xF100 && c.input_len == 9);
        return Some(DriverReading {
            id: "redragon:h510_pro".into(),
            kind: PeripheralKind::Headset,
            model_name: "Redragon H510-PRO (Zeus Pro)".into(),
            connection: if is_usb {
                ConnectionMode::Usb
            } else {
                ConnectionMode::Wireless24G
            },
            percentage: None,
            charging: is_usb,
            asleep_or_off: false,
            detail: if is_usb {
                "USB-C (Carregando) • Use Bluetooth p/ % exata".into()
            } else {
                "Dongle 2.4GHz (sem telemetria) • Use Bluetooth p/ % exata".into()
            },
            driver_name: "redragon-h510",
        });
    }
    None
}

// ============================================================================
// STEELSERIES (Arctis, Nova, GameBuds, Apex Pro, Aerox, Prime, Rival)
// ============================================================================
fn aerox_parse(f: &[u8]) -> Option<Option<(u8, bool)>> {
    if f.len() < 2 {
        return None;
    }
    let raw = (f[1] & 0x7F) as i32;
    let lvl = (raw - 1) * 5;
    if !(0..=100).contains(&lvl) {
        return Some(None);
    }
    Some(Some((lvl as u8, (f[1] & 0x80) != 0)))
}

fn poll_steelseries(dev: &LogicalHidDevice) -> Option<DriverReading> {
    let nova_ch = || {
        dev.find_channel_iface(Some(0xFFC0), Some(0x01), Some(3))
            .or_else(|| dev.find_channel(0xFFC0, Some(0x01)))
    };

    match dev.product_id {
        // Arctis 1
        0x12B3 | 0x12B6 | 0x12D5 | 0x12D7 => {
            let ch = dev.find_channel_iface(Some(0xFF43), Some(0x0202), Some(3))?;
            let res = hid_exchange(ch, &[0x06, 0x12], 500, |f| {
                if f.len() < 4 { None } else if f[2] == 0x01 { Some(None) } else { Some(Some((f[3].min(100), false))) }
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis 1", false, p, c, "steelseries"),
                _ => off_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis 1", "steelseries"),
            })
        }
        // Arctis 7
        0x1252 | 0x1260 | 0x1280 | 0x12AD => {
            let ch = dev.find_channel_iface(Some(0xFF43), Some(0x0202), Some(5))?;
            let res = hid_exchange(ch, &[0x06, 0x18], 500, |f| {
                if f.len() >= 3 && f[2] <= 100 { Some((f[2], false)) } else { None }
            });
            Some(match res {
                Some((p, c)) => ok_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis 7", false, p, c, "steelseries"),
                None => off_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis 7", "steelseries"),
            })
        }
        // Arctis 7+
        0x220E | 0x2212 | 0x2216 | 0x2236 => {
            let ch = nova_ch()?;
            let res = hid_exchange(ch, &[0x00, 0xB0], 500, |f| {
                if f.len() < 4 { None } else if f[1] == 0x01 { Some(None) } else { Some(Some((scale(f[2], 0, 4), f[3] == 0x01))) }
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis 7+", false, p, c, "steelseries"),
                _ => off_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis 7+", "steelseries"),
            })
        }
        // Arctis 9
        0x12C2 | 0x12C4 => {
            let ch = dev.find_channel_iface(None, None, Some(0))?;
            let res = hid_exchange(ch, &[0x00, 0x20], 500, |f| {
                if f.len() < 5 { None } else if f[4] == 0xFF { Some(None) } else { Some(Some((scale(f[3], 0x64, 0x9A), f[4] == 0x01))) }
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis 9", false, p, c, "steelseries"),
                _ => off_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis 9", "steelseries"),
            })
        }
        // Arctis Nova 3P / Nova 5
        0x2269 | 0x226D | 0x2232 | 0x2253 | 0x2255 | 0x2264 => {
            let ch = nova_ch()?;
            let res = hid_exchange(ch, &[0x00, 0xB0], 500, |f| {
                if f.len() < 5 { None } else if f[1] == 0x02 { Some(None) } else { Some(Some((f[3].min(100), f[4] == 0x01))) }
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis Nova", false, p, c, "steelseries"),
                _ => off_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis Nova", "steelseries"),
            })
        }
        // Arctis Nova 7
        0x2202 | 0x2206 | 0x223A | 0x2258 | 0x227A | 0x227E | 0x229E | 0x22A1 | 0x22A4
        | 0x22A5 | 0x22A9 | 0x22AD | 0x220A | 0x22A7 | 0x2298 => {
            let ch = nova_ch()?;
            let discrete = matches!(dev.product_id, 0x2202 | 0x2206 | 0x220A | 0x223A | 0x227A | 0x22A4);
            let res = hid_exchange(ch, &[0x00, 0xB0], 500, |f| {
                if f.len() < 4 { None } else if f[3] == 0x00 { Some(None) } else {
                    let cap = if discrete { scale(f[2], 0, 4) } else { f[2].min(100) };
                    Some(Some((cap, f[3] == 0x01 || f[3] == 0x02)))
                }
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis Nova 7", false, p, c, "steelseries"),
                _ => off_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis Nova 7", "steelseries"),
            })
        }
        // Arctis Nova Pro Wireless
        0x12E0 | 0x12E5 | 0x225D => {
            let ch = dev.find_channel_iface(Some(0xFFC0), Some(0x01), Some(4))
                .or_else(|| dev.find_channel_iface(Some(0xFFC0), None, Some(4)))?;
            let res = hid_exchange(ch, &[0x06, 0xB0], 550, |f| {
                if f.len() < 16 || f[0] != 0x06 || f[1] != 0xB0 { None }
                else if f[15] == 0x01 { Some(None) }
                else if f[6] <= 8 { Some(Some((scale(f[6], 0, 8), f[15] == 0x02))) }
                else { None }
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis Nova Pro", false, p, c, "steelseries"),
                _ => off_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis Nova Pro", "steelseries"),
            })
        }
        // Nova Pro Omni / Nova Elite
        0x2290 | 0x2244 => {
            let ch = nova_ch()?;
            let req = pad(&[0x01, 0xB0], 64);
            let res = hid_exchange(ch, &req, 550, |f| {
                if f.len() < 16 || f[0] != 0x01 || f[1] != 0xB0 || f[6] > 100 { None }
                else if f[15] == 0x01 || f[6] == 0 { Some(None) }
                else { Some(Some((f[6], f[15] == 0x02))) }
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis Nova Elite", false, p, c, "steelseries"),
                _ => off_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis Nova Elite", "steelseries"),
            })
        }
        // Arctis GameBuds
        0x230A => {
            let ch = nova_ch()?;
            let res = hid_exchange(ch, &[0x00, 0xB0], 550, |f| {
                if f.len() < 7 || f[0] != 0xB0 { return None; }
                let mut buds = Vec::new();
                if f[3] == 3 && (1..=100).contains(&f[5]) { buds.push(f[5]); }
                if f[4] == 3 && (1..=100).contains(&f[6]) { buds.push(f[6]); }
                buds.into_iter().min().map(|m| Some((m, false))).or(Some(None))
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis GameBuds", false, p, c, "steelseries"),
                _ => off_reading(dev, PeripheralKind::Headset, "SteelSeries Arctis GameBuds", "steelseries"),
            })
        }
        // Apex Pro Wireless (dongle 1644/1624, cable 1646)
        0x1644 | 0x1624 | 0x1646 => {
            let ch = nova_ch()?;
            let wired = dev.product_id == 0x1646;
            if !wired {
                let linked = hid_exchange(ch, &pad(&[0x00, 0xBC], 65), 400, |f| {
                    if f.len() >= 2 && f[0] == 0xBC { Some(f[1] == 0x01) } else { None }
                }).unwrap_or(false);
                if !linked {
                    return Some(off_reading(dev, PeripheralKind::Keyboard, "SteelSeries Apex Pro Wireless", "steelseries"));
                }
            }
            let op = if wired { 0x92u8 } else { 0xD2u8 };
            let res = hid_exchange(ch, &pad(&[0x00, op], 65), 500, |f| {
                if f.len() >= 2 && f[0] == op { aerox_parse(f) } else { None }
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Keyboard, "SteelSeries Apex Pro Wireless", wired, p, c, "steelseries"),
                _ => off_reading(dev, PeripheralKind::Keyboard, "SteelSeries Apex Pro Wireless", "steelseries"),
            })
        }
        // Aerox 3 Wireless Gen 2 (1890 dongle, 1892 cable)
        0x1890 | 0x1892 => {
            let ch = dev.find_channel_iface(None, None, Some(3))?;
            let wired = dev.product_id == 0x1892;
            let op = if wired { 0x92u8 } else { 0xD2u8 };
            let res = hid_exchange(ch, &[0x00, op], 500, |f| {
                if f.len() < 3 || f[0] != op || f[2] == 0xFF || f[2] > 100 { None }
                else if f[2] == 0 { Some(None) }
                else { Some(Some((f[2], f[1] == 1))) }
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Mouse, "SteelSeries Aerox 3 Gen 2", wired, p, c, "steelseries"),
                _ => off_reading(dev, PeripheralKind::Mouse, "SteelSeries Aerox 3 Gen 2", "steelseries"),
            })
        }
        // Rival 650 Wireless (1726 dongle, 172B cable) & Rival 3 Wireless (1830/1872)
        0x1726 | 0x172B | 0x1830 | 0x1872 => {
            let iface = if matches!(dev.product_id, 0x1726 | 0x172B) { 0 } else { 3 };
            let ch = dev.find_channel_iface(None, None, Some(iface))?;
            let wired = dev.product_id == 0x172B;
            let res = hid_exchange(ch, &[0x00, 0xAA, 0x01], 500, |f| {
                if f.len() < 3 { None }
                else if f[0] == 0 || f[0] > 100 { Some(None) }
                else { Some(Some((f[0], f[2] != 0))) }
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Mouse, "SteelSeries Rival Wireless", wired, p, c, "steelseries"),
                _ => off_reading(dev, PeripheralKind::Mouse, "SteelSeries Rival Wireless", "steelseries"),
            })
        }
        // Rival Pro (1880)
        0x1880 => {
            let ch = dev.find_channel_iface(None, None, Some(2))?;
            let res = hid_exchange(ch, &[0x00, 0x92], 500, |f| {
                if f.len() >= 3 && f[0] == 0x92 && (1..=100).contains(&f[2]) { Some((f[2], false)) } else { None }
            });
            Some(match res {
                Some((p, c)) => ok_reading(dev, PeripheralKind::Mouse, "SteelSeries Rival Pro", false, p, c, "steelseries"),
                None => off_reading(dev, PeripheralKind::Mouse, "SteelSeries Rival Pro", "steelseries"),
            })
        }
        // Aerox & Prime Wireless (dongles & cables)
        0x1838 | 0x1878 | 0x1852 | 0x185C | 0x1860 | 0x1858 | 0x1874 | 0x1840 | 0x1848
        | 0x183A | 0x187A | 0x1854 | 0x185E | 0x1862 | 0x185A | 0x1876 | 0x1842 | 0x184A => {
            let ch = dev.find_channel_iface(None, None, Some(3))?;
            let wired = matches!(
                dev.product_id,
                0x183A | 0x187A | 0x1854 | 0x185E | 0x1862 | 0x185A | 0x1876 | 0x1842 | 0x184A
            );
            let op = if wired { 0x92u8 } else { 0xD2u8 };
            let res = hid_exchange(ch, &[0x00, op], 500, aerox_parse);
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Mouse, "SteelSeries Aerox / Prime", wired, p, c, "steelseries"),
                _ => off_reading(dev, PeripheralKind::Mouse, "SteelSeries Aerox / Prime", "steelseries"),
            })
        }
        _ => None,
    }
}

// ============================================================================
// HYPERX (Cloud Alpha, Alpha 2, Flight, Flight S, Core, II, II Core, III, III S, Stinger 2, Pulsefire)
// ============================================================================
fn poll_hyperx_alpha2_steps(dev: &LogicalHidDevice, ch: &HidDeviceInfo, kind: PeripheralKind, name: &str) -> DriverReading {
    let on = hid_exchange(ch, &pad(&[0x52, 0x01], 64), 450, |f| {
        if f.len() >= 3 && f[0] == 0x53 && f[1] == 0x01 { Some(f[2] != 0) } else { None }
    }).unwrap_or(false);
    if on {
        if let Some((pct, chg)) = hid_exchange(ch, &pad(&[0x50, 0x02], 64), 500, |f| {
            if f.len() >= 4 && f[0] == 0x51 && f[1] == 0x02 && (1..=100).contains(&f[2]) {
                Some((f[2], f[3] == 1))
            } else {
                None
            }
        }) {
            return ok_reading(dev, kind, name, false, pct, chg, "hyperx");
        }
    }
    off_reading(dev, kind, name, "hyperx")
}

fn poll_hyperx(dev: &LogicalHidDevice) -> Option<DriverReading> {
    let first_vendor = || {
        dev.vendor_channels()
            .into_iter()
            .find(|c| c.output_len > 0 && c.input_len > 0)
            .or_else(|| dev.channels.first())
    };

    match dev.vid_pid() {
        // Cloud Alpha Wireless
        (HP, 0x098D) => {
            let ch = first_vendor()?;
            let on = hid_exchange(ch, &pad(&[0x21, 0xBB, 0x03], 31), 450, |f| {
                if f.len() >= 4 && f[0] == 0x21 && f[1] == 0xBB && f[2] == 0x03 { Some(f[3] != 0x01) } else { None }
            }).unwrap_or(false);
            if on {
                let chg = hid_exchange(ch, &pad(&[0x21, 0xBB, 0x0C], 31), 400, |f| {
                    if f.len() >= 4 && f[0] == 0x21 && f[1] == 0xBB && f[2] == 0x0C { Some(f[3] == 0x01) } else { None }
                }).unwrap_or(false);
                if let Some(pct) = hid_exchange(ch, &pad(&[0x21, 0xBB, 0x0B], 31), 450, |f| {
                    if f.len() >= 4 && f[0] == 0x21 && f[1] == 0xBB && f[2] == 0x0B && f[3] > 0 { Some(f[3].min(100)) } else { None }
                }) {
                    return Some(ok_reading(dev, PeripheralKind::Headset, "HyperX Cloud Alpha Wireless", false, pct, chg, "hyperx"));
                }
            }
            Some(off_reading(dev, PeripheralKind::Headset, "HyperX Cloud Alpha Wireless", "hyperx"))
        }
        // Cloud Alpha 2 Wireless
        (HP, 0x08BE) => {
            let ch = dev.find_channel(0xFF13, Some(0xFF00)).or_else(first_vendor)?;
            Some(poll_hyperx_alpha2_steps(dev, ch, PeripheralKind::Headset, "HyperX Cloud Alpha 2"))
        }
        // Pulsefire Haste 2 Wireless
        (HP, 0x0F98 | 0x0D97 | 0x0AB5) => {
            let ch = dev.find_channel(0xFF00, Some(0x01)).or_else(first_vendor)?;
            Some(poll_hyperx_alpha2_steps(dev, ch, PeripheralKind::Mouse, "HyperX Pulsefire Haste 2"))
        }
        // Cloud Flight (Kingston & HP)
        (KINGSTON, 0x16C4 | 0x1723 | 0x1749) | (HP, 0x0E90) => {
            let ch = first_vendor()?;
            let res = hid_exchange(ch, &pad(&[0x21, 0xFF, 0x05], 20), 500, |f| {
                if f.len() == 15 || f.len() == 20 {
                    let mv = ((f[3] as u16) << 8) | (f[4] as u16);
                    if mv > 0 {
                        return Some((from_voltage(mv, CLOUD_FLIGHT_CURVE), mv > 0x100B));
                    }
                }
                None
            });
            Some(match res {
                Some((p, c)) => ok_reading(dev, PeripheralKind::Headset, "HyperX Cloud Flight", false, p, c, "hyperx"),
                None => off_reading(dev, PeripheralKind::Headset, "HyperX Cloud Flight", "hyperx"),
            })
        }
        // Cloud Flight S / Kingston Cloud II Wireless
        (KINGSTON, 0x16EA | 0x16EB | 0x1718 | 0x0B92) => {
            let ch = dev.find_channel(0xFF13, Some(0x01)).or_else(first_vendor)?;
            let req = pad(&[0x06, 0x00, 0x02, 0x00, 0x9A, 0x00, 0x00, 0x68, 0x4A, 0x8E, 0x0A, 0x00, 0x00, 0x00, 0xBB, 0x02], 62);
            let res = hid_exchange(ch, &req, 550, |f| {
                if f.len() < 8 || f[0] == 0x0A || f[2] != 0xBB || f[3] != 0x02 { None }
                else if f[7] == 0 || f[7] > 100 { Some(None) }
                else { Some(Some(f[7])) }
            });
            Some(match res {
                Some(Some(p)) => ok_reading(dev, PeripheralKind::Headset, "HyperX Cloud Flight S", false, p, false, "hyperx"),
                _ => off_reading(dev, PeripheralKind::Headset, "HyperX Cloud Flight S", "hyperx"),
            })
        }
        // Cloud III Wireless & Cloud II Core Wireless
        (HP, 0x05B7 | 0x0C9D | 0x0FCC | 0x0995 | 0x0795 | 0x069F) => {
            let ch = dev.find_channel(0xFF13, Some(0x01)).or_else(first_vendor)?;
            let req = pad(&[0x66, 0x89], 52);
            let res = hid_exchange(ch, &req, 500, |f| {
                if f.len() < 5 || f[0] != 0x66 || f[1] != 0x89 { None }
                else if f[4] > 100 { Some(None) }
                else { Some(Some(f[4])) }
            });
            let default_name = if matches!(dev.product_id, 0x0995 | 0x0795 | 0x069F) {
                "HyperX Cloud II Core Wireless"
            } else {
                "HyperX Cloud III Wireless"
            };
            Some(match res {
                Some(Some(p)) => ok_reading(dev, PeripheralKind::Headset, default_name, dev.product_id == 0x0795, p, dev.product_id == 0x0795, "hyperx"),
                _ => off_reading(dev, PeripheralKind::Headset, default_name, "hyperx"),
            })
        }
        // Cloud III S Wireless
        (HP, 0x06BE | 0x02CC) => {
            let ch = dev.find_channel(0x01C0, Some(0x01)).or_else(first_vendor)?;
            let req = pad(&[0x0C, 0x02, 0x03, 0x01, 0x00, 0x06], 52);
            let res = hid_exchange(ch, &req, 500, |f| {
                if f.len() < 7 || f[0] != 0x0C || f[5] != 0x06 { None }
                else if f[6] > 100 { Some(None) }
                else { Some(Some(f[6])) }
            });
            Some(match res {
                Some(Some(p)) => ok_reading(dev, PeripheralKind::Headset, "HyperX Cloud III S Wireless", false, p, false, "hyperx"),
                _ => off_reading(dev, PeripheralKind::Headset, "HyperX Cloud III S Wireless", "hyperx"),
            })
        }
        // Cloud II Wireless (HP) & Cloud Stinger 2 Wireless
        (HP, 0x0696 | 0x018B | 0x0D93) => {
            let stinger = dev.product_id == 0x0D93;
            let ch = if stinger {
                dev.find_channel(0xFF90, Some(0x0303))
            } else {
                dev.find_channel_iface(Some(0xFF90), Some(0x0303), Some(0))
                    .or_else(|| dev.find_channel(0xFF90, Some(0x0303)))
            }?;
            let len = if stinger { 20 } else { 52 };
            let pct = hid_exchange(ch, &pad(&[0x06, 0xFF, 0xBB, 0x02, 0x00], len), 500, |f| {
                if f.len() >= 8 && f[0] == 0x06 && f[1] == 0xFF && f[2] == 0xBB && f[3] == 0x02 {
                    Some(f[7].min(100))
                } else {
                    None
                }
            });
            let name = if stinger { "HyperX Cloud Stinger 2" } else { "HyperX Cloud II Wireless" };
            if let Some(p) = pct {
                let chg = hid_exchange(ch, &pad(&[0x06, 0xFF, 0xBB, 0x03, 0x00], len), 400, |f| {
                    if f.len() >= 8 && f[0] == 0x06 && f[1] == 0xFF && f[2] == 0xBB && f[3] == 0x03 {
                        Some(f[4] == 1)
                    } else {
                        None
                    }
                }).unwrap_or(false);
                return Some(ok_reading(dev, PeripheralKind::Headset, name, false, p, chg, "hyperx"));
            }
            Some(off_reading(dev, PeripheralKind::Headset, name, "hyperx"))
        }
        // Cloud Core Wireless (Avnera)
        (KINGSTON, 0x173F | 0x1740) => {
            let ch = dev.find_channel(0xFF00, Some(0x01)).or_else(first_vendor)?;
            let req = pad(&[0xFF, 0x07, 0x00, 0xFD, 0x04, 0x0C, 0xF1, 0x02, 0x01, 0x04, 0xF0, 0x0C], 64);
            let res = hid_feature_exchange(ch, Some(&req), 0xFF, 64, 20, 8, |f| {
                if f.len() < 13 || f[0] != 0xFF || f[1] != 0x12 || f[3] != 0xFE { return None; }
                let mv = (f[11] as u16) | ((f[12] as u16) << 8);
                if !(2500..=4500).contains(&mv) { return if mv == 0 { Some(None) } else { None }; }
                Some(Some((from_voltage(mv, CLOUD_FLIGHT_CURVE), f[9] == 0x05)))
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, "HyperX Cloud Core Wireless", false, p, c, "hyperx"),
                _ => off_reading(dev, PeripheralKind::Headset, "HyperX Cloud Core Wireless", "hyperx"),
            })
        }
        // Pulsefire Dart (16E1 dongle, 16E2 cable)
        (KINGSTON, 0x16E1 | 0x16E2) => {
            let ch = dev.find_channel(0xFF00, None).or_else(|| dev.find_channel(0xFF13, None))?;
            let wired = dev.product_id == 0x16E2;
            let res = hid_exchange(ch, &pad(&[0x00, 0x51], 65), 500, |f| {
                if f.len() >= 6 && f[0] == 0x51 && (1..=100).contains(&f[4]) {
                    Some((f[4], f[5] == 1))
                } else {
                    None
                }
            });
            Some(match res {
                Some((p, c)) => ok_reading(dev, PeripheralKind::Mouse, "HyperX Pulsefire Dart", wired, p, c, "hyperx"),
                None => off_reading(dev, PeripheralKind::Mouse, "HyperX Pulsefire Dart", "hyperx"),
            })
        }
        _ => None,
    }
}

// ============================================================================
// CORSAIR (Void, Void v2, HS80, Virtuoso, Slipstream, K65 PLUS, SABRE v3, NIGHTSWORD v2, cables)
// ============================================================================
fn bragi_get(ch: &HidDeviceInfo, unnumbered: bool, target: u8, prop: u8) -> Option<Option<u16>> {
    let req = if unnumbered {
        pad(&[0x00, 0x02, target, 0x02, prop, 0x00], 65)
    } else {
        pad(&[0x02, target, 0x02, prop, 0x00], 64)
    };
    let expected_src = if target == 0x09 { 0x01 } else { 0x00 };
    hid_exchange(ch, &req, 450, |f| {
        if f.len() < 6 || f[0] != 0x01 || f[2] != 0x02 {
            return None;
        }
        if f[3] == 0x05 {
            return Some(None);
        }
        if f[1] != expected_src || f[3] != 0x00 {
            return None;
        }
        Some(Some((f[4] as u16) | ((f[5] as u16) << 8)))
    })
}

fn olh_get(ch: &HidDeviceInfo, target: u8, prop: u8) -> Option<Option<u16>> {
    let req = pad(&[0x00, target, 0x02, prop], 65);
    let expected_src = target.wrapping_sub(0x08);
    hid_exchange(ch, &req, 450, |f| {
        if f.len() < 5 || f[0] != expected_src || f[1] != 0x02 {
            return None;
        }
        if f[2] == 0x05 {
            return Some(None);
        }
        if f[2] != 0x00 {
            return None;
        }
        Some(Some((f[3] as u16) | ((f[4] as u16) << 8)))
    })
}

fn tenths_to_pct(val: u16) -> Option<u8> {
    if (1..=1000).contains(&val) {
        Some(((val + 5) / 10).min(100) as u8)
    } else {
        None
    }
}

fn poll_corsair(dev: &LogicalHidDevice) -> Option<DriverReading> {
    let ff42_01 = || dev.find_channel(0xFF42, Some(0x01)).or_else(|| dev.find_channel(0xFF42, None));

    match dev.product_id {
        // Void Wireless v2, HS80 MAX, Virtuoso MAX
        0x2A08 | 0x0A97 | 0x2A02 | 0x2A03 | 0x2A0F | 0x2A0C | 0x2A05 | 0x2A12 => {
            let ch = ff42_01()?;
            let _ = bragi_get(ch, true, 0x08, 0x13);
            let _ = bragi_get(ch, true, 0x08, 0x12);
            let _ = bragi_get(ch, true, 0x09, 0x12);
            if let Some(Some(v)) = bragi_get(ch, true, 0x09, 0x0F) {
                if let Some(pct) = tenths_to_pct(v) {
                    return Some(ok_reading(dev, PeripheralKind::Headset, "Corsair Wireless Headset", false, pct, false, "corsair-bragi"));
                }
            }
            Some(off_reading(dev, PeripheralKind::Headset, "Corsair Wireless Headset", "corsair-bragi"))
        }
        // Void Wireless v2 cable
        0x2A09 => {
            let ch = ff42_01()?;
            if let Some(Some(v)) = bragi_get(ch, true, 0x08, 0x0F) {
                if let Some(pct) = tenths_to_pct(v) {
                    return Some(ok_reading(dev, PeripheralKind::Headset, "Corsair Void Wireless v2", true, pct, pct < 100, "corsair-bragi"));
                }
            }
            None
        }
        // Virtuoso SE/XT & HS80 RGB (wireless & cable)
        0x0A3E | 0x0A3D | 0x0A40 | 0x0A64 | 0x0A6B | 0x0A3F | 0x0A69 | 0x0A62 => {
            let ch = ff42_01()?;
            let wired = matches!(dev.product_id, 0x0A69 | 0x0A62);
            let target = if wired { 0x08 } else { 0x09 };
            if let Some(Some(v)) = bragi_get(ch, false, target, 0x0F) {
                if let Some(pct) = tenths_to_pct(v) {
                    return Some(ok_reading(dev, PeripheralKind::Headset, "Corsair HS80 / Virtuoso", wired, pct, wired && pct < 100, "corsair-bragi"));
                }
            }
            Some(off_reading(dev, PeripheralKind::Headset, "Corsair HS80 / Virtuoso", "corsair-bragi"))
        }
        // Classic Void & Virtuoso (0xFFC5:01 interface 3)
        0x1B1C | 0x1B27 | 0x0A14 | 0x0A16 | 0x0A17 | 0x0A1D | 0x0A1A | 0x1B2A | 0x1B23
        | 0x1B29 | 0x0A55 | 0x0A51 | 0x0A52 | 0x0A38 | 0x0A4F | 0x0A2B | 0x0A75 | 0x0A56 => {
            let ch = dev.find_channel_iface(Some(0xFFC5), Some(0x01), Some(3))
                .or_else(|| dev.find_channel(0xFFC5, Some(0x01)))?;
            let res = hid_exchange(ch, &[0xC9, 0x64], 500, |f| {
                if f.len() < 5 || f[0] != 100 { None }
                else if f[4] == 0 { Some(None) }
                else { Some(Some(((f[2] & 0x7F).min(100), f[4] == 4 || f[4] == 5))) }
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, "Corsair Void / Virtuoso", false, p, c, "corsair-void"),
                _ => off_reading(dev, PeripheralKind::Headset, "Corsair Void / Virtuoso", "corsair-void"),
            })
        }
        // Slipstream receivers (mice) & K65 PLUS Wireless dongle
        0x1BDC | 0x1B7F | 0x1BA6 | 0x1B81 | 0x1B66 | 0x1B65 | 0x2B00 | 0x1B94 | 0x2B07 => {
            let ch = ff42_01()?;
            let kind = if dev.product_id == 0x2B07 { PeripheralKind::Keyboard } else { PeripheralKind::Mouse };
            let name = if dev.product_id == 0x2B07 { "Corsair K65 PLUS Wireless" } else { "Corsair Slipstream Mouse" };
            let val = olh_get(ch, 0x09, 0x0F).or_else(|| bragi_get(ch, true, 0x09, 0x0F));
            if let Some(Some(v)) = val {
                if let Some(pct) = tenths_to_pct(v) {
                    return Some(ok_reading(dev, kind, name, false, pct, false, "corsair-slipstream"));
                }
            }
            Some(off_reading(dev, kind, name, "corsair-slipstream"))
        }
        // SABRE v3 PRO (2B42 wireless, 2B43 cable) & NIGHTSWORD v2 cable (2B1C)
        0x2B42 | 0x2B43 | 0x2B1C => {
            let ch = ff42_01()?;
            let wired = dev.product_id != 0x2B42;
            let ep = if wired { 0x00u8 } else { 0x01u8 };
            let len = if wired { 65 } else { 513 };
            let req = pad(&[0x00, ep, 0x01, 0x01, 0x02, 0x0F], len);
            let res = hid_exchange(ch, &req, 500, |f| {
                if f.len() < 7 || f[0] != ep || f[2] != 0x01 || f[3] != 0x02 { None }
                else if f[4] != 0x00 { Some(None) }
                else { tenths_to_pct((f[5] as u16) | ((f[6] as u16) << 8)).map(Some) }
            });
            Some(match res {
                Some(Some(p)) => ok_reading(dev, PeripheralKind::Mouse, "Corsair SABRE / NIGHTSWORD", wired, p, wired && p < 100, "corsair-v2"),
                _ => off_reading(dev, PeripheralKind::Mouse, "Corsair SABRE / NIGHTSWORD", "corsair-v2"),
            })
        }
        // Wireless mice & keyboards on cable
        0x1BB5 | 0x1BD6 | 0x1B80 | 0x1B7E | 0x1B4C | 0x1B5E | 0x1BB8 | 0x1BDB | 0x2B22
        | 0x1BF1 | 0x2B08 | 0x1BF2 | 0x1BB2 | 0x2B32 | 0x2B2E | 0x1B98 | 0x2B02 | 0x2B10
        | 0x2B11 | 0x2B23 | 0x1BAB | 0x1BB6 | 0x2B04 => {
            let ch = ff42_01()?;
            let is_kb = matches!(dev.product_id, 0x2B02 | 0x2B10 | 0x2B11 | 0x2B23 | 0x1BAB | 0x1BB6 | 0x2B04);
            let kind = if is_kb { PeripheralKind::Keyboard } else { PeripheralKind::Mouse };
            let val = olh_get(ch, 0x08, 0x0F).or_else(|| bragi_get(ch, true, 0x08, 0x0F));
            if let Some(Some(v)) = val {
                if let Some(pct) = tenths_to_pct(v) {
                    return Some(ok_reading(dev, kind, "Corsair Wireless", true, pct, pct < 100, "corsair-cable"));
                }
            }
            None
        }
        _ => None,
    }
}

// ============================================================================
// ASUS ROG & TUF (19+ Mice, Claymore/Azoth/Scope/Falchion KBs, Delta II/Strix Go/TUF H3)
// ============================================================================
fn poll_asus(dev: &LogicalHidDevice) -> Option<DriverReading> {
    let pid = dev.product_id;

    // 1. ROG Delta II, Pelta, Cetra SpeedNova headsets
    if matches!(pid, 0x1AFA | 0x1D41 | 0x1B84 | 0x1AD3) {
        let ch = dev.find_channel(0xFF00, Some(0x01))?;
        let res = hid_exchange(ch, &pad(&[0xCC, 0x12, 0x07], 64), 550, |f| {
            if f.len() < 9 || f[0] != 0xCC { return None; }
            if (f[1] == 0xFF && f[2] == 0xAA) || (f[1] == 0x12 && f[2] == 0x07 && f[5] == 0xFF && f[6] == 0xAA) {
                return Some(None);
            }
            if f[1] == 0x12 && f[2] == 0x07 && f[6] <= 100 { Some(Some(f[6])) } else { None }
        });
        if let Some(Some(pct)) = res {
            let chg = hid_exchange(ch, &pad(&[0xCC, 0x12, 0x08], 64), 400, |f| {
                if f.len() >= 6 && f[0] == 0xCC && f[1] == 0x12 && f[2] == 0x08 { Some(f[5] == 1) } else { None }
            }).unwrap_or(false);
            return Some(ok_reading(dev, PeripheralKind::Headset, "ASUS ROG Headset", false, pct, chg, "asus"));
        }
        return Some(off_reading(dev, PeripheralKind::Headset, "ASUS ROG Headset", "asus"));
    }

    // 2. ROG Strix Go 2.4 (18D6 wireless, 18D7 cable) & TUF Gaming H3 (1963)
    if matches!(pid, 0x18D6 | 0x18D7 | 0x1963) {
        let ch = dev.vendor_channels().into_iter().next().or_else(|| dev.channels.first())?;
        if pid == 0x1963 {
            let req = pad(&[0xFF, 0x07, 0x00, 0xFD, 0x04, 0x0C, 0xF1, 0x02, 0x01], 64);
            let res = hid_feature_exchange(ch, Some(&req), 0xFF, 64, 50, 4, |f| {
                if f.len() < 13 || f[0] != 0xFF || f[1] != 0x12 || f[3] != 0xFE || f[9] == 0x0A { return None; }
                let mv = (f[11] as u16) | ((f[12] as u16) << 8);
                if !(2500..=4500).contains(&mv) { return if mv == 0 { Some(None) } else { None }; }
                let p = (((from_voltage(mv, LI_ION) as u16 + 24) / 25) * 25).min(100) as u8;
                Some(Some((p, f[9] == 0x05)))
            });
            return Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, "ASUS TUF Gaming H3 Wireless", false, p, c, "asus"),
                _ => off_reading(dev, PeripheralKind::Headset, "ASUS TUF Gaming H3 Wireless", "asus"),
            });
        }
        let wired = pid == 0x18D7;
        let req = pad(&[0xFF, 0x08, 0x00, 0xFD, 0x04, 0x12, 0xF1, 0x03, 0x52, 0x01], 64);
        let res = hid_feature_exchange(ch, Some(&req), 0xFF, 64, 35, 3, |f| {
            if f.len() < 13 || f[0] != 0xFF { return None; }
            if f[1] == 0x00 { return Some(None); }
            if f[1] != 0x1B { return None; }
            let chg = wired || f[9] == 0x0A;
            let raw = (f[11] as u16) | ((f[12] as u16) << 8);
            if !(2500..=4500).contains(&raw) { return if raw == 0 { Some(None) } else { None }; }
            let mv = raw.saturating_sub(if chg { 160 } else { 0 });
            let cap = if mv >= 4100 { 100 } else if mv >= 3800 { 75 } else if mv >= 3700 { 50 } else if mv >= 3500 { 25 } else { 10 };
            Some(Some((cap, chg)))
        });
        return Some(match res {
            Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, "ASUS ROG Strix Go 2.4", wired, p, c, "asus"),
            _ => off_reading(dev, PeripheralKind::Headset, "ASUS ROG Strix Go 2.4", "asus"),
        });
    }

    // 3. ROG Keyboards (Claymore II, Azoth, Strix Scope, Falchion)
    if matches!(
        pid,
        0x196B | 0x1A83 | 0x1A85 | 0x1C24 | 0x1C25 | 0x1B3F | 0x1CEF | 0x1AAE | 0x1B78 | 0x1A07
            | 0x193C | 0x193E | 0x1B04
    ) {
        let ch = dev.find_channel(0xFF00, Some(0x01))?;
        let lvl_at = if matches!(pid, 0x193C | 0x193E | 0x1B04) { 10 } else { 5 };
        let res = hid_exchange(ch, &pad(&[0x00, 0x12, 0x01], 65), 550, |f| {
            if (f.len() >= 2 && f[0] == 0xFF && f[1] == 0xAA)
                || (f.len() >= 7 && f[0] == 0x12 && f[5] == 0xFF && f[6] == 0xAA)
            {
                return Some(None);
            }
            if f.len() > lvl_at && f.len() >= 9 && f[0] == 0x12 && f[1] == 0x01 && (1..=100).contains(&f[lvl_at]) {
                return Some(Some((f[lvl_at], f[8] == 1)));
            }
            None
        });
        return Some(match res {
            Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Keyboard, "ASUS ROG Keyboard", false, p, c, "asus"),
            _ => off_reading(dev, PeripheralKind::Keyboard, "ASUS ROG Keyboard", "asus"),
        });
    }

    // 4. ASUS ROG / TUF Mice (OMNI 1ACE, Harpe II 1AD0, Gladius III 1A72 + 19 wired/wireless models)
    let is_report3 = matches!(pid, 0x1ACE | 0x1AD0);
    let is_asus_mouse = is_report3
        || matches!(
            pid,
            0x1A72 | 0x1A1A | 0x1A18 | 0x197F | 0x197D | 0x1A70 | 0x1B0C | 0x1B0A | 0x1A94
                | 0x1A92 | 0x1B67 | 0x1B63 | 0x1C69 | 0x1B16 | 0x1C0C | 0x1D4C | 0x1A68 | 0x1A66
                | 0x1A24 | 0x1CD3 | 0x1CD5 | 0x1979 | 0x1977 | 0x19F4 | 0x1A8D | 0x1AF5 | 0x1AF3
                | 0x1C57 | 0x1C56
        );
    if !is_asus_mouse {
        return None;
    }

    let iface = match pid {
        0x1A24 => Some(2),
        0x1CD3 | 0x1CD5 => Some(3),
        0x1ACE | 0x1AD0 | 0x1A72 => None,
        _ => Some(0),
    };
    let ch = dev
        .find_channel_iface(Some(0xFF01), None, iface)
        .or_else(|| dev.find_channel(0xFF01, None))
        .or_else(|| dev.find_channel_iface(None, None, iface))?;

    let req = if is_report3 {
        pad(&[0x03, 0x12, 0x07], 64)
    } else if matches!(pid, 0x1B63 | 0x1C69 | 0x1C0C | 0x1D4C) {
        pad(&[0x00, 0x12, 0x07], 64)
    } else {
        pad(&[0x00, 0x12, 0x07], 65)
    };
    let wired = matches!(
        pid,
        0x1A18 | 0x197D | 0x1A70 | 0x1B0A | 0x1A92 | 0x1B67 | 0x1B63 | 0x1C69 | 0x1B16 | 0x1C0C
            | 0x1D4C | 0x1A66 | 0x1CD5 | 0x1977 | 0x1AF3 | 0x1C56
    );

    let res = hid_exchange(ch, &req, 550, |f| {
        let o = if f.first() == Some(&0x03) { 1 } else { 0 };
        if f.len() >= o + 2 && f[o] == 0xFF && f[o + 1] == 0xAA {
            return Some(None);
        }
        if f.len() < o + 10 || f[o] != 0x12 || f[o + 1] != 0x07 {
            return None;
        }
        let chg = f[o + 9] != 0;
        let pct = f[o + 4];
        if pct > 100 || (pct == 0 && !chg) {
            return Some(None);
        }
        Some(Some((pct, chg)))
    });

    Some(match res {
        Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Mouse, "ASUS ROG Mouse", wired, p, c, "asus"),
        _ => off_reading(dev, PeripheralKind::Mouse, "ASUS ROG Mouse", "asus"),
    })
}

// ============================================================================
// SONY AUDIO (PULSE 3D, Gold, Platinum, INZONE Buds, INZONE H5, INZONE H9 II)
// ============================================================================
fn poll_sony_audio(
    dev: &LogicalHidDevice,
    previous_by_id: &HashMap<String, PeripheralState>,
) -> Option<DriverReading> {
    // 1. Sony PULSE 3D (054C:0D5E) / Gold (12BA:0035) / Platinum (12BA:0050)
    if dev.vid_pid() == (0x054C, 0x0D5E) || (dev.vendor_id == 0x12BA && matches!(dev.product_id, 0x0035 | 0x0050)) {
        let ch = dev.find_channel(0xFF01, Some(0x20))?;
        let name = if dev.vendor_id == 0x054C { "Sony PULSE 3D" } else { "Sony Wireless Headset" };
        if let Some(h) = HidHandle::open_feature(&ch.path) {
            let mut buf = [0u8; 8];
            buf[0] = 0xB0;
            if h.get_input_report(&mut buf) && buf[0] == 0xB0 {
                let connected = (buf[4] & 0x08) != 0;
                if !connected {
                    return Some(off_reading(dev, PeripheralKind::Headset, name, "sony-pulse3d"));
                }
                if buf[3] == 0x80 {
                    let prev_pct = previous_by_id.get(&dev.id).and_then(|p| p.percentage);
                    return Some(DriverReading {
                        id: dev.id.clone(),
                        kind: PeripheralKind::Headset,
                        model_name: dev.display_name(name),
                        connection: ConnectionMode::Wireless24G,
                        percentage: prev_pct,
                        charging: true,
                        asleep_or_off: false,
                        detail: "Sony PULSE (Carregando)".into(),
                        driver_name: "sony-pulse3d",
                    });
                }
                if (1..=100).contains(&buf[3]) {
                    return Some(ok_reading(dev, PeripheralKind::Headset, name, false, buf[3], false, "sony-pulse3d"));
                }
            }
        }
        return Some(off_reading(dev, PeripheralKind::Headset, name, "sony-pulse3d"));
    }

    // 2. Sony INZONE Buds (054C:0EC2), INZONE H5 (054C:0EBF), INZONE H9 II (054C:0FA8)
    if dev.vendor_id == 0x054C && matches!(dev.product_id, 0x0EC2 | 0x0EBF | 0x0FA8) {
        let is_buds = dev.product_id == 0x0EC2;
        let channels: Vec<&HidDeviceInfo> = if is_buds {
            dev.find_channel(0xFF04, Some(0x0001)).into_iter().collect()
        } else {
            [0x0001u16, 0x0002]
                .into_iter()
                .filter_map(|u| dev.find_channel(0xFF04, Some(u)))
                .collect()
        };
        if channels.is_empty() {
            return None;
        }
        let name = match dev.product_id {
            0x0EC2 => "Sony INZONE Buds",
            0x0EBF => "Sony INZONE H5",
            _ => "Sony INZONE H9 II",
        };
        for ch in channels {
            let tid = INZONE_TID.fetch_add(1, Ordering::Relaxed);
            let mut body = vec![0x02, 0x0C, 0x01, 0x00, 0xFC, 0x08, 0x96, 0xC3, 0x41, 0x04, 0x01, (tid & 0xFF) as u8, (tid >> 8) as u8];
            let sum = (body[6..].iter().map(|&b| b as u32).sum::<u32>() & 0xFF) as u8;
            body.push(sum);
            let req = pad(&body, 64);

            if is_buds {
                if let Some((pct, l, r, c)) = hid_exchange(ch, &req, 700, |f| {
                    if f.len() < 20 || f[0] != 0x02 || f[9] != 0x04 || f[10] != 0x10 { return None; }
                    if f[11] != (tid & 0xFF) as u8 || f[12] != (tid >> 8) as u8 { return None; }
                    let csum = (f[5..19].iter().map(|&b| b as u32).sum::<u32>() & 0xFF) as u8;
                    if f[19] != csum { return None; }
                    let left = (f[14] <= 100).then_some(f[14]);
                    let right = (f[16] <= 100).then_some(f[16]);
                    let case = (f[18] <= 100).then_some(f[18]);
                    let min_bud = match (left, right) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (Some(a), None) | (None, Some(a)) => Some(a),
                        (None, None) => None,
                    }?;
                    Some((min_bud, left, right, case))
                }) {
                    let mut parts = Vec::new();
                    if let Some(v) = l { parts.push(format!("E:{}%", v)); }
                    if let Some(v) = r { parts.push(format!("D:{}%", v)); }
                    if let Some(v) = c { parts.push(format!("Case:{}%", v)); }
                    return Some(DriverReading {
                        id: dev.id.clone(),
                        kind: PeripheralKind::Headset,
                        model_name: dev.display_name(name),
                        connection: ConnectionMode::Wireless24G,
                        percentage: Some(pct),
                        charging: false,
                        asleep_or_off: false,
                        detail: format!("INZONE Buds ({})", parts.join(" • ")),
                        driver_name: "sony-inzone",
                    });
                }
            } else if let Some(res) = hid_exchange(ch, &req, 700, |f| {
                if f.len() < 16 || f[0] != 0x02 { return None; }
                let len = f[1] as usize;
                if len + 1 >= f.len() || f[9] != 0x04 || f[10] != 0x10 { return None; }
                if f[11] != (tid & 0xFF) as u8 || f[12] != (tid >> 8) as u8 { return None; }
                let csum = (f[5..=len].iter().map(|&b| b as u32).sum::<u32>() & 0xFF) as u8;
                if f[len + 1] != csum { return None; }
                if f[14] == 0xFF { Some(None) } else if f[14] <= 100 { Some(Some((f[14], f[13] != 0))) } else { None }
            }) {
                return Some(match res {
                    Some((p, c)) => ok_reading(dev, PeripheralKind::Headset, name, false, p, c, "sony-inzone"),
                    None => off_reading(dev, PeripheralKind::Headset, name, "sony-inzone"),
                });
            }
        }
        return Some(off_reading(dev, PeripheralKind::Headset, name, "sony-inzone"));
    }

    None
}

// ============================================================================
// AUDEZE MAXWELL / MAXWELL 2 & SKULLCANDY PLYR (native HidD_GetInputReport!)
// ============================================================================
fn poll_audeze_skullcandy(dev: &LogicalHidDevice) -> Option<DriverReading> {
    let matched = (dev.vendor_id == 0x3329
        && matches!(dev.product_id, 0x4B19 | 0x4B18 | 0x4B29 | 0x4B28 | 0x4B1E | 0x4BA9))
        || (dev.vendor_id == 0x34F0 && matches!(dev.product_id, 0x3210 | 0x5310));
    if !matched {
        return None;
    }

    let name = if dev.vendor_id == 0x3329 {
        "Audeze Maxwell"
    } else {
        "Skullcandy PLYR"
    };
    let mut channels: Vec<&HidDeviceInfo> = dev.channels.iter().collect();
    channels.sort_by_key(|c| !(c.usage_page == 0xFF13 && c.usage == 0x01));

    // Message: [0x06, 7, 0x80, 0x05, 0x5A, 0x03, 0x00, 0xD6, 0x0C, 0x00] padded to 62
    let req = pad(&[0x06, 0x07, 0x80, 0x05, 0x5A, 0x03, 0x00, 0xD6, 0x0C, 0x00], 62);

    for ch in channels {
        let h = match HidHandle::open_rw_overlapped(&ch.path).or_else(|| HidHandle::open_feature(&ch.path)) {
            Some(h) => h,
            None => continue,
        };
        if !h.set_output_report(&req) && !h.write_padded(&req, 62, 150) {
            continue;
        }
        let mut stream = Vec::new();
        for _ in 0..7 {
            thread::sleep(Duration::from_millis(25));
            let mut rep = vec![0u8; 62];
            rep[0] = 0x07;
            if h.get_input_report(&mut rep) {
                let flen = (rep[1] as usize).min(rep.len().saturating_sub(3));
                if flen > 0 {
                    stream.extend_from_slice(&rep[3..3 + flen]);
                }
            }
        }
        let mut i = 0usize;
        while i + 4 <= stream.len() {
            if stream[i] != 0x05 {
                i += 1;
                continue;
            }
            let ty = stream[i + 1];
            let sz = (stream[i + 2] as usize) | ((stream[i + 3] as usize) << 8);
            if i + 4 + sz > stream.len() {
                break;
            }
            let body = &stream[i + 4..i + 4 + sz];
            if body.len() >= 5 && body[0] == 0xD6 && body[1] == 0x0C && ty == 0x5D {
                return Some(ok_reading(dev, PeripheralKind::Headset, name, false, body[4].min(100), false, "audeze"));
            }
            i += 4 + sz;
        }
        return Some(off_reading(dev, PeripheralKind::Headset, name, "audeze"));
    }

    None
}

// ============================================================================
// JBL, JABRA, POLY, EPOS, LENOVO, FIFINE, HECATE
// ============================================================================
fn poll_jbl(dev: &LogicalHidDevice) -> Option<DriverReading> {
    let ch = match dev.product_id {
        0x2069 | 0x2088 => dev.find_channel(0xFF13, None)?,
        0x206B | 0x20A5 => dev.find_channel(0x0001, Some(0x0000)).or_else(|| dev.find_channel(0x0001, None))?,
        _ => return None,
    };
    let on = hid_feature_exchange(ch, None, 0x68, 2, 0, 1, |f| {
        if f.len() >= 2 && f[0] == 0x68 { Some(f[1] == 1) } else { None }
    }).unwrap_or(false);
    if on {
        if let Some(pct) = hid_feature_exchange(ch, None, 0x49, 2, 0, 1, |f| {
            if f.len() >= 2 && f[0] == 0x49 && (1..=100).contains(&f[1]) { Some(f[1]) } else { None }
        }) {
            return Some(ok_reading(dev, PeripheralKind::Headset, "JBL Quantum Wireless", false, pct, false, "jbl"));
        }
    }
    Some(off_reading(dev, PeripheralKind::Headset, "JBL Quantum Wireless", "jbl"))
}

fn poll_jabra(dev: &LogicalHidDevice) -> Option<DriverReading> {
    let (usage, dst, name) = match dev.product_id {
        0x2E50 | 0x2E51 | 0x2E56 | 0x2E57 => (0x05, 0x04, "Jabra Link 390"),
        0x24C7 | 0x24C8 | 0x24C9 | 0x24CA | 0x24E9 => (0x01, 0x04, "Jabra Link 380"),
        0x2546 | 0x2547 | 0x2548 => (0x05, 0x08, "Jabra Evolve3 75"),
        0x2517 | 0x2518 | 0x2519 => (0x01, 0x08, "Jabra Evolve2 65 Flex"),
        _ => return None,
    };
    let ch = dev.find_channel(0xFF00, Some(usage))?;
    let req = pad(&[0x05, dst, 0x00, 0x5A, 0x46, 0x12, 0x02], 64);
    let res = hid_exchange(ch, &req, 550, |f| {
        if f.len() < 9 || f[0] != 0x05 || (f[4] >> 6) != 3 || f[3] != 0x5A { return None; }
        if f[5] == 0xFE { return Some(None); }
        if (1..=100).contains(&f[8]) { Some(Some((f[8], (f[7] & 0x01) != 0))) } else { None }
    });
    Some(match res {
        Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, name, dst == 0x08, p, c, "jabra"),
        _ => off_reading(dev, PeripheralKind::Headset, name, "jabra"),
    })
}

fn poll_poly(dev: &LogicalHidDevice) -> Option<DriverReading> {
    if !matches!(dev.product_id, 0x02EE | 0x02F7) { return None; }
    let ch = dev.find_channel(0xFFA2, Some(0x03))?;
    let h = HidHandle::open_rw_overlapped(&ch.path)?;
    let out_len = (ch.output_len as usize).max(64);
    let _ = h.write_padded(&[0x06, 0x01], out_len, 150);
    thread::sleep(Duration::from_millis(80));
    let _ = h.write_padded(&pad(&[0x07, 0x01, 0x01, 0x10, 0x07, 0x00, 0x00, 0x00, 0x01, 0x01, 0x02], 64), out_len, 150);
    thread::sleep(Duration::from_millis(100));
    let _ = h.write_padded(&pad(&[0x07, 0x01, 0x01, 0x10, 0x07, 0x20, 0x00, 0x00, 0x01, 0x01, 0x02], 64), out_len, 150);
    thread::sleep(Duration::from_millis(100));
    drop(h);

    let req = pad(&[0x07, 0x01, 0x01, 0x10, 0x06, 0x20, 0x00, 0x00, 0x02, 0x0A, 0x1A], 64);
    let res = hid_exchange(ch, &req, 600, |f| {
        if f.len() >= 14 && f[0] == 0x07 && f[1] == 0x01 && f[2] == 0x01 && f[3] == 0x10
            && f[8] == 0x03 && f[9] == 0x0A && f[10] == 0x1A && f[12] >= 2
        {
            let pct = (((f[11] as u32) * 100 + ((f[12] - 1) as u32 / 2)) / (f[12] - 1) as u32).min(100) as u8;
            return Some((pct, f[13] != 0));
        }
        None
    });
    Some(match res {
        Some((p, c)) => ok_reading(dev, PeripheralKind::Headset, "Poly Voyager", false, p, c, "poly"),
        None => off_reading(dev, PeripheralKind::Headset, "Poly Voyager", "poly"),
    })
}

fn epos_crc8(bytes: &[u8]) -> u8 {
    let mut c = 0xFFu8;
    for &b in bytes {
        c ^= b;
        for _ in 0..8 {
            c = if (c & 0x80) != 0 { (c << 1) ^ 0x07 } else { c << 1 };
        }
    }
    c
}

fn poll_epos(dev: &LogicalHidDevice) -> Option<DriverReading> {
    if dev.product_id != 0x0382 { return None; }
    let ch = dev.find_channel(0xFFFF, Some(0x01))?;
    let body = [0x12u8, 0x00, 0x03, 0x00];
    let crc = epos_crc8(&body);
    let req = [0x01, 0xEB, 0xFE, 0x01, 0x00, 0x04, 0x00, 0x04, 0x00, 0x04, 0x00, crc, 0x00, 0x12, 0x00, 0x03, 0x00];
    let res = hid_exchange(ch, &req, 600, |f| {
        if f.len() < 19 || f[0] != 0x01 || f[1] != 0xEB || f[2] != 0xFE { return None; }
        let len = (f[9] as usize) | ((f[10] as usize) << 8);
        if len < 4 || 13 + len > f.len() || f[13..17] != [0x12, 0, 0x03, 0] { return None; }
        if f[5] == 0x05 && f[6] == 0x30 { return Some(None); }
        if len >= 6 && f[7] == 4 && epos_crc8(&f[13..13 + len]) == f[11] && f[17] <= 100 {
            Some(Some(f[17]))
        } else {
            None
        }
    });
    Some(match res {
        Some(Some(p)) => ok_reading(dev, PeripheralKind::Headset, "EPOS BTD 800 Headset", false, p, false, "epos"),
        _ => off_reading(dev, PeripheralKind::Headset, "EPOS BTD 800 Headset", "epos"),
    })
}

fn poll_lenovo(dev: &LogicalHidDevice) -> Option<DriverReading> {
    if dev.product_id != 0xA07D { return None; }
    let ch = dev.find_channel(0xFF07, Some(0x0222))?;
    let h = HidHandle::open_rw_overlapped(&ch.path)?;
    h.drain_input(ch.input_len as usize);
    let req = pad(&[0x24, 0x01], 61);
    if h.set_feature(&req) {
        let mut buf = vec![0u8; (ch.input_len as usize).max(64)];
        let end = Instant::now() + Duration::from_millis(600);
        while Instant::now() < end {
            if let Some(n) = h.read_timeout(&mut buf, 80) {
                let f = &buf[..n];
                if f.len() >= 8 && f[0] == 0x27 && f[1] == 0x01 {
                    if f[2] != 0 { break; }
                    if (1..=100).contains(&f[7]) {
                        return Some(ok_reading(dev, PeripheralKind::Headset, "Lenovo Wireless VoIP", false, f[7], false, "lenovo"));
                    }
                }
            }
        }
    }
    Some(off_reading(dev, PeripheralKind::Headset, "Lenovo Wireless VoIP", "lenovo"))
}

fn parse_mchose_5565(f: &[u8]) -> Option<Option<(u8, bool)>> {
    if f.len() < 4 || f[0] != 0x55 { return None; }
    if f[1] == 0x0A { return Some(None); }
    if f[1] != 0x65 { return None; }
    if f[3] == 26 { return Some(None); }
    if (2..=4).contains(&f[3]) {
        Some(Some((f[2].min(100), f[3] == 3)))
    } else {
        None
    }
}

fn poll_fifine(dev: &LogicalHidDevice) -> Option<DriverReading> {
    if dev.product_id != 0x00C3 { return None; }
    let ch = dev.find_channel(0xFF90, Some(0x01))?;
    let res = hid_exchange(ch, &pad(&[0x55, 0x65, 0x01, 0x00], 64), 550, parse_mchose_5565);
    Some(match res {
        Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, "FIFINE HT6", false, p, c, "fifine"),
        _ => off_reading(dev, PeripheralKind::Headset, "FIFINE HT6", "fifine"),
    })
}

fn poll_hecate(dev: &LogicalHidDevice) -> Option<DriverReading> {
    let (report, wired) = match dev.product_id {
        0xA00B | 0xA228 | 0xA23F => (0xD0u8, false),
        0xA211 | 0xA229 | 0xA23E => (0xE0u8, true),
        _ => return None,
    };
    let ch = dev.find_channel(0xFF02, Some(0x02))
        .or_else(|| dev.vendor_channels().into_iter().next())?;
    let res = hid_exchange(ch, &[report, 0x35, 0xBB, 0x01, 0x00], 550, |f| {
        if f.len() < 8 || f[0] != report || f[1] != 0x35 || f[2] != 0xBB || f[3] < 3 || f[4] != 0 { return None; }
        if report == 0xD0 && f[5] != 1 { return Some(None); }
        let lvl = f[6] % 101;
        if lvl < 1 { return None; }
        let chg = f[3] >= 4 && (f[7] % 3) == 1;
        Some(Some((lvl, chg)))
    });
    Some(match res {
        Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, "HECATE G5 Max", wired, p, c, "hecate"),
        _ => off_reading(dev, PeripheralKind::Headset, "HECATE G5 Max", "hecate"),
    })
}

// ============================================================================
// KEYBOARDS EXTRA (AULA, AJAZZ, NuPhy, Keychron, SKN, Lofree, Alienware, Red Square, GANSS)
// ============================================================================
fn poll_keyboards_extra(dev: &LogicalHidDevice) -> Option<DriverReading> {
    let prod_lower = dev.product.to_ascii_lowercase();

    // AULA F108 Pro / Lofree Flow Lite84 / AJAZZ AF82 on 05AC:024F
    if dev.vid_pid() == (0x05AC, 0x024F) {
        if prod_lower.contains("f108") {
            let ch = dev.find_channel(0xFF60, Some(0x61))?;
            let mut req = vec![0u8; 33];
            req[1] = 32; req[2] = 1; req[32] = 33;
            let res = hid_exchange(ch, &req, 550, |f| {
                if f.len() >= 4 && f[0] == 0x20 && f[1] == 0x01 && f[2] == 0x00 && f[3] >= 1 {
                    Some(f[3].min(100))
                } else { None }
            });
            return Some(match res {
                Some(p) => ok_reading(dev, PeripheralKind::Keyboard, "AULA F108 Pro", false, p, false, "aula"),
                None => off_reading(dev, PeripheralKind::Keyboard, "AULA F108 Pro", "aula"),
            });
        }
        if prod_lower == "2.4g wireless receiver" {
            if let Some(ch) = dev.find_channel(0xFF02, Some(0x02)) {
                return Some(poll_lofree(dev, ch));
            }
        }
        if prod_lower == "2.4g" {
            if let Some(ch) = dev.find_channel(0x00C0, Some(0x01)).or_else(|| dev.find_channel(0xFF00, Some(0x0E))) {
                for rid in 0..=4u8 {
                    if let Some((p, c)) = hid_exchange(ch, &[rid, 0x55, 0xAA, 0x80], 300, |f| {
                        let o = if f.len() > 3 && f[1] == 0x55 && f[3] == 0x80 { 1 } else if f.len() > 2 && f[0] == 0x55 && f[2] == 0x80 { 0 } else { return None };
                        if f.len() < o + 40 || f[o + 3] != 0x20 { return None; }
                        let fl = f[o + 4];
                        let plugged = (fl & 0x80) != 0;
                        let full = plugged && (fl & 0x40) != 0;
                        let lvl = if full { 100 } else { f[o + 5] };
                        if (1..=100).contains(&lvl) { Some((lvl, plugged && !full)) } else { None }
                    }) {
                        return Some(ok_reading(dev, PeripheralKind::Keyboard, "AJAZZ AF82", false, p, c, "ajazz"));
                    }
                }
                return Some(off_reading(dev, PeripheralKind::Keyboard, "AJAZZ AF82", "ajazz"));
            }
        }
        return None;
    }

    // SONiX 0C45 keyboards (GANSS GS3075T, AULA/EWEADN FEFE, AJAZZ AK820 Pro FDFD, AK820 MAX FEFC, AULA MINI60 HE 8032)
    if dev.vendor_id == 0x0C45 {
        match dev.product_id {
            0xFEFE => {
                let ch = dev.find_channel(0xFF60, Some(0x61))?;
                let mut req20 = vec![0u8; 33];
                req20[1] = 32; req20[2] = 1; req20[32] = 33;
                if !prod_lower.contains("gs3075t") {
                    if let Some(p) = hid_exchange(ch, &req20, 450, |f| {
                        if f.len() >= 4 && f[0] == 0x20 && f[1] == 0x01 && f[2] == 0x00 && (1..=100).contains(&f[3]) { Some(f[3]) } else { None }
                    }) {
                        return Some(ok_reading(dev, PeripheralKind::Keyboard, "AULA / EWEADN Keyboard", false, p, false, "sonix"));
                    }
                }
                if let Some((p, c)) = hid_exchange(ch, &pad(&[0x00, 0xAA, 0x10, 0x18], 33), 500, |f| {
                    let o = if f.len() > 1 && f[0] == 0x00 && f[1] == 0x55 { 1 } else { 0 };
                    if f.len() >= o + 27 && f[o] == 0x55 && f[o + 1] == 0x10 && (1..=100).contains(&f[o + 25]) {
                        Some((f[o + 25], f[o + 26] == 1 || f[o + 26] == 2))
                    } else { None }
                }) {
                    return Some(ok_reading(dev, PeripheralKind::Keyboard, "GANSS / AULA Keyboard", false, p, c, "sonix"));
                }
                return Some(off_reading(dev, PeripheralKind::Keyboard, "AULA / GANSS Keyboard", "sonix"));
            }
            0xFDFD => {
                let ch = dev.find_channel_iface(Some(0xFF60), None, Some(3))
                    .or_else(|| dev.find_channel_iface(None, None, Some(3)))?;
                let mut req20 = vec![0u8; 33];
                req20[1] = 32; req20[2] = 1; req20[32] = 33;
                if let Some(res) = hid_exchange(ch, &req20, 450, |f| {
                    if f.len() >= 4 && f[0] == 0x20 && f[1] == 0x01 && f[2] == 0x00 { Some(f[3]) } else { None }
                }) {
                    if res >= 1 {
                        return Some(ok_reading(dev, PeripheralKind::Keyboard, "AJAZZ AK820 Pro", false, res.min(100), false, "ajazz"));
                    }
                    let mut req02 = vec![0u8; 33];
                    req02[1] = 0x02; req02[32] = 0x02;
                    if let Some(bars) = hid_exchange(ch, &req02, 450, |f| {
                        if f.len() >= 4 && f[0] == 0x02 && f[1] == 0x00 && f[2] == 0x00 && (f[3] & 0x0F) == 0 {
                            let b = f[3] >> 4;
                            if (1..=4).contains(&b) { return Some(b * 25); }
                        }
                        None
                    }) {
                        return Some(ok_reading(dev, PeripheralKind::Keyboard, "AJAZZ AK820 Pro", false, bars, false, "ajazz"));
                    }
                }
                return Some(off_reading(dev, PeripheralKind::Keyboard, "AJAZZ AK820 Pro", "ajazz"));
            }
            0xFEFC => {
                let ch = dev.find_channel(0xFF80, Some(0x01))?;
                let req = [0x00, 0xAA, 0x10, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00];
                if let Some((p, c)) = hid_exchange(ch, &req, 500, |f| {
                    if f.len() > 26 && f[0] == 0x55 && f[1] == 0x10 && f[3] == 0 && f[4] == 0 && (1..=100).contains(&f[25]) {
                        Some((f[25], f[26] == 1))
                    } else { None }
                }) {
                    return Some(ok_reading(dev, PeripheralKind::Keyboard, "AJAZZ AK820 MAX / AULA F87 Pro", false, p, c, "ajazz"));
                }
                return Some(off_reading(dev, PeripheralKind::Keyboard, "AJAZZ AK820 MAX / AULA F87 Pro", "ajazz"));
            }
            0x8032 if prod_lower.contains("mini") && prod_lower.contains("60") => {
                let ch = dev.find_channel(0xFF68, None)?;
                let req = pad(&[0x00, 0xAA, 0x10, 0x30, 0x00, 0x00, 0x00, 0x01, 0x00], 65);
                if let Some((p, c)) = hid_exchange(ch, &req, 500, |f| {
                    if f.len() > 26 && f[0] == 0x55 && f[1] == 0x10 && f[3] == 0 && f[4] == 0 && (1..=100).contains(&f[25]) {
                        Some((f[25], f[26] == 1))
                    } else { None }
                }) {
                    return Some(ok_reading(dev, PeripheralKind::Keyboard, "AULA MINI60 HE", true, p, c, "aula"));
                }
                return None;
            }
            _ => return None,
        }
    }

    // NuPhy IO keyboards (19F5:A011, 8F01, 2620)
    if dev.vendor_id == 0x19F5 && matches!(dev.product_id, 0xA011 | 0x8F01 | 0x2620) {
        let ch = dev.find_channel(0x0001, Some(0x0000)).or_else(|| dev.find_channel(0x0001, None))?;
        let mode = hid_exchange(ch, &[0x00, 0x55, 0x04, 0x00, 0x10, 0x10, 0x00, 0x00, 0x00], 450, |f| {
            if f.len() >= 9 && f[0] == 0xAA && f[1] == 0x04 && f[5] == 0 && f[6] == 0 {
                Some(if f[8] <= 7 { f[8] as u16 } else { 0 })
            } else { None }
        }).unwrap_or(0);
        let off = mode * 64 + 32;
        let sum = ((1 + (off & 0xFF) + (off >> 8)) & 0xFF) as u8;
        let req = [0x00, 0x55, 0x05, 0x00, sum, 0x01, (off & 0xFF) as u8, (off >> 8) as u8, 0x00];
        if let Some((p, c)) = hid_exchange(ch, &req, 500, |f| {
            if f.len() >= 9 && f[0] == 0xAA && f[1] == 0x05 && f[2] == 0 && f[4] == 1
                && f[5] == (off & 0xFF) as u8 && f[6] == (off >> 8) as u8 && f[7] == 0
            {
                let lvl = f[8] & 0x7F;
                if (1..=100).contains(&lvl) {
                    return Some((lvl, (f[8] & 0x80) != 0));
                }
            }
            None
        }) {
            return Some(ok_reading(dev, PeripheralKind::Keyboard, "NuPhy Wireless Keyboard", dev.product_id == 0xA011, p, c, "nuphy"));
        }
        return Some(off_reading(dev, PeripheralKind::Keyboard, "NuPhy Wireless Keyboard", "nuphy"));
    }

    // Keychron Nape Pro (3434:D026/D027/0440) & Keychron/SKN Ultra-Link 8K (3434/362D:D028)
    if (dev.vendor_id == 0x3434 || dev.vendor_id == 0x362D) && dev.product_id == 0xD028 {
        let ch = dev.find_channel(0xFFC1, Some(0x01))?;
        return Some(poll_keychron_8k(dev, ch, if dev.vendor_id == 0x3434 { "Keychron Ultra-Link 8K" } else { "SKN Ultra-Link 8K" }));
    }
    if dev.vendor_id == 0x3434 && matches!(dev.product_id, 0xD026 | 0xD027 | 0x0440) {
        let ch = dev.find_channel(0xFF60, Some(0x61))?;
        let ok_link = if dev.product_id == 0x0440 {
            true
        } else {
            hid_exchange(ch, &[0x00, 0xB2], 450, |f| {
                if f.len() < 17 || f[0] != 0xB2 { return None; }
                let linked = [2usize, 7, 12].into_iter().any(|o| {
                    (((f[o + 3] as u16) << 8) | (f[o + 2] as u16)) == 0x0440 && f[o + 4] == 1
                });
                Some(linked)
            }).unwrap_or(false)
        };
        if ok_link {
            if let Some((p, c)) = hid_exchange(ch, &[0x00, 0xA7, 0x31], 500, |f| {
                if f.len() >= 4 && f[0] == 0xA7 && f[1] == 0x31 && (1..=100).contains(&f[2]) {
                    Some((f[2], f[3] == 1))
                } else { None }
            }) {
                return Some(ok_reading(dev, PeripheralKind::Mouse, "Keychron Nape Pro", dev.product_id == 0x0440, p, c, "keychron"));
            }
        }
        return None;
    }

    // Alienware Pro Wireless Keyboard (413C:211D)
    if dev.vid_pid() == (0x413C, 0x211D) {
        let ch = dev.find_channel(0xFF00, Some(0x01))?;
        if let Some(h) = HidHandle::open_rw_overlapped(&ch.path) {
            h.drain_input(ch.input_len as usize);
            if h.set_feature(&pad(&[0x00, 0x0E, 0xA1], 65)) {
                let mut buf = vec![0u8; (ch.input_len as usize).max(65)];
                let end = Instant::now() + Duration::from_millis(600);
                while Instant::now() < end {
                    if let Some(n) = h.read_timeout(&mut buf, 70) {
                        let f = hidapi_slice(&buf[..n], true);
                        if f.len() >= 4 && f[0] == 0x0E && f[1] == 0xA1 && (1..=100).contains(&f[2]) {
                            return Some(ok_reading(dev, PeripheralKind::Keyboard, "Alienware Pro Wireless", false, f[2], f[3] == 0x04, "alienware"));
                        }
                    }
                }
            }
        }
        return Some(off_reading(dev, PeripheralKind::Keyboard, "Alienware Pro Wireless", "alienware"));
    }

    // Red Square Alumix TKL (342D:E411)
    if dev.vid_pid() == (0x342D, 0xE411) && prod_lower.contains("rsq") {
        let ch = dev.find_channel(0xFF60, Some(0x61))?;
        let req = pad(&[0x07, 0x05, 0x01, 0x01, 0x0A, 0x07, 0x8B], 33);
        if let Some(p) = hid_exchange(ch, &req, 500, |f| {
            if f.len() >= 10 && f[0] == 0x07 && f[1] == 0x05 && f[2] == 0xA1 && f[6] == 0x8B && (1..=100).contains(&f[9]) {
                Some(f[9])
            } else { None }
        }) {
            return Some(ok_reading(dev, PeripheralKind::Keyboard, "Red Square Alumix TKL", false, p, false, "redsquare"));
        }
        return Some(off_reading(dev, PeripheralKind::Keyboard, "Red Square Alumix TKL", "redsquare"));
    }

    None
}

fn poll_lofree(dev: &LogicalHidDevice, ch: &HidDeviceInfo) -> DriverReading {
    let make = |cmd: u8| -> [u8; 17] {
        let mut f = [0u8; 17];
        f[0] = 0x08; f[1] = cmd; f[5] = 0x80;
        let sum: u32 = f[..16].iter().map(|&b| b as u32).sum();
        f[16] = (0x55u32.wrapping_sub(sum) & 0xFF) as u8;
        f
    };
    let on = hid_exchange(ch, &make(0x03), 450, |f| {
        if f.len() >= 7 && f[0] == 0x08 && f[1] == 0x03 { Some(f[6] == 1) } else { None }
    }).unwrap_or(false);
    if on {
        if let Some((p, c)) = hid_exchange(ch, &make(0x04), 500, |f| {
            if f.len() >= 8 && f[0] == 0x08 && f[1] == 0x04 && (1..=100).contains(&f[6]) {
                Some((f[6], f[7] != 0))
            } else { None }
        }) {
            return ok_reading(dev, PeripheralKind::Keyboard, "Lofree Flow Lite84", false, p, c, "lofree");
        }
    }
    off_reading(dev, PeripheralKind::Keyboard, "Lofree Flow Lite84", "lofree")
}

fn poll_keychron_8k(dev: &LogicalHidDevice, ch: &HidDeviceInfo, name: &str) -> DriverReading {
    let res = hid_exchange(ch, &pad(&[0xB3, 0x06], 64), 550, |f| {
        if f.len() >= 6 && f[0] == 0xB6 && f[1] == 0xE2 && f[3] == 1 && (1..=100).contains(&f[5]) {
            return Some(Some((f[5], f[4] != 0)));
        }
        if f.len() >= 21 && f[0] == 0xB4 && f[1] == 0x06 {
            let lvl = f[20] & 0x7F;
            if lvl == 0 || lvl > 100 { return Some(None); }
            return Some(Some((lvl, f[20] >= 0x80)));
        }
        None
    });
    match res {
        Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Mouse, name, false, p, c, "keychron-8k"),
        _ => off_reading(dev, PeripheralKind::Mouse, name, "keychron-8k"),
    }
}

// ============================================================================
// MCHOSE EXTRA (X9, V9 PRO, V9 Pro 2, G75 V2/G87 V2/K87S/K99 V3, K87 V3 QHW, A5 V3..G3 V3)
// ============================================================================
fn poll_mchose_extra(dev: &LogicalHidDevice) -> Option<DriverReading> {
    match dev.vid_pid() {
        // MCHOSE X9 & V9 PRO (C-Media)
        (0x3837, 0x6045) | (0x291D, 0x385D) => {
            let ch = dev.find_channel(0xFF90, Some(0x01)).or_else(|| dev.find_channel(0xFF90, None))?;
            let name = if dev.vendor_id == 0x3837 { "MCHOSE X9" } else { "MCHOSE V9 PRO" };
            let res = hid_exchange(ch, &pad(&[0x55, 0x65, 0x01], 64), 550, parse_mchose_5565);
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, name, false, p, c, "mchose"),
                _ => off_reading(dev, PeripheralKind::Headset, name, "mchose"),
            })
        }
        // MCHOSE V9 Pro 2 (MC protocol)
        (0x3837, 0x6011) => {
            let ch = dev.find_channel(0xFF07, Some(0x0222))?;
            let req = pad(&[0x55, 0xAA, 0x01, 0x00, 0x01, 0x00, 0x01, 0x0B, 0x00], 64);
            let res = hid_exchange(ch, &req, 550, |f| {
                if f.len() < 10 || f[0] != 0x55 || f[1] != 0xAA || f[5] != 0x00 { return None; }
                let ok_cmd = (f[6] == 0x01 && f[7] == 0x0B) || (f[6] == 0x04 && f[7] == 0x22);
                if !ok_cmd { return None; }
                if f[8] == 0 { Some(None) } else { Some(Some(((f[9] & 0x7F).min(100), (f[9] & 0x80) != 0))) }
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Headset, "MCHOSE V9 Pro 2", false, p, c, "mchose"),
                _ => off_reading(dev, PeripheralKind::Headset, "MCHOSE V9 Pro 2", "mchose"),
            })
        }
        // MCHOSE G75 V2 / G87 V2 / K87S / K99 V3 (3837:3033)
        (0x3837, 0x3033) => {
            let ch = dev.find_channel(0x0001, Some(0x0000)).or_else(|| dev.find_channel(0x0001, None))?;
            let req = pad(&[0x00, 0x55, 0x05, 0x00, 0x38, 0x38, 0x00, 0x00, 0x00], 65);
            let res = hid_exchange(ch, &req, 550, |f| {
                if f.len() >= 41 && f[0] == 0xAA && f[1] == 0x05 && f[5] == 0 && f[6] == 0 {
                    let lvl = f[40] & 0x7F;
                    if (1..=100).contains(&lvl) { return Some((lvl, (f[40] & 0x80) != 0)); }
                }
                None
            });
            Some(match res {
                Some((p, c)) => ok_reading(dev, PeripheralKind::Keyboard, "MCHOSE Wireless Keyboard", false, p, c, "mchose"),
                None => off_reading(dev, PeripheralKind::Keyboard, "MCHOSE Wireless Keyboard", "mchose"),
            })
        }
        // MCHOSE K87 V3 / G87 V3 (QHW 3837:1015)
        (0x3837, 0x1015) => {
            let ch = dev.find_channel(0xFF80, Some(0x01))?;
            let seq = QHW_SEQ.fetch_add(1, Ordering::Relaxed);
            let mut req = vec![0x4D, 1, 3, 0, 4, 9, 0, seq];
            let xor = req[2..].iter().fold(0u8, |a, &b| a ^ b);
            req.push(xor);
            let res = hid_exchange(ch, &req, 550, |f| {
                if f.len() >= 10 && f[0] == 0x4D && f[1] == 1 && f[2] == 3 && f[3] == 2 && f[4] == 4 && f[5] == 9
                    && f[8] <= 2 && (1..=100).contains(&f[9])
                {
                    Some((f[9], f[8] == 1))
                } else { None }
            });
            Some(match res {
                Some((p, c)) => ok_reading(dev, PeripheralKind::Keyboard, "MCHOSE K87/G87 V3", false, p, c, "mchose"),
                None => off_reading(dev, PeripheralKind::Keyboard, "MCHOSE K87/G87 V3", "mchose"),
            })
        }
        // MCHOSE A5 V3 / A7 V3 / K7 V2 / R7 Ultra / V7 Pro / G3 V3
        (0x3837, 0x1014 | 0x1016 | 0x1018 | 0x101C | 0x101D | 0x4026..=0x402A | 0x4030..=0x4035
            | 0x4037 | 0x4038 | 0x403A | 0x403B | 0x403D | 0x403E | 0x4041) => {
            let ch = dev.find_channel(0xFF01, None).or_else(|| dev.find_channel(0xFF0B, None))?;
            let req = pad(&[0x4D, 0x01, 0x01, 0x00, 0x00, 0x09, 0x00, 0x00, 0x08], 64);
            let res = hid_exchange(ch, &req, 550, |f| {
                if f.len() >= 21 && f[0] == 0x4D && f[4] == 0x00 && f[5] == 0x09 && f[8] != 0xFF
                    && (1..=100).contains(&f[20])
                {
                    Some((f[20], f[19] == 1))
                } else { None }
            });
            Some(match res {
                Some((p, c)) => ok_reading(dev, PeripheralKind::Mouse, "MCHOSE Wireless Mouse", false, p, c, "mchose"),
                None => off_reading(dev, PeripheralKind::Mouse, "MCHOSE Wireless Mouse", "mchose"),
            })
        }
        _ => None,
    }
}

// ============================================================================
// OTHER MICE, KEYBOARDS & CONTROLLERS (ATK, VGN, Pulsar, MSI, NZXT, Cooler Master, VAXEE, etc.)
// ============================================================================
fn poll_mice_and_misc(dev: &LogicalHidDevice) -> Option<DriverReading> {
    match dev.vid_pid() {
        // GameSir Nova 2 Lite
        (0x3537, 0x1098 | 0x100F | 0x1040) => {
            let ch = dev.find_channel(0xFF7A, None)?;
            let res = hid_exchange(ch, &[0x00, 0x01, 0x01], 600, |f| {
                if f.len() < 19 || f[0] == 0xF4 { None }
                else if f[18] == 0xFF { Some((None, true)) }
                else if (1..=100).contains(&f[18]) { Some((Some(f[18]), false)) }
                else { None }
            });
            Some(match res {
                Some((Some(p), c)) => ok_reading(dev, PeripheralKind::Controller, "GameSir Nova 2 Lite", dev.product_id == 0x100F, p, c, "gamesir"),
                Some((None, true)) => DriverReading {
                    id: dev.id.clone(),
                    kind: PeripheralKind::Controller,
                    model_name: dev.display_name("GameSir Nova 2 Lite"),
                    connection: ConnectionMode::Usb,
                    percentage: None,
                    charging: true,
                    asleep_or_off: false,
                    detail: "GameSir Nova 2 Lite (Carregando)".into(),
                    driver_name: "gamesir",
                },
                _ => off_reading(dev, PeripheralKind::Controller, "GameSir Nova 2 Lite", "gamesir"),
            })
        }
        // ATK NearLink (373B:108C, 108B, 1179, 11B5, 1156)
        (0x373B, 0x108C | 0x108B | 0x1179 | 0x11B5 | 0x1156) => {
            let ch = dev.find_channel(0xFFB2, None).or_else(|| dev.find_channel(0xFFB1, None))?;
            let rids = if dev.product_id == 0x108C { [0x05u8, 0x04] } else { [0x04u8, 0x05] };
            for rid in rids {
                if let Some(res) = hid_exchange(ch, &pad(&[rid, 0x01, 0x00, 0x1A], 64), 450, |f| {
                    if f.len() < 10 || f[1] != 0x01 || f[2] != 0x00 { None }
                    else if f[8] == 0 { Some(None) }
                    else { Some(Some((f[8].min(100), f[9] > 0))) }
                }) {
                    return Some(match res {
                        Some((p, c)) => ok_reading(dev, PeripheralKind::Mouse, "ATK NearLink Mouse", false, p, c, "atk-nearlink"),
                        None => off_reading(dev, PeripheralKind::Mouse, "ATK NearLink Mouse", "atk-nearlink"),
                    });
                }
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "ATK NearLink Mouse", "atk-nearlink"))
        }
        // ATK A9 PRO MAX (Hechi)
        (0x373B, 0x1147 | 0x1148 | 0x1196) => {
            let ch = dev.find_channel(0xFFA0, Some(0x02))?;
            let awake = hid_exchange(ch, &pad(&[0x0B, 0x14], 64), 400, |f| {
                if f.len() >= 5 && f[0] == 0x0B && f[1] == 0x14 { Some(f[4] != 0) } else { None }
            }).unwrap_or(false);
            if awake {
                if let Some((p, c)) = hid_exchange(ch, &pad(&[0x0B, 0x13], 64), 450, |f| {
                    if f.len() >= 19 && f[0] == 0x0B && f[1] == 0x13 && f[18] >= 1 {
                        Some((f[18].min(100), f[17] == 1))
                    } else { None }
                }) {
                    return Some(ok_reading(dev, PeripheralKind::Mouse, "ATK A9 PRO MAX", false, p, c, "atk-hechi"));
                }
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "ATK A9 PRO MAX", "atk-hechi"))
        }
        // ATK Duckbill ELITE (Waizowl)
        (0x373B, 0x1282 | 0x1283) => {
            let ch = dev.find_channel(0xFF02, Some(0x02))?;
            let req = pad(&[0x02, 0x0E, 0x81, 0x01], 64);
            let res = hid_feature_exchange(ch, Some(&req), 0x02, 64, 25, 5, |f| {
                if f.len() < 7 || f[0] != 0x02 || f[3] != 0x01 { None }
                else if f[6] == 2 { Some(None) }
                else if (1..=100).contains(&f[5]) { Some(Some((f[5], f[6] == 1))) }
                else { None }
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Mouse, "ATK Duckbill ELITE", false, p, c, "atk-waizowl"),
                _ => off_reading(dev, PeripheralKind::Mouse, "ATK Duckbill ELITE", "atk-waizowl"),
            })
        }
        // AJAZZ AJ200 (NL AI)
        (0x363C, 0xED00 | 0xED05 | 0xED08 | 0xED0A | 0xED0C | 0xED1C | 0xED1E | 0xED26
            | 0xFC08 | 0xFC0A | 0xFC0C | 0xFC1C | 0xFC1E | 0xFC26) => {
            let ch = dev.find_channel(0xFFA0, Some(0x02))?;
            if let Some((p, c)) = hid_exchange(ch, &[0x0B, 0x13, 0x00], 500, |f| {
                if f.len() >= 21 && matches!(f[0], 0x0A | 0x0B) && f[1] == 0x13 && f[2] >= 18 && f[3] == 0 && (1..=100).contains(&f[18]) {
                    Some((f[18], f[17] == 1 && f[20] != 1))
                } else { None }
            }) {
                return Some(ok_reading(dev, PeripheralKind::Mouse, "AJAZZ AJ200", false, p, c, "ajazz"));
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "AJAZZ AJ200", "ajazz"))
        }
        // VGN (Keychron platform 8K)
        (0x391D, 0x103C | 0x103D | 0x1045 | 0x1023 | 0x1024 | 0x1042 | 0x1043 | 0x1025 | 0x1026
            | 0x1A35 | 0x1A36 | 0x1A3E | 0x1A20 | 0x1A21 | 0x1A3B | 0x1A3C | 0x1A22 | 0x1A23) => {
            let ch = dev.find_channel(0xFFC1, Some(0x01))?;
            Some(poll_keychron_8k(dev, ch, "VGN Wireless Mouse"))
        }
        // VGN V98Pro V4 (2.4G dongle)
        (0x391D, 0x2A03 | 0x2A04 | 0x2A0A) => {
            let ch = dev.find_channel(0xFF60, Some(0x61))?;
            let mut req = pad(&[0x09, 0x87, 0x00, 0x00, 0x01, 0x00, 0x00], 64);
            let sum = (req[..63].iter().map(|&b| b as u32).sum::<u32>() & 0xFF) as u8;
            req[63] = 0xFFu8.wrapping_sub(sum);
            if let Some((p, c)) = hid_exchange(ch, &req, 500, |f| {
                let o = if f.first() == Some(&0x09) { 1 } else { 0 };
                if f.len() >= o + 8 && f[o] == 0x87 && f[o + 1] == 0 && f[o + 3] == 0x01 && f[o + 4] == 0
                    && (2..=56).contains(&f[o + 5]) && (1..=100).contains(&f[o + 6])
                {
                    Some((f[o + 6], (f[o + 7] & 0xF0) != 0))
                } else { None }
            }) {
                return Some(ok_reading(dev, PeripheralKind::Keyboard, "VGN V98Pro V4", false, p, c, "vgn"));
            }
            Some(off_reading(dev, PeripheralKind::Keyboard, "VGN V98Pro V4", "vgn"))
        }
        // VGN ldMs (Dragonfly F1 V2 Extreme, Falcon3 Extreme)
        (0x391D, 0x101B | 0x1A18 | 0x102E | 0x1A2A | 0x1037 | 0x1A29) => {
            let ch = dev.find_channel(0xFFA0, Some(0x02))?;
            if let Some(p) = hid_exchange(ch, &pad(&[0xA0, 0x02, 0x25], 33), 500, |f| {
                if f.len() >= 4 && f[0] == 0xA0 && f[1] == 0x02 && f[2] == 0x25 && (1..=100).contains(&f[3]) { Some(f[3]) } else { None }
            }) {
                return Some(ok_reading(dev, PeripheralKind::Mouse, "VGN Wireless Mouse", false, p, false, "vgn"));
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "VGN Wireless Mouse", "vgn"))
        }
        // VGN king
        (0x372E, 0x10AC | 0x10AD) | (0x9981, 0x6002 | 0x7002) => {
            let ch = dev.find_channel(0xFF10, Some(0x10))?;
            let req = pad(&[0x20, 0x11, 0x00, 0x28, 0x01, 0x00, 0x01, 0x00, 0x08], 64);
            if let Some(p) = hid_exchange(ch, &req, 500, |f| {
                if f.len() >= 18 && f[0] == 0x20 && f[8] == 0x08 && (1..=100).contains(&f[17]) { Some(f[17]) } else { None }
            }) {
                return Some(ok_reading(dev, PeripheralKind::Mouse, "VGN Wireless Mouse", false, p, false, "vgn"));
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "VGN Wireless Mouse", "vgn"))
        }
        // Pulsar Fusion2 (Xlite V4, X3, Feinmann)
        (0x3710, 0x5402 | 0x5403 | 0x5404 | 0x3401 | 0x3409 | 0x3410) => {
            let ch = dev.find_channel_iface(None, None, Some(3))?;
            let ask = |reg: u8| -> Option<Option<u8>> {
                let mut req = vec![0u8; 65];
                req[2] = 0x08; req[3] = reg; req[4] = 0x01;
                let sum: u32 = req[1..63].iter().map(|&b| b as u32).sum();
                req[63] = (sum & 0xFF) as u8;
                req[64] = ((sum >> 8) & 0xFF) as u8;
                hid_feature_exchange(ch, Some(&req), 0x00, 65, 20, 10, |f| {
                    if f.len() < 8 || f[2] != 0x08 || f[3] != reg { None }
                    else if f[1] == 0x05 { Some(None) }
                    else if f[1] == 0x01 { Some(Some(f[7])) }
                    else { None }
                })
            };
            if let Some(Some(lvl)) = ask(0x81) {
                if (1..=100).contains(&lvl) {
                    let chg = matches!(ask(0x83), Some(Some(1)));
                    return Some(ok_reading(dev, PeripheralKind::Mouse, "Pulsar Wireless Mouse", false, lvl, chg, "pulsar"));
                }
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "Pulsar Wireless Mouse", "pulsar"))
        }
        // Lofree Flow Lite84 on 3554:FA0A
        (0x3554, 0xFA0A) if dev.product.eq_ignore_ascii_case("2.4G Wireless Receiver") => {
            let ch = dev.find_channel(0xFF02, Some(0x02))?;
            Some(poll_lofree(dev, ch))
        }
        // Zebronics 3554:FC0A
        (0x3554, 0xFC0A) => {
            let ch = dev.find_channel(0xFF02, Some(0x02))?;
            if let Some(p) = hid_feature_exchange(ch, None, 0x06, 8, 0, 2, |f| {
                if f.len() >= 6 && f[0] == 0x06 && (1..=100).contains(&f[5]) { Some(f[5]) } else { None }
            }) {
                return Some(ok_reading(dev, PeripheralKind::Mouse, "Zebronics Wireless Mouse", false, p, false, "zebronics"));
            }
            None
        }
        // Waizowl OGM 8K & Darmoshark N5 (1915:0728, 0723, 073C cable)
        (0x1915, 0x0728 | 0x0723 | 0x073C) => {
            let ch = dev.find_channel(0xFF0A, Some(0x01))?;
            let wired = dev.product_id == 0x073C;
            let mut req = pad(&[0x00, if wired { 0x01 } else { 0x41 }, 0x00, 0x81, 0x01], 65);
            req[64] = if wired { 0x1E } else { 222 };
            if let Some(p) = hid_exchange(ch, &req, 550, |f| {
                if f.len() < 64 || (f[0] & 0x3F) != 0x01 || f[3] != 0x01 { return None; }
                let sum = (f[..64].iter().map(|&b| b as u32).sum::<u32>() & 0xFF) as u8;
                if sum != 0xA1 { return None; }
                let lvl = if f[6] == 0x15 && f[7] == 0x19 { f[11] } else { f[6] };
                if (1..=100).contains(&lvl) { Some(lvl) } else { None }
            }) {
                let name = if dev.product_id == 0x0728 { "Waizowl OGM 8K" } else { "Darmoshark N5" };
                return Some(ok_reading(dev, PeripheralKind::Mouse, name, wired, p, wired && p < 100, "nordic"));
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "Waizowl / Darmoshark", "nordic"))
        }
        // MSI VERSA 300 Elite (0DB0:9E22) & VERSA PRO (0DB0:1FC6)
        (0x0DB0, 0x9E22) => {
            let ch = dev.find_channel(0xFF0D, Some(0xB0))?;
            let res = hid_exchange(ch, &pad(&[0x00, 0x0F, 0x20], 65), 500, |f| {
                if f.len() < 15 || f[0] != 0x0F || f[1] != 0x20 || (f[14] & 0x7F) > 100 { None }
                else if f[14] == 0 { Some(None) }
                else { Some(Some((f[14] & 0x7F, (f[14] & 0x80) != 0))) }
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Mouse, "MSI VERSA 300 Elite", false, p, c, "msi"),
                _ => off_reading(dev, PeripheralKind::Mouse, "MSI VERSA 300 Elite", "msi"),
            })
        }
        (0x0DB0, 0x1FC6) => {
            let ch = dev.find_channel(0x00FF, Some(0x01))?;
            if let Some((p, c)) = hid_exchange(ch, &pad(&[0x00, 0x0D, 0xB0, 0x01, 0x00, 0x00, 0x00, 0x05], 65), 500, |f| {
                if f.len() >= 10 && f[6] == 0x05 && (1..=100).contains(&f[8]) { Some((f[8], f[9] == 0x01)) } else { None }
            }) {
                return Some(ok_reading(dev, PeripheralKind::Mouse, "MSI VERSA PRO Wireless", false, p, c, "msi"));
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "MSI VERSA PRO Wireless", "msi"))
        }
        // NZXT Lift Elite Wireless
        (0x1E71, 0x2101 | 0x2129) => {
            let ch = dev.find_channel(0xFFCA, Some(0x01))?;
            if let Some((p, c)) = hid_exchange(ch, &pad(&[0x4E, 0x02, 0x81, 0x00, 0xB0], 64), 500, |f| {
                if f.len() >= 27 && f[0] == 0x4E && f[1] == 0x02 && f[2] == 0x97 {
                    let lvl = (f[17] as u16) | ((f[18] as u16) << 8);
                    if (1..=100).contains(&lvl) { return Some((lvl as u8, (f[22] & 1) != 0)); }
                }
                None
            }) {
                return Some(ok_reading(dev, PeripheralKind::Mouse, "NZXT Lift Elite Wireless", false, p, c, "nzxt"));
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "NZXT Lift Elite Wireless", "nzxt"))
        }
        // Cooler Master MM712 / MM731
        (0x2516, 0x01B7 | 0x0169 | 0x0167) => {
            let ch = dev.find_channel_iface(Some(0xFF0A), None, Some(3))
                .or_else(|| dev.find_channel(0xFF0A, None))?;
            if let Some((p, c)) = hid_exchange(ch, &[0x00, 0x46, 0x81, 0x00], 500, |f| {
                if f.len() >= 12 && f[0] == 0x47 && f[1] == 0x81 && (1..=100).contains(&f[10]) {
                    Some((f[10], f[11] != 0))
                } else { None }
            }) {
                return Some(ok_reading(dev, PeripheralKind::Mouse, "Cooler Master MM712/MM731", false, p, c, "coolermaster"));
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "Cooler Master MM712/MM731", "coolermaster"))
        }
        // VAXEE wireless dongles
        (0x3057, 0x1001 | 0x1002 | 0x2001 | 0x2002) => {
            let ch = dev.find_channel(0xFF05, None)?;
            let ask = |cmd: u8| -> Option<u8> {
                hid_feature_exchange(ch, Some(&pad(&[0x0E, 0xA5, cmd, 0x01, 0x01], 64)), 0x0E, 64, 80, 3, |f| {
                    if f.len() >= 6 && f[0] == 0x0E && f[1] == 0xA5 && f[2] == cmd { Some(f[5]) } else { None }
                })
            };
            if let Some(steps) = ask(0x0B) {
                if (1..=20).contains(&steps) {
                    let chg = ask(0x10).map(|v| v != 0).unwrap_or(false);
                    return Some(ok_reading(dev, PeripheralKind::Mouse, "VAXEE Wireless", false, steps * 5, chg, "vaxee"));
                }
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "VAXEE Wireless", "vaxee"))
        }
        // CROCIRIS X7
        (0x36F9, 0xAA20) => {
            let ch = dev.find_channel(0xFF0A, Some(0x01))?;
            let res = hid_exchange(ch, &pad(&[0x00, 0xAA, 0x12, 0x00, 0x00], 65), 500, |f| {
                if f.len() < 8 || f[0] != 0x55 || f[1] != 0x12 { None }
                else if (f[7] & 0x0F) != 1 || f[5] == 0 { Some(None) }
                else if f[5] <= 100 { Some(Some((f[5], f[4] != 0))) }
                else { None }
            });
            Some(match res {
                Some(Some((p, c))) => ok_reading(dev, PeripheralKind::Mouse, "CROCIRIS X7", false, p, c, "crociris"),
                _ => off_reading(dev, PeripheralKind::Mouse, "CROCIRIS X7", "crociris"),
            })
        }
        // DARKRIM SHADOW
        (0x3654, 0x6901) => {
            let ch = dev.find_channel_iface(Some(0xFF02), Some(0x02), Some(3))
                .or_else(|| dev.find_channel(0xFF02, Some(0x02)))?;
            let req = pad(&[0x00, 0xFE, 0x03, 0x10, 0x00, 0x01, 0x00, 0x01, 0x02, 0x00, 0x01, 0x00, 0x9B, 0x15], 65);
            if let Some((p, c)) = hid_exchange(ch, &req, 500, |f| {
                if f.len() >= 12 && f[0] == 0xFE && f[1] == 0x03 && f[2] == 0x10 && f[4] == 0x02 {
                    let lvl = f[11] & 0x7F;
                    if (1..=100).contains(&lvl) { return Some((lvl, (f[11] & 0x80) != 0)); }
                }
                None
            }) {
                return Some(ok_reading(dev, PeripheralKind::Mouse, "DARKRIM SHADOW", false, p, c, "darkrim"));
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "DARKRIM SHADOW", "darkrim"))
        }
        // Ninjutso Sora V3
        (0x093A, 0xEB02 | 0xE010) => {
            let ch = dev.find_channel(0xFF01, None)?;
            let ask = |cmd: u8| -> Option<u8> {
                hid_feature_exchange(ch, Some(&pad(&[0x06, cmd, 0x00, 0x00, 0x01], 16)), 0x06, 16, 30, 4, |f| {
                    if f.len() >= 9 && f[0] == 0x06 && f[1] == cmd { Some(f[8]) } else { None }
                })
            };
            if let Some(p) = ask(0x12) {
                if (1..=100).contains(&p) {
                    let c = ask(0x11) == Some(1);
                    return Some(ok_reading(dev, PeripheralKind::Mouse, "Ninjutso Sora V3", false, p, c, "ninjutso"));
                }
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "Ninjutso Sora V3", "ninjutso"))
        }
        // Delux M800 Pro
        (0x248A, 0x5B2F | 0x5B2E) => {
            let ch = dev.find_channel(0xFF00, Some(0x01))?;
            let seq = DELUX_SEQ.fetch_add(1, Ordering::Relaxed);
            let req = pad(&[0x0C, 0x01, 0x20, 0x00, seq], 33);
            if let Some((p, c)) = hid_feature_exchange(ch, Some(&req), 0x0C, 33, 50, 4, |f| {
                if f.len() >= 20 && f[0] == 0x0C && f[2] == 0x20 && (1..=100).contains(&f[18]) {
                    Some((f[18], f[19] == 1))
                } else { None }
            }) {
                return Some(ok_reading(dev, PeripheralKind::Mouse, "Delux M800 Pro", dev.product_id == 0x5B2E, p, c, "delux"));
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "Delux M800 Pro", "delux"))
        }
        // Redragon M690 PRO
        (0x258A, 0x002F) => {
            let ch = dev.find_channel_iface(Some(0xFF00), Some(0x01), Some(1))
                .or_else(|| dev.find_channel(0xFF00, Some(0x01)))?;
            let on = hid_feature_exchange(ch, Some(&pad(&[0x05, 0x80], 8)), 0x05, 8, 30, 3, |f| {
                if f.len() >= 3 && f[0] == 0x05 && f[1] == 0x80 { Some(f[2] == 1) } else { None }
            }).unwrap_or(false);
            if on {
                if let Some(p) = hid_feature_exchange(ch, Some(&pad(&[0x05, 0x90], 8)), 0x05, 8, 30, 3, |f| {
                    if f.len() >= 4 && f[0] == 0x05 && f[1] == 0x90 && f[2] == 0x11 && (1..=100).contains(&f[3]) {
                        Some(f[3])
                    } else { None }
                }) {
                    return Some(ok_reading(dev, PeripheralKind::Mouse, "Redragon M690 PRO", false, p, false, "redragon-m690"));
                }
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "Redragon M690 PRO", "redragon-m690"))
        }
        // 1EA7 2.4G mouse receiver (Raigor / generic 2.4G)
        (0x1EA7, 0x0064 | 0x0066) => {
            let ch = dev.find_channel(0xFFB5, Some(0x01))?;
            if let Some(p) = hid_exchange(ch, &[0xB5, 0x05, 0, 0, 0, 0, 0, 0], 500, |f| {
                if f.len() < 8 || f[0] != 0xB5 { return None; }
                let lvl = if f[1] == 0x05 && f[2] == 0x94 { f[6] } else if f[1] == 0x67 { f[7] } else { return None };
                if (1..=100).contains(&lvl) { Some(lvl) } else { None }
            }) {
                return Some(ok_reading(dev, PeripheralKind::Mouse, "Wireless 2.4G Mouse", false, p, false, "1ea7"));
            }
            Some(off_reading(dev, PeripheralKind::Mouse, "Wireless 2.4G Mouse", "1ea7"))
        }
        _ => None,
    }
}
