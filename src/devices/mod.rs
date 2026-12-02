pub mod attack_shark;
pub mod flydigi;
pub mod hid_win;
pub mod pnp_bt;
pub mod redragon_h510;
pub mod redragon_k652;

use crate::config::AppConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PeripheralKind {
    Mouse,
    Keyboard,
    Headset,
    Controller,
}

impl PeripheralKind {
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Mouse => "Mouse",
            Self::Keyboard => "Teclado",
            Self::Headset => "Headset",
            Self::Controller => "Controle",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionMode {
    Disconnected,
    Usb,
    Wireless24G,
    Bluetooth,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralState {
    pub kind: PeripheralKind,
    pub model_name: String,
    pub connected: bool,
    pub connection: ConnectionMode,
    pub percentage: Option<u8>,
    pub charging: bool,
    pub detail: String,
}

impl PeripheralState {
    pub fn disconnected(kind: PeripheralKind, model_name: &str) -> Self {
        Self {
            kind,
            model_name: model_name.into(),
            connected: false,
            connection: ConnectionMode::Disconnected,
            percentage: None,
            charging: false,
            detail: "Desconectado".into(),
        }
    }

    /// Compact text shown next to the small icon in the taskbar / tray.
    pub fn badge_text(&self) -> String {
        if !self.connected {
            return "--".into();
        }
        if let Some(pct) = self.percentage {
            if self.charging {
                format!("⚡{}%", pct)
            } else {
                format!("{}%", pct)
            }
        } else {
            match self.connection {
                ConnectionMode::Usb => "USB".into(),
                ConnectionMode::Wireless24G => "2.4G".into(),
                ConnectionMode::Bluetooth => "BT".into(),
                ConnectionMode::Disconnected => "--".into(),
            }
        }
    }

    /// Shorter 2-3 char text for 16x16/32x32 single-icon System Tray mode.
    pub fn tray_micro_text(&self) -> String {
        if !self.connected {
            return "--".into();
        }
        if let Some(pct) = self.percentage {
            if pct >= 100 {
                "100".into()
            } else {
                format!("{}%", pct)
            }
        } else {
            match self.connection {
                ConnectionMode::Usb => "USB".into(),
                ConnectionMode::Wireless24G => "2.4".into(),
                ConnectionMode::Bluetooth => "BT".into(),
                ConnectionMode::Disconnected => "--".into(),
            }
        }
    }
}

pub fn poll_all_peripherals(
    cfg: &AppConfig,
    previous: Option<&[PeripheralState; 4]>,
) -> [PeripheralState; 4] {
    let hid_devices = hid_win::enumerate_hid_devices();
    let pnp = pnp_bt::scan_pnp_snapshot();

    let mouse = attack_shark::read_attack_shark(
        &hid_devices,
        &pnp,
        cfg,
        previous.map(|p| &p[0]),
    );
    let keyboard = redragon_k652::read_redragon_k652(&hid_devices, &pnp, cfg);
    let headset = redragon_h510::read_redragon_h510_pro(&hid_devices, &pnp, cfg);
    let controller = flydigi::read_flydigi_direwolf4(
        &hid_devices,
        &pnp,
        cfg,
        previous.map(|p| &p[3]),
    );

    [mouse, keyboard, headset, controller]
}

/// Builds a human-readable diagnostic report for troubleshooting or CLI `--diagnose`.
pub fn build_diagnostic_report(cfg: &AppConfig) -> String {
    let hid_devices = hid_win::enumerate_hid_devices();
    let pnp = pnp_bt::scan_pnp_snapshot();
    let states = poll_all_peripherals(cfg, None);

    let mut out = String::new();
    out.push_str("=== Havaii Cavalo Gay Taskbar — Diagnóstico ===\r\n\r\n");
    out.push_str("[Periféricos Monitorados]\r\n");
    for s in &states {
        out.push_str(&format!(
            "• {} ({}): [{}] {}\r\n",
            s.kind.short_label(),
            s.model_name,
            s.badge_text(),
            s.detail
        ));
    }

    out.push_str("\r\n[Dispositivos Bluetooth/PnP com Bateria Reportada pelo Windows]\r\n");
    if pnp.battery_devices.is_empty() {
        out.push_str("  (Nenhum dispositivo Bluetooth reportando bateria no momento)\r\n");
    } else {
        for b in &pnp.battery_devices {
            out.push_str(&format!(
                "  - {} : {}% (BT={}) [{}]\r\n",
                b.name, b.battery_percent, b.is_bluetooth, b.instance_id
            ));
        }
    }

    out.push_str("\r\n[Interfaces HID Relevantes Detectadas]\r\n");
    for d in &hid_devices {
        if matches!(d.vendor_id, 0x373E | 0x258A | 0x25A7 | 0x040B | 0x045E | 0x04B4 | 0x37D7) {
            out.push_str(&format!(
                "  - {:04X}:{:04X} UP={:04X} U={:04X} IN={} OUT={} FEAT={} | {} / {}\r\n",
                d.vendor_id,
                d.product_id,
                d.usage_page,
                d.usage,
                d.input_len,
                d.output_len,
                d.feature_len,
                d.manufacturer,
                d.product
            ));
        }
    }
    out
}
