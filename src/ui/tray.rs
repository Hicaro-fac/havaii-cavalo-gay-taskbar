use std::collections::HashMap;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

use crate::config::{APP_NAME, DisplayMode};
use crate::devices::PeripheralState;
use crate::ui::icons::{render_master_tray_icon, render_single_tray_icon};

pub const WM_TRAY_CALLBACK: u32 = 0x8000 + 20;
const MASTER_ICON_ID: u32 = 100;
const PERIPH_ICON_BASE_ID: u32 = 200;
const MAX_INDIVIDUAL_ICONS: usize = 8;

pub struct TrayManager {
    hwnd: HWND,
    master_added: bool,
    master_hicon: HICON,
    periph_icons: HashMap<u32, HICON>,
}

impl TrayManager {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            master_added: false,
            master_hicon: null_mut(),
            periph_icons: HashMap::new(),
        }
    }

    pub fn remove_all(&mut self) {
        if self.master_added {
            self.delete_icon(MASTER_ICON_ID);
            self.master_added = false;
        }
        Self::free_hicon(&mut self.master_hicon);

        let keys: Vec<u32> = self.periph_icons.keys().copied().collect();
        for uid in keys {
            self.delete_icon(uid);
            if let Some(mut h) = self.periph_icons.remove(&uid) {
                Self::free_hicon(&mut h);
            }
        }
    }

    /// Re-adds icons after Explorer restarts (`TaskbarCreated`).
    pub fn recreate(
        &mut self,
        mode: DisplayMode,
        show_disconnected: bool,
        states: &[PeripheralState],
        dark_theme: bool,
        dpi: u32,
    ) {
        self.master_added = false;
        let old: Vec<HICON> = self.periph_icons.drain().map(|(_, h)| h).collect();
        for mut h in old {
            Self::free_hicon(&mut h);
        }
        self.sync(mode, show_disconnected, states, dark_theme, dpi);
    }

    pub fn sync(
        &mut self,
        mode: DisplayMode,
        show_disconnected: bool,
        states: &[PeripheralState],
        dark_theme: bool,
        dpi: u32,
    ) {
        let icon_sz = ((32.0 * (dpi as f32 / 96.0)).round() as i32).clamp(32, 64);

        let visible_states: Vec<&PeripheralState> = states
            .iter()
            .filter(|s| show_disconnected || s.connected)
            .take(MAX_INDIVIDUAL_ICONS)
            .collect();

        // Always keep master icon if in TaskbarBar mode OR if no individual icons would be visible
        let want_individual =
            matches!(mode, DisplayMode::TrayIcons | DisplayMode::Both) && !visible_states.is_empty();
        let want_master = matches!(mode, DisplayMode::TaskbarBar) || !want_individual;

        // 1. Master icon
        if want_master {
            if let Some(new_icon) = render_master_tray_icon(states, dark_theme, icon_sz) {
                let mut tip = String::from(APP_NAME);
                if states.is_empty() {
                    tip.push_str("\nNenhum periférico detectado");
                } else {
                    for st in states.iter().take(5) {
                        tip.push('\n');
                        tip.push_str(&format!("{}: {}", st.kind.short_label(), st.badge_text()));
                    }
                }
                Self::upsert_icon(self.hwnd, MASTER_ICON_ID, &mut self.master_added, new_icon, &tip);
                Self::free_hicon(&mut self.master_hicon);
                self.master_hicon = new_icon;
            }
        } else if self.master_added {
            self.delete_icon(MASTER_ICON_ID);
            self.master_added = false;
            Self::free_hicon(&mut self.master_hicon);
        }

        // 2. Individual peripheral icons in System Tray (dynamic count up to MAX_INDIVIDUAL_ICONS)
        let active_count = if want_individual {
            visible_states.len()
        } else {
            0
        };

        // Remove stale icon slots no longer needed
        let stale: Vec<u32> = self
            .periph_icons
            .keys()
            .copied()
            .filter(|&uid| (uid - PERIPH_ICON_BASE_ID) as usize >= active_count)
            .collect();
        for uid in stale {
            self.delete_icon(uid);
            if let Some(mut h) = self.periph_icons.remove(&uid) {
                Self::free_hicon(&mut h);
            }
        }

        // Add/modify active slots in reverse order so first peripheral appears leftmost
        for idx in (0..active_count).rev() {
            let st = visible_states[idx];
            let uid = PERIPH_ICON_BASE_ID + idx as u32;
            if let Some(new_icon) = render_single_tray_icon(st, dark_theme, icon_sz) {
                let tip = format!("{}\n{}", st.model_name, st.detail);
                let mut added = self.periph_icons.contains_key(&uid);
                Self::upsert_icon(self.hwnd, uid, &mut added, new_icon, &tip);
                if let Some(mut old) = self.periph_icons.insert(uid, new_icon) {
                    Self::free_hicon(&mut old);
                }
            }
        }
    }

    fn upsert_icon(hwnd: HWND, uid: u32, added_flag: &mut bool, hicon: HICON, tip: &str) {
        unsafe {
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = uid;
            nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            nid.uCallbackMessage = WM_TRAY_CALLBACK;
            nid.hIcon = hicon;

            let wide: Vec<u16> = tip.encode_utf16().take(127).collect();
            for (i, &c) in wide.iter().enumerate() {
                nid.szTip[i] = c;
            }
            nid.szTip[wide.len().min(127)] = 0;

            if !*added_flag {
                if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
                    *added_flag = true;
                }
            } else if Shell_NotifyIconW(NIM_MODIFY, &nid) == 0 {
                if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
                    *added_flag = true;
                }
            }
        }
    }

    fn delete_icon(&self, uid: u32) {
        unsafe {
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.hwnd;
            nid.uID = uid;
            Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }

    fn free_hicon(slot: &mut HICON) {
        if !slot.is_null() {
            unsafe {
                DestroyIcon(*slot);
            }
            *slot = null_mut();
        }
    }
}

impl Drop for TrayManager {
    fn drop(&mut self) {
        self.remove_all();
    }
}
