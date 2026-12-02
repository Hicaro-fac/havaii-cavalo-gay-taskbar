use std::thread;
use std::time::Duration;

use crate::config::AppConfig;
use crate::devices::hid_win::{HidDeviceInfo, HidHandle};
use crate::devices::pnp_bt::{PnpSnapshot, find_bt_battery_by_keywords};
use crate::devices::{ConnectionMode, PeripheralKind, PeripheralState};

const VID_ATTACK_SHARK: u16 = 0x373E;
const PID_R5_ULTRA_WIRED: u16 = 0x0046;
const PID_R5_ULTRA_WIRELESS: u16 = 0x0047;

pub fn read_attack_shark(
    hid_devices: &[HidDeviceInfo],
    pnp: &PnpSnapshot,
    cfg: &AppConfig,
    previous: Option<&PeripheralState>,
) -> PeripheralState {
    // 1. Try direct HID Feature Report protocol (verified on Attack Shark R5 Ultra 373E:0046 / 0047)
    let mut candidates: Vec<&HidDeviceInfo> = hid_devices
        .iter()
        .filter(|d| {
            d.vendor_id == VID_ATTACK_SHARK
                && (d.product_id == PID_R5_ULTRA_WIRED || d.product_id == PID_R5_ULTRA_WIRELESS)
                && d.feature_len >= 65
        })
        .collect();

    // Prioritize MI_02 / UsagePage 0xFFFF / Usage 0x0000
    candidates.sort_by_key(|d| {
        (
            !(d.usage_page == 0xFFFF && d.usage == 0x0000),
            !(d.interface_num == Some(2)),
            !(d.usage_page == 0xFFFF),
        )
    });

    if let Some(dev) = candidates.first() {
        let is_wired = dev.product_id == PID_R5_ULTRA_WIRED;
        let conn = if is_wired {
            ConnectionMode::Usb
        } else {
            ConnectionMode::Wireless24G
        };

        if let Some((pct, charging, asleep)) = poll_r5_ultra_feature(&dev.path, dev.feature_len as usize) {
            if asleep {
                // Keep last valid percentage if mouse entered wireless sleep
                let last_pct = previous.and_then(|p| p.percentage);
                return PeripheralState {
                    kind: PeripheralKind::Mouse,
                    model_name: "Attack Shark R5 Ultra".into(),
                    connected: true,
                    connection: conn,
                    percentage: last_pct,
                    charging: false,
                    detail: match last_pct {
                        Some(p) => format!("Em repouso (2.4GHz) — última leitura: {}%", p),
                        None => "Conectado em repouso (mova o mouse para atualizar)".into(),
                    },
                };
            }

            // Filter transient link-blink 0% glitches in wireless mode
            if pct == 0 && !is_wired {
                if let Some(prev) = previous {
                    if let Some(last_pct) = prev.percentage {
                        if last_pct > 5 {
                            return PeripheralState {
                                kind: PeripheralKind::Mouse,
                                model_name: "Attack Shark R5 Ultra".into(),
                                connected: true,
                                connection: conn,
                                percentage: Some(last_pct),
                                charging: false,
                                detail: format!("2.4GHz Wireless — {}%", last_pct),
                            };
                        }
                    }
                }
            }

            let detail = if is_wired {
                if charging {
                    format!("USB-C (Carregando) — {}%", pct)
                } else if pct == 100 {
                    "USB-C (Carga completa) — 100%".into()
                } else {
                    format!("USB-C — {}%", pct)
                }
            } else {
                format!("2.4GHz Wireless — {}%", pct)
            };

            return PeripheralState {
                kind: PeripheralKind::Mouse,
                model_name: "Attack Shark R5 Ultra".into(),
                connected: true,
                connection: conn,
                percentage: Some(pct),
                charging,
                detail,
            };
        }

        // Device is present on USB/2.4GHz, feature read temporarily failed
        let last_pct = previous.and_then(|p| p.percentage);
        return PeripheralState {
            kind: PeripheralKind::Mouse,
            model_name: "Attack Shark R5 Ultra".into(),
            connected: true,
            connection: conn,
            percentage: last_pct,
            charging: is_wired,
            detail: if is_wired {
                "Conectado via USB-C (aguardando leitura)".into()
            } else {
                "Dongle 2.4GHz conectado (mouse em repouso ou desligado)".into()
            },
        };
    }

    // 2. Fallback: Check Bluetooth PnP battery
    if let Some(bt) = find_bt_battery_by_keywords(pnp, &cfg.mouse_bt_keywords, &["keyboard", "headset", "xbox"]) {
        return PeripheralState {
            kind: PeripheralKind::Mouse,
            model_name: "Attack Shark R5 Ultra".into(),
            connected: true,
            connection: ConnectionMode::Bluetooth,
            percentage: Some(bt.battery_percent),
            charging: false,
            detail: format!("Bluetooth ({}) — {}%", bt.name, bt.battery_percent),
        };
    }

    // 3. Disconnected
    PeripheralState::disconnected(PeripheralKind::Mouse, "Attack Shark R5 Ultra")
}

/// Returns Some((percentage, is_charging, is_asleep))
fn poll_r5_ultra_feature(path: &str, report_len: usize) -> Option<(u8, bool, bool)> {
    let len = report_len.max(65);
    let handle = HidHandle::open_feature(path)?;

    let mut req = vec![0u8; len];
    // Verified Attack Shark R5 Ultra request prefix: 00 00 00 02 02 00 83
    let prefix = [0x00u8, 0x00, 0x00, 0x02, 0x02, 0x00, 0x83];
    req[..prefix.len()].copy_from_slice(&prefix);

    if !handle.set_feature(&req) {
        return None;
    }

    for attempt in 0..4 {
        thread::sleep(Duration::from_millis(if attempt == 0 { 30 } else { 40 }));
        let mut resp = vec![0u8; len];
        resp[0] = 0x00;
        if !handle.get_feature(&mut resp) {
            continue;
        }

        // 0xA4 = wireless mouse asleep
        if resp[1] == 0xA4 {
            return Some((0, false, true));
        }

        // 0xA3 = busy/ack -> retry GetFeature
        if resp[1] == 0xA3 {
            continue;
        }

        // Valid response: 00 A1 00 02 02 00 83 <charging> <percent>
        if resp[1] == 0xA1 && resp[4] == 0x02 && resp[6] == 0x83 && resp[8] <= 100 {
            let charging = resp[7] == 1;
            let pct = resp[8];
            return Some((pct, charging, false));
        }
    }
    None
}
