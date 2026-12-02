use crate::config::AppConfig;
use crate::devices::hid_win::HidDeviceInfo;
use crate::devices::pnp_bt::{PnpSnapshot, find_bt_battery_by_keywords};
use crate::devices::{ConnectionMode, PeripheralKind, PeripheralState};

const VID_H510_PRO: u16 = 0x040B;
const PID_H510_PRO: u16 = 0x0897;

pub fn read_redragon_h510_pro(
    hid_devices: &[HidDeviceInfo],
    pnp: &PnpSnapshot,
    cfg: &AppConfig,
) -> PeripheralState {
    // 1. Bluetooth PnP (HFP / BLE reports exact battery % on Windows)
    if let Some(bt) = find_bt_battery_by_keywords(
        pnp,
        &cfg.headset_bt_keywords,
        &["k652", "azure", "keyboard", "mouse", "attack", "xbox", "direwolf", "flydigi"],
    ) {
        return PeripheralState {
            kind: PeripheralKind::Headset,
            model_name: "Redragon H510-PRO (Zeus Pro)".into(),
            connected: true,
            connection: ConnectionMode::Bluetooth,
            percentage: Some(bt.battery_percent),
            charging: false,
            detail: format!("Bluetooth ({}) — {}%", bt.name, bt.battery_percent),
        };
    }

    let mut usb_present = false;
    let mut dongle_present = false;

    for d in hid_devices
        .iter()
        .filter(|d| d.vendor_id == VID_H510_PRO && d.product_id == PID_H510_PRO)
    {
        let prod = d.product.to_ascii_lowercase();
        if prod.contains("usb") || (d.usage_page == 0xF100 && d.input_len == 9) {
            usb_present = true;
        } else if prod.contains("wireless") || (d.usage_page == 0xF100 && d.input_len == 13) {
            dongle_present = true;
        } else {
            dongle_present = true;
        }
    }

    // 2. USB-C wired mode (charging / powered over USB)
    if usb_present {
        let extra = if dongle_present {
            " + Dongle 2.4G plugado"
        } else {
            ""
        };
        return PeripheralState {
            kind: PeripheralKind::Headset,
            model_name: "Redragon H510-PRO (Zeus Pro)".into(),
            connected: true,
            connection: ConnectionMode::Usb,
            percentage: None,
            charging: true,
            detail: format!("USB-C (Carregando{}) • Use Bluetooth p/ % exata", extra),
        };
    }

    // 3. 2.4GHz Wireless dongle mode (XiiSound 040B:0897 does not broadcast battery over 2.4G)
    if dongle_present {
        return PeripheralState {
            kind: PeripheralKind::Headset,
            model_name: "Redragon H510-PRO (Zeus Pro)".into(),
            connected: true,
            connection: ConnectionMode::Wireless24G,
            percentage: None,
            charging: false,
            detail: "Dongle 2.4GHz (sem telemetria) • Use Bluetooth p/ % exata".into(),
        };
    }

    PeripheralState::disconnected(PeripheralKind::Headset, "Redragon H510-PRO (Zeus Pro)")
}
