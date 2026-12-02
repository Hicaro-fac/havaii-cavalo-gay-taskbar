pub mod controllers;
pub mod generic_hid;
pub mod logitech;
pub mod mice_kb_oem;
pub mod razer;
pub mod table_devices;

use std::collections::HashMap;

use crate::devices::hid_win::LogicalHidDevice;
use crate::devices::pnp_bt::PnpSnapshot;
use crate::devices::{ConnectionMode, PeripheralKind, PeripheralState};

#[derive(Debug, Clone)]
pub struct DriverReading {
    pub id: String,
    pub kind: PeripheralKind,
    pub model_name: String,
    pub connection: ConnectionMode,
    pub percentage: Option<u8>,
    pub charging: bool,
    pub asleep_or_off: bool,
    pub detail: String,
    #[allow(dead_code)]
    pub driver_name: &'static str,
}

/// Pads a byte slice with zeroes to `len` (or truncates if longer).
pub fn pad(bytes: &[u8], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    let n = bytes.len().min(len);
    out[..n].copy_from_slice(&bytes[..n]);
    out
}

/// Linearly maps `val` from `[min, max]` to `0..=100`.
pub fn scale(val: u8, min: u8, max: u8) -> u8 {
    if max <= min || val <= min {
        return 0;
    }
    if val >= max {
        return 100;
    }
    let pct = ((val - min) as u32 * 100 + ((max - min) as u32 / 2)) / (max - min) as u32;
    pct.min(100) as u8
}

/// Piecewise linear interpolation on a descending `(millivolts, percent)` curve.
pub fn from_voltage(mv: u16, curve: &[(u16, u8)]) -> u8 {
    if curve.is_empty() {
        return 0;
    }
    if mv >= curve[0].0 {
        return curve[0].1;
    }
    for w in curve.windows(2) {
        let (v_hi, p_hi) = w[0];
        let (v_lo, p_lo) = w[1];
        if mv >= v_lo && v_hi > v_lo {
            let frac = (mv - v_lo) as f32 / (v_hi - v_lo) as f32;
            let p = p_lo as f32 + frac * (p_hi as f32 - p_lo as f32);
            return p.round().clamp(0.0, 100.0) as u8;
        }
    }
    curve.last().map(|x| x.1).unwrap_or(0)
}

