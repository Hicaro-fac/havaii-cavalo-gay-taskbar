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
const PERIPH_ICON_BASE_ID: u32 = 200; // 200..203

pub struct TrayManager {
    hwnd: HWND,
    master_added: bool,
    master_hicon: HICON,
    periph_added: [bool; 4],
    periph_hicons: [HICON; 4],
}

impl TrayManager {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            master_added: false,
            master_hicon: null_mut(),
            periph_added: [false; 4],
            periph_hicons: [null_mut(); 4],
        }
    }

    pub fn remove_all(&mut self) {
        if self.master_added {
            self.delete_icon(MASTER_ICON_ID);
            self.master_added = false;
        }
        Self::free_hicon(&mut self.master_hicon);

        for i in 0..4 {
            if self.periph_added[i] {
                self.delete_icon(PERIPH_ICON_BASE_ID + i as u32);
                self.periph_added[i] = false;
            }
            Self::free_hicon(&mut self.periph_hicons[i]);
        }
    }

    /// Re-adds icons after Explorer restarts (`TaskbarCreated`).
    pub fn recreate(
        &mut self,
        mode: DisplayMode,
        show_disconnected: bool,
        states: &[PeripheralState; 4],
        dark_theme: bool,
        dpi: u32,
    ) {
        self.master_added = false;
        self.periph_added = [false; 4];
        self.sync(mode, show_disconnected, states, dark_theme, dpi);
    }

    pub fn sync(
        &mut self,
        mode: DisplayMode,
        show_disconnected: bool,
        states: &[PeripheralState; 4],
        dark_theme: bool,
        dpi: u32,
    ) {
        let icon_sz = ((32.0 * (dpi as f32 / 96.0)).round() as i32).clamp(32, 64);

        let want_master = matches!(mode, DisplayMode::TaskbarBar);
        let want_individual = matches!(mode, DisplayMode::TrayIcons | DisplayMode::Both);

        // 1. Master icon (shown when only TaskbarBar is active so user always has a tray anchor)
        if want_master {
            if let Some(new_icon) = render_master_tray_icon(states, dark_theme, icon_sz) {
                let mut tip = String::from(APP_NAME);
                for st in states {
                    tip.push('\n');
                    tip.push_str(&format!("{}: {}", st.kind.short_label(), st.badge_text()));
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

        // 2. Individual 4 peripheral icons in System Tray (reverse order so Mouse appears leftmost!)
        for idx in (0..4).rev() {
            let visible = want_individual && (show_disconnected || states[idx].connected);
            let uid = PERIPH_ICON_BASE_ID + idx as u32;
            if visible {
                if let Some(new_icon) = render_single_tray_icon(&states[idx], dark_theme, icon_sz) {
                    let tip = format!("{}\n{}", states[idx].model_name, states[idx].detail);
                    Self::upsert_icon(self.hwnd, uid, &mut self.periph_added[idx], new_icon, &tip);
                    Self::free_hicon(&mut self.periph_hicons[idx]);
                    self.periph_hicons[idx] = new_icon;
                }
            } else if self.periph_added[idx] {
                self.delete_icon(uid);
                self.periph_added[idx] = false;
                Self::free_hicon(&mut self.periph_hicons[idx]);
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

            // szTip max 128 UTF-16 code units (127 + null)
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
                // Retry ADD if Explorer recreated tray silently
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
