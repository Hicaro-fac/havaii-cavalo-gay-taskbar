use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW,
};

pub const APP_NAME: &str = "Havaii Cavalo Gay Taskbar";
pub const RUN_REG_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayMode {
    /// Barra compacta no canto direito da barra de tarefas (ícone + %) + 1 ícone mestre na bandeja
    TaskbarBar,
    /// 4 ícones individuais na bandeja do sistema (System Tray)
    TrayIcons,
    /// Barra na barra de tarefas + 4 ícones individuais na bandeja
    Both,
}

impl Default for DisplayMode {
    fn default() -> Self {
        Self::TaskbarBar
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub display_mode: DisplayMode,
    pub show_disconnected: bool,
    pub auto_start: bool,
    pub poll_interval_secs: u64,
    pub taskbar_offset_x: i32,
    pub mouse_bt_keywords: Vec<String>,
    pub keyboard_bt_keywords: Vec<String>,
    pub headset_bt_keywords: Vec<String>,
    pub controller_bt_keywords: Vec<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            display_mode: DisplayMode::TaskbarBar,
            show_disconnected: true,
            auto_start: true,
            poll_interval_secs: 15,
            taskbar_offset_x: 0,
            mouse_bt_keywords: vec![
                "attack shark".into(),
                "r5 ultra".into(),
                "r5-ultra".into(),
                "r5 mouse".into(),
            ],
            keyboard_bt_keywords: vec![
                "k652".into(),
                "azure".into(),
                "redragon".into(),
                "bt 5.0kb".into(),
                "bt 3.0kb".into(),
                "5.0kb".into(),
                "3.0kb".into(),
                "bt5.0kb".into(),
                "bt3.0kb".into(),
                "bt5.0 kb".into(),
                "bt3.0 kb".into(),
                "bt5.0 keyboard".into(),
                "bt3.0 keyboard".into(),
                "vid&02000e_pid&3412".into(),
            ],
            headset_bt_keywords: vec![
                "h510".into(),
                "zeus".into(),
                "redragon".into(),
                "wireless headset".into(),
            ],
            controller_bt_keywords: vec![
                "direwolf".into(),
                "flydigi".into(),
                "xbox wireless controller".into(),
                "b3b3e7d95702".into(),
            ],
        }
    }
}

impl AppConfig {
    pub fn exe_dir() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn config_path() -> PathBuf {
        Self::exe_dir().join("config.json")
    }

    pub fn load_or_create() -> Self {
        let path = Self::config_path();
        if let Ok(content) = std::fs::read_to_string(&path) {
            if let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&content) {
                if cfg.poll_interval_secs < 3 {
                    cfg.poll_interval_secs = 3;
                }
                // Ensure newly supported Bluetooth keyboard identifiers are merged into existing config.json
                let mut changed = false;
                for kw in ["bt 5.0kb", "bt 3.0kb", "5.0kb", "3.0kb", "vid&02000e_pid&3412"] {
                    if !cfg
                        .keyboard_bt_keywords
                        .iter()
                        .any(|existing| existing.eq_ignore_ascii_case(kw))
                    {
                        cfg.keyboard_bt_keywords.push(kw.into());
                        changed = true;
                    }
                }
                if changed {
                    let _ = cfg.save();
                }
                return cfg;
            }
        }
        let cfg = Self::default();
        let _ = cfg.save();
        cfg
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::config_path();
        let json = serde_json::to_string_pretty(self).unwrap_or_default();
        std::fs::write(path, json)
    }
}

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn is_autostart_enabled() -> bool {
    unsafe {
        let subkey = to_wide(RUN_REG_PATH);
        let value_name = to_wide(APP_NAME);
        let mut hkey = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let mut typ = 0u32;
        let mut size = 0u32;
        let res = RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            std::ptr::null_mut(),
            &mut typ,
            std::ptr::null_mut(),
            &mut size,
        );
        RegCloseKey(hkey);
        res == 0 && size > 0
    }
}

pub fn set_autostart(enable: bool) -> Result<(), String> {
    unsafe {
        let subkey = to_wide(RUN_REG_PATH);
        let value_name = to_wide(APP_NAME);
        let mut hkey = std::ptr::null_mut();
        let rc = RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_WRITE, &mut hkey);
        if rc != 0 {
            return Err(format!("RegOpenKeyExW falhou (codigo {})", rc));
        }

        let res = if enable {
            let exe_path = std::env::current_exe()
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .to_string();
            let quoted = format!("\"{}\"", exe_path);
            let wide = to_wide(&quoted);
            let byte_len = (wide.len() * 2) as u32;
            RegSetValueExW(
                hkey,
                value_name.as_ptr(),
                0,
                REG_SZ,
                wide.as_ptr() as *const u8,
                byte_len,
            )
        } else {
            let del = RegDeleteValueW(hkey, value_name.as_ptr());
            if del == 2 { 0 } else { del } // ERROR_FILE_NOT_FOUND is OK when disabling
        };

        RegCloseKey(hkey);
        if res == 0 {
            Ok(())
        } else {
            Err(format!("Falha ao atualizar Registro (codigo {})", res))
        }
    }
}