/// Infers peripheral kind from HID usage pages + product name heuristics.
pub fn infer_hid_kind(dev: &LogicalHidDevice, default_kind: PeripheralKind) -> PeripheralKind {
    let name = format!("{} {}", dev.manufacturer, dev.product).to_ascii_lowercase();
    if name.contains("headset")
        || name.contains("headphone")
        || name.contains("earbud")
        || name.contains("buds")
        || name.contains("arctis")
        || name.contains("barracuda")
        || name.contains("blackshark")
        || name.contains("kraken")
        || name.contains("virtuoso")
        || name.contains("astro")
        || name.contains("inzone")
        || name.contains("pulse")
        || name.contains("quantum")
        || name.contains("evolve")
        || name.contains("voyager")
    {
        return PeripheralKind::Headset;
    }
    if name.contains("controller")
        || name.contains("gamepad")
        || name.contains("dualsense")
        || name.contains("dualshock")
        || name.contains("joy-con")
        || name.contains("direwolf")
        || name.contains("vader")
        || name.contains("apex ")
        || name.contains("8bitdo")
        || name.contains("gamesir")
    {
        return PeripheralKind::Controller;
    }
    if name.contains("keyboard")
        || name.contains("keychron")
        || name.contains("blackwidow")
        || name.contains("deathstalker")
        || name.contains("mx keys")
        || name.contains("g915")
        || name.contains("g715")
        || name.contains("pro x tkl")
        || name.contains("k65")
        || name.contains("k70")
        || name.contains("k100")
        || name.contains("azoth")
        || name.contains("claymore")
        || name.contains("falchion")
        || name.contains("scope")
        || name.contains("aula")
        || name.contains("ak820")
        || name.contains("af82")
        || name.contains("nuphy")
        || name.contains("lofree")
        || name.contains("k652")
        || name.contains("k87")
        || name.contains("g75")
        || name.contains("g98")
        || name.contains("kb")
    {
        return PeripheralKind::Keyboard;
    }
    if name.contains("mouse")
        || name.contains("superlight")
        || name.contains("viper")
        || name.contains("deathadder")
        || name.contains("basilisk")
        || name.contains("naga")
        || name.contains("orochi")
        || name.contains("cobra")
        || name.contains("aerox")
        || name.contains("rival")
        || name.contains("mx master")
        || name.contains("mx anywhere")
        || name.contains("mx vertical")
        || name.contains("g502")
        || name.contains("g305")
        || name.contains("g903")
        || name.contains("g703")
        || name.contains("g pro")
        || name.contains("r5 ultra")
        || name.contains("attack shark")
        || name.contains("lamzu")
        || name.contains("pulsar")
        || name.contains("vxe")
        || name.contains("gladius")
        || name.contains("harpe")
        || name.contains("keris")
        || name.contains("spatha")
        || name.contains("sabre")
        || name.contains("dark core")
        || name.contains("trackball")
    {
        return PeripheralKind::Mouse;
    }

    // Fall back to USB HID top-level usages (Mouse 01:02, Keyboard 01:06, Gamepad 01:05/04)
    let has_gamepad = dev.has_collection(0x01, 0x05) || dev.has_collection(0x01, 0x04);
    let has_mouse = dev.has_collection(0x01, 0x02);
    let has_kb = dev.has_collection(0x01, 0x06);
    if has_gamepad {
        return PeripheralKind::Controller;
    }
    if has_mouse && !has_kb {
        return PeripheralKind::Mouse;
    }
    if has_kb && !has_mouse {
        return PeripheralKind::Keyboard;
    }
    default_kind
}

