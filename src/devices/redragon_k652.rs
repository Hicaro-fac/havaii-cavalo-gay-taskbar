use crate::config::AppConfig;
use crate::devices::hid_win::HidDeviceInfo;
use crate::devices::pnp_bt::{PnpSnapshot, find_bt_battery_by_keywords};
use crate::devices::{ConnectionMode, PeripheralKind, PeripheralState};

const VID_K652_USB: u16 = 0x258A;
const PID_K652_USB: u16 = 0x0049;

const VID_K652_DONGLE: u16 = 0x25A7;
const PID_K652_DONGLE: u16 = 0xFA70;

pub fn read_redragon_k652(
    hid_devices: &[HidDeviceInfo],
    pnp: &PnpSnapshot,
    cfg: &AppConfig,
) -> PeripheralState {
    // 1. Bluetooth PnP / BLE GATT (provides exact 0-100% battery on K652GG-RGB-PRO)
    if let Some(bt) = find_bt_battery_by_keywords(
        pnp,
        &cfg.keyboard_bt_keywords,
        &["h510", "zeus", "headset", "mouse", "attack", "xbox", "direwolf", "flydigi"],
    ) {
        return PeripheralState {
            kind: PeripheralKind::Keyboard,
            model_name: "Redragon Azure K652GG-RGB-PRO".into(),
            connected: true,
            connection: ConnectionMode::Bluetooth,
            percentage: Some(bt.battery_percent),
            charging: false,
            detail: format!("Bluetooth ({}) — {}%", bt.name, bt.battery_percent),
        };
    }

    let usb_present = hid_devices
        .iter()
        .any(|d| d.vendor_id == VID_K652_USB && d.product_id == PID_K652_USB);
    let dongle_present = hid_devices
        .iter()
        .any(|d| d.vendor_id == VID_K652_DONGLE && d.product_id == PID_K652_DONGLE);

    // 2. USB-C wired mode (charging / powered over cable)
    if usb_present {
        let extra = if dongle_present {
            " + Dongle 2.4G plugado"
        } else {
            ""
        };
        return PeripheralState {
            kind: PeripheralKind::Keyboard,
            model_name: "Redragon Azure K652GG-RGB-PRO".into(),
            connected: true,
            connection: ConnectionMode::Usb,
            percentage: None,
            charging: true,
            detail: format!("USB-C (Carregando{}) • Use Bluetooth p/ % exata", extra),
        };
    }

    // 3. 2.4GHz Wireless dongle mode (Compx 25A7:FA70 does not expose battery telemetry)
    if dongle_present {
        return PeripheralState {
            kind: PeripheralKind::Keyboard,
            model_name: "Redragon Azure K652GG-RGB-PRO".into(),
            connected: true,
            connection: ConnectionMode::Wireless24G,
            percentage: None,
            charging: false,
            detail: "Dongle 2.4GHz (sem telemetria) • Use Bluetooth p/ % exata".into(),
        };
    }

    PeripheralState::disconnected(PeripheralKind::Keyboard, "Redragon Azure K652GG-RGB-PRO")
}
