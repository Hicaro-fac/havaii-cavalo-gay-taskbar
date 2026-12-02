pub mod drivers;
pub mod hid_win;
pub mod pnp_bt;

use std::collections::HashMap;

use crate::config::AppConfig;
use crate::devices::pnp_bt::BluetoothBatteryDevice;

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

    pub fn sort_order(self) -> u8 {
        match self {
            Self::Mouse => 0,
            Self::Keyboard => 1,
            Self::Headset => 2,
            Self::Controller => 3,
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
    pub id: String,
    pub kind: PeripheralKind,
    pub model_name: String,
    pub connected: bool,
    pub connection: ConnectionMode,
    pub percentage: Option<u8>,
    pub charging: bool,
    pub detail: String,
}

impl PeripheralState {
    pub fn disconnected(id: impl Into<String>, kind: PeripheralKind, model_name: &str) -> Self {
        Self {
            id: id.into(),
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

fn matches_keywords(bt: &BluetoothBatteryDevice, keywords: &[String], exclude: &[&str]) -> bool {
    let haystack = format!("{} {}", bt.name, bt.instance_id).to_ascii_lowercase();
    if exclude
        .iter()
        .any(|ex| !ex.is_empty() && haystack.contains(&ex.to_ascii_lowercase()))
    {
        return false;
    }
    keywords
        .iter()
        .any(|kw| !kw.is_empty() && haystack.contains(&kw.to_ascii_lowercase()))
}

fn clean_bt_name(name: &str) -> String {
    let mut s = name.trim().to_string();
    for suffix in [" Hands-Free AG", " Hands-Free", " Audio", " Avrcp Transport"] {
        if let Some(idx) = s.to_ascii_lowercase().find(&suffix.to_ascii_lowercase()) {
            s.truncate(idx);
        }
    }
    let trimmed = s.trim();
    if trimmed.is_empty() {
        "Dispositivo Bluetooth".into()
    } else {
        trimmed.to_string()
    }
}

fn classify_bt_device(
    bt: &BluetoothBatteryDevice,
    cfg: &AppConfig,
    has_k652_hw: bool,
    has_h510_hw: bool,
) -> (String, PeripheralKind, String) {
    let hay = format!("{} {}", bt.name, bt.instance_id).to_ascii_lowercase();

    // Known creator/popular hardware friendly aliases
    if matches_keywords(
        bt,
        &cfg.keyboard_bt_keywords,
        &["h510", "zeus", "headset", "mouse", "attack", "xbox", "direwolf", "flydigi"],
    ) {
        let is_k652 = hay.contains("k652")
            || hay.contains("azure")
            || hay.contains("vid&02000e_pid&3412")
            || (has_k652_hw && (hay.contains("bt 5.0kb") || hay.contains("5.0kb")));
        if is_k652 {
            return (
                "redragon:k652".into(),
                PeripheralKind::Keyboard,
                "Redragon Azure K652GG-RGB-PRO".into(),
            );
        }
        return (
            format!("bt:{}", bt.name.to_ascii_lowercase()),
            PeripheralKind::Keyboard,
            clean_bt_name(&bt.name),
        );
    }

    if matches_keywords(
        bt,
        &cfg.headset_bt_keywords,
        &["k652", "azure", "keyboard", "mouse", "attack", "xbox", "direwolf", "flydigi"],
    ) {
        let is_h510 = hay.contains("h510") || hay.contains("zeus") || has_h510_hw;
        if is_h510 && (hay.contains("h510") || hay.contains("zeus") || hay.contains("redragon")) {
            return (
                "redragon:h510_pro".into(),
                PeripheralKind::Headset,
                "Redragon H510-PRO (Zeus Pro)".into(),
            );
        }
        return (
            format!("bt:{}", bt.name.to_ascii_lowercase()),
            PeripheralKind::Headset,
            clean_bt_name(&bt.name),
        );
    }

    if matches_keywords(
        bt,
        &cfg.controller_bt_keywords,
        &["keyboard", "mouse", "headset", "h510", "k652", "attack"],
    ) {
        if hay.contains("direwolf") || hay.contains("flydigi") || hay.contains("b3b3e7d95702") {
            return (
                "xinput:flydigi".into(),
                PeripheralKind::Controller,
                "Flydigi Direwolf 4".into(),
            );
        }
        return (
            format!("bt:{}", bt.name.to_ascii_lowercase()),
            PeripheralKind::Controller,
            clean_bt_name(&bt.name),
        );
    }

    if matches_keywords(bt, &cfg.mouse_bt_keywords, &["keyboard", "headset", "xbox"]) {
        if hay.contains("r5 ultra") || hay.contains("r5-ultra") || hay.contains("attack shark") {
            return (
                "attack_shark:r5_ultra".into(),
                PeripheralKind::Mouse,
                "Attack Shark R5 Ultra".into(),
            );
        }
        return (
            format!("bt:{}", bt.name.to_ascii_lowercase()),
            PeripheralKind::Mouse,
            clean_bt_name(&bt.name),
        );
    }

    // Universal Bluetooth classification for ANY device on any user's PC!
    let clean = clean_bt_name(&bt.name);
    let key = format!("bt:{}", clean.to_ascii_lowercase());
    (key, bt.inferred_kind, clean)
}

pub fn poll_all_peripherals(
    cfg: &AppConfig,
    previous: Option<&[PeripheralState]>,
) -> Vec<PeripheralState> {
    let raw_hid = hid_win::enumerate_hid_devices();
    let logical = hid_win::group_logical_devices(&raw_hid);
    let pnp = pnp_bt::scan_pnp_snapshot();

    let mut prev_map: HashMap<String, PeripheralState> = HashMap::new();
    if let Some(prev) = previous {
        for st in prev {
            prev_map.insert(st.id.clone(), st.clone());
        }
    }

    let has_k652_hw = raw_hid.iter().any(|d| {
        (d.vendor_id == 0x258A && d.product_id == 0x0049)
            || (d.vendor_id == 0x25A7 && d.product_id == 0xFA70)
    });
    let has_h510_hw = raw_hid
        .iter()
        .any(|d| d.vendor_id == 0x040B && d.product_id == 0x0897);

    // Map of id -> (PeripheralState, priority)
    // priority: 3 = live HID/XInput percentage, 2 = live Bluetooth percentage, 1 = USB/2.4G connected no %, 0 = sleeping/off
    let mut by_id: HashMap<String, (PeripheralState, u8)> = HashMap::new();

    // 1. Poll all universal HID & XInput drivers
    let hid_results = drivers::poll_all_hid_devices(&logical, &pnp, &prev_map);
    for (r, _has_telemetry) in hid_results {
        let connected = !r.asleep_or_off || r.percentage.is_some();
        let prio = if r.percentage.is_some() {
            3
        } else if connected {
            1
        } else {
            0
        };
        let state = PeripheralState {
            id: r.id.clone(),
            kind: r.kind,
            model_name: r.model_name,
            connected,
            connection: if connected {
                r.connection
            } else {
                ConnectionMode::Disconnected
            },
            percentage: r.percentage,
            charging: r.charging,
            detail: r.detail,
        };

        let replace = by_id
            .get(&r.id)
            .map(|(_, existing_prio)| prio > *existing_prio)
            .unwrap_or(true);
        if replace {
            by_id.insert(r.id, (state, prio));
        }
    }

    // 2. Merge ALL active Bluetooth Classic (HFP) & BLE (GATT 0x180F/0x2A19) battery devices
    for bt in &pnp.battery_devices {
        let (id, kind, model_name) = classify_bt_device(bt, cfg, has_k652_hw, has_h510_hw);

        // Skip if same Bluetooth device is already read with a live HID percentage
        if let Some((existing, prio)) = by_id.get(&id) {
            if *prio >= 3 && existing.percentage.is_some() {
                continue;
            }
        }
        // Also avoid duplicating a controller/mouse/headset that already has an active HID percentage with matching name
        let bt_lower = model_name.to_ascii_lowercase();
        let already_hid_by_name = by_id.values().any(|(s, prio)| {
            *prio >= 3
                && s.kind == kind
                && s.percentage.is_some()
                && (s.model_name.to_ascii_lowercase().contains(&bt_lower)
                    || bt_lower.contains(&s.model_name.to_ascii_lowercase()))
        });
        if already_hid_by_name {
            continue;
        }

        let state = PeripheralState {
            id: id.clone(),
            kind,
            model_name,
            connected: true,
            connection: ConnectionMode::Bluetooth,
            percentage: Some(bt.battery_percent),
            charging: false,
            detail: format!("Bluetooth ({}) — {}%", bt.name, bt.battery_percent),
        };
        by_id.insert(id, (state, 2));
    }

    // 3. Keep recently disconnected peripherals seen earlier in this session (when show_disconnected = true)
    if cfg.show_disconnected {
        for (old_id, old_state) in prev_map {
            if !by_id.contains_key(&old_id) {
                by_id.insert(
                    old_id.clone(),
                    (
                        PeripheralState::disconnected(old_id, old_state.kind, &old_state.model_name),
                        0,
                    ),
                );
            }
        }
    }

    let mut list: Vec<PeripheralState> = by_id.into_values().map(|(s, _)| s).collect();

    // Sort cleanly: Mouse -> Teclado -> Headset -> Controle, connected first, then alphabetically
    list.sort_by(|a, b| {
        a.kind
            .sort_order()
            .cmp(&b.kind.sort_order())
            .then_with(|| b.connected.cmp(&a.connected))
            .then_with(|| {
                a.model_name
                    .to_ascii_lowercase()
                    .cmp(&b.model_name.to_ascii_lowercase())
            })
    });

    list
}

/// Builds a human-readable diagnostic report for troubleshooting or CLI `--diagnose`.
pub fn build_diagnostic_report(cfg: &AppConfig) -> String {
    let raw_hid = hid_win::enumerate_hid_devices();
    let logical = hid_win::group_logical_devices(&raw_hid);
    let pnp = pnp_bt::scan_pnp_snapshot();
    let states = poll_all_peripherals(cfg, None);

    let mut out = String::new();
    out.push_str("=== Havaii Cavalo Gay Taskbar v2.0.1 (Universal) — Diagnóstico ===\r\n\r\n");
    out.push_str(&format!(
        "[Periféricos Monitorados ({} detectados)]\r\n",
        states.len()
    ));
    if states.is_empty() {
        out.push_str("  (Nenhum periférico compatível detectado no momento)\r\n");
    } else {
        for s in &states {
            out.push_str(&format!(
                "• {} ({}): [{}] {}\r\n",
                s.kind.short_label(),
                s.model_name,
                s.badge_text(),
                s.detail
            ));
        }
    }

    out.push_str("\r\n[Dispositivos Bluetooth/PnP com Bateria Reportada pelo Windows]\r\n");
    if pnp.battery_devices.is_empty() {
        out.push_str("  (Nenhum dispositivo Bluetooth reportando bateria no momento)\r\n");
    } else {
        for b in &pnp.battery_devices {
            out.push_str(&format!(
                "  - {} ({}) : {}% (BT={}) [{}]\r\n",
                b.name,
                b.inferred_kind.short_label(),
                b.battery_percent,
                b.is_bluetooth,
                b.instance_id
            ));
        }
    }

    out.push_str(&format!(
        "\r\n[Dispositivos HID Lógicos Detectados ({})]\r\n",
        logical.len()
    ));
    for d in &logical {
        let vendor_pages: Vec<String> = d
            .channels
            .iter()
            .filter(|c| c.usage_page >= 0xFF00 || matches!(c.usage_page, 0x008C | 0x01C0 | 0x000A))
            .map(|c| {
                format!(
                    "{:04X}:{:04X}(I{}/O{}/F{})",
                    c.usage_page, c.usage, c.input_len, c.output_len, c.feature_len
                )
            })
            .collect();
        out.push_str(&format!(
            "  - {:04X}:{:04X} | {} / {} | ch={} {}\r\n",
            d.vendor_id,
            d.product_id,
            d.manufacturer,
            d.product,
            d.channels.len(),
            if vendor_pages.is_empty() {
                String::new()
            } else {
                format!("vendor=[{}]", vendor_pages.join(", "))
            }
        ));
    }
    out
}