/// Polls all matched HID drivers across all logical HID devices, preserving last-known
/// percentage when a wireless mouse/headset temporarily enters sleep mode.
pub fn poll_all_hid_devices(
    logical: &[LogicalHidDevice],
    pnp: &PnpSnapshot,
    previous_by_id: &HashMap<String, PeripheralState>,
) -> Vec<(DriverReading, bool)> {
    let mut results: Vec<(DriverReading, bool)> = Vec::new();
    let mut handled_ids: Vec<String> = Vec::new();

    for dev in logical {
        // 1. Logitech HID++ 2.0 / Lightspeed multi-device / F2 / Logitech Headsets
        if let Some(mut items) = logitech::try_poll(dev) {
            handled_ids.push(dev.id.clone());
            for r in items.drain(..) {
                results.push((r, true));
            }
            continue;
        }

        // 2. Razer (79 mice & keyboards + Barracuda X 2022 RACE + BlackShark/Kraken/Nari headsets)
        if let Some(r) = razer::try_poll(dev) {
            handled_ids.push(dev.id.clone());
            results.push((r, true));
            continue;
        }

        // 3. Dedicated Game Controllers (PlayStation DualSense/DS4, Nintendo Switch, Flydigi Native/DInput,
        //    8BitDo, Steam, NVIDIA SHIELD, Amazon Luna, SInput)
        if let Some(r) = controllers::try_poll_hid(dev) {
            handled_ids.push(dev.id.clone());
            results.push((r, true));
            continue;
        }

        // 4. Table-driven protocols (SteelSeries, HyperX, Corsair, ASUS ROG/TUF, Sony Audio, Audeze,
        //    JBL, Jabra, Poly, EPOS, Lenovo, FIFINE, HECATE, AULA, AJAZZ, NuPhy, Keychron, Lofree,
        //    Alienware, Red Square, GANSS, GameSir, MCHOSE, ATK, VGN, Pulsar, MSI, NZXT, Cooler Master,
        //    VAXEE, Waizowl, Darmoshark N5, Ninjutso, Delux, Redragon M690, CROCIRIS, DARKRIM, Zebronics, 1EA7)
        if let Some(r) = table_devices::try_poll(dev, previous_by_id) {
            handled_ids.push(dev.id.clone());
            results.push((r, true));
            continue;
        }

        // 5. OEM Mice & Keyboards (Attack Shark R5 Ultra / Sinowealth / LAMZU / Glorious / WLmouse / MCHOSE A5,
        //    Beken 1D57, Compx 2.4G KBs, Kysona/VXE/Pulsar/Redragon, GearHub/YICHIP/Rongyuan, Akko/Telink/CHERRY,
        //    ATK Holtek/BitMouse, MCHOSE RealTek/V9 Turbo+, YJX, Rapoo VT, Darmoshark M3, BY Tech, Bloody, ELECOM)
        if let Some(r) = mice_kb_oem::try_poll(dev, previous_by_id) {
            handled_ids.push(dev.id.clone());
            results.push((r, true));
            continue;
        }

        // 5b. Universal Standards-Compliant USB-IF HID Battery Strength (0x0006:0x0020) — read-only!
        if let Some(r) = generic_hid::try_poll(dev) {
            handled_ids.push(dev.id.clone());
            results.push((r, true));
            continue;
        }
    }

    // 6. XInput & Flydigi SpaceStationService / Xbox Wireless Controllers
    let already_has_ctrl = results
        .iter()
        .any(|(r, _)| r.kind == PeripheralKind::Controller && !r.asleep_or_off);
    if !already_has_ctrl {
        for r in controllers::poll_xinput_and_flydigi_fallback(pnp, previous_by_id) {
            results.push((r, true));
        }
    }

    // 7. Known non-telemetry 2.4G/USB fallback badges for Redragon K652 & Redragon H510-PRO
    //    (will be superseded cleanly by Bluetooth in devices/mod.rs if BT is active!)
    for dev in logical {
        if handled_ids.contains(&dev.id) {
            continue;
        }
        if let Some(r) = table_devices::try_non_telemetry_status(dev) {
            results.push((r, false));
        }
    }

    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::pnp_bt::infer_bt_peripheral_kind;

    #[test]
    fn test_voltage_interpolation_and_scale() {
        let curve = &[(4200, 100), (3850, 50), (3500, 0)];
        assert_eq!(from_voltage(4250, curve), 100);
        assert_eq!(from_voltage(4200, curve), 100);
        assert_eq!(from_voltage(3850, curve), 50);
        assert_eq!(from_voltage(3675, curve), 25);
        assert_eq!(from_voltage(3400, curve), 0);

        assert_eq!(scale(0, 0, 4), 0);
        assert_eq!(scale(2, 0, 4), 50);
        assert_eq!(scale(4, 0, 4), 100);
    }

    #[test]
    fn test_universal_bt_classifier() {
        assert_eq!(infer_bt_peripheral_kind("BT 5.0KB", "BTHLE\\DEV_DA90742CC503"), PeripheralKind::Keyboard);
        assert_eq!(infer_bt_peripheral_kind("H510-PRO", "BTHENUM\\DEV_0076243423DF"), PeripheralKind::Headset);
        assert_eq!(infer_bt_peripheral_kind("Logitech G435", "BTHHFENUM\\..."), PeripheralKind::Headset);
        assert_eq!(infer_bt_peripheral_kind("QCY T13", "BTHHFENUM\\..."), PeripheralKind::Headset);
        assert_eq!(infer_bt_peripheral_kind("Keychron K6 Pro", "BTHLE\\..."), PeripheralKind::Keyboard);
        assert_eq!(infer_bt_peripheral_kind("MX Master 3S", "BTHLE\\..."), PeripheralKind::Mouse);
        assert_eq!(infer_bt_peripheral_kind("Xbox Wireless Controller", "BTHENUM\\00001124"), PeripheralKind::Controller);
        assert_eq!(infer_bt_peripheral_kind("DualSense Wireless Controller", "BTHENUM\\00001124"), PeripheralKind::Controller);
    }
}
