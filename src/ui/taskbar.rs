use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::{
    QUNS_ACCEPTS_NOTIFICATIONS, QUNS_APP, SHQueryUserNotificationState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetSystemMetrics, GetWindowRect, IsWindowVisible, SM_CXSCREEN,
    SM_CYSCREEN,
};

use crate::config::to_wide;

#[derive(Clone, Copy)]
pub struct TaskbarGeometry {
    pub taskbar_rect: RECT,
    pub notify_rect: RECT,
    pub dpi: u32,
    pub is_visible: bool,
}

pub fn query_taskbar_geometry() -> Option<TaskbarGeometry> {
    unsafe {
        let tray_cls = to_wide("Shell_TrayWnd");
        let taskbar_hwnd = FindWindowW(tray_cls.as_ptr(), null());
        if taskbar_hwnd.is_null() {
            return None;
        }

        let mut taskbar_rect: RECT = std::mem::zeroed();
        if GetWindowRect(taskbar_hwnd, &mut taskbar_rect) == 0 {
            return None;
        }

        let notify_cls = to_wide("TrayNotifyWnd");
        let notify_hwnd = FindWindowExW(taskbar_hwnd, null_mut(), notify_cls.as_ptr(), null());
        let mut notify_rect: RECT = std::mem::zeroed();
        let has_notify = !notify_hwnd.is_null() && GetWindowRect(notify_hwnd, &mut notify_rect) != 0;
        if !has_notify {
            // Fallback: anchor near right edge of taskbar
            notify_rect = RECT {
                left: taskbar_rect.right - 160,
                top: taskbar_rect.top,
                right: taskbar_rect.right,
                bottom: taskbar_rect.bottom,
            };
        }

        let dpi = GetDpiForWindow(taskbar_hwnd);
        let dpi = if dpi == 0 { 96 } else { dpi };

        // Check if taskbar is actually on-screen (not auto-hidden off bottom edge)
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let tb_h = taskbar_rect.bottom - taskbar_rect.top;
        let is_visible = IsWindowVisible(taskbar_hwnd) != 0
            && tb_h >= 24
            && taskbar_rect.top < screen_h - 6;

        Some(TaskbarGeometry {
            taskbar_rect,
            notify_rect,
            dpi,
            is_visible,
        })
    }
}

/// Computes the ideal `(x, y)` coordinates for our compact bar right next to `TrayNotifyWnd`.
pub fn compute_bar_position(
    geom: &TaskbarGeometry,
    bar_w: i32,
    bar_h: i32,
    offset_x: i32,
) -> (i32, i32) {
    let scale = (geom.dpi as f32 / 96.0).max(1.0);
    let margin = (6.0 * scale).round() as i32;
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(geom.taskbar_rect.right);

    let anchor_right = if geom.notify_rect.left > geom.taskbar_rect.left + 80 {
        geom.notify_rect.left
    } else {
        geom.taskbar_rect.right - (180.0 * scale) as i32
    };

    let mut x = anchor_right - bar_w - margin + offset_x;
    x = x.clamp(geom.taskbar_rect.left + 4, (screen_w - bar_w - 4).max(4));

    let tb_h = (geom.taskbar_rect.bottom - geom.taskbar_rect.top).max(bar_h);
    let y = geom.taskbar_rect.top + (tb_h - bar_h) / 2;
    (x, y)
}

/// Returns true if a game or fullscreen video is active, so we hide the taskbar overlay cleanly.
pub fn is_fullscreen_app_active() -> bool {
    unsafe {
        let mut state = 0i32;
        if SHQueryUserNotificationState(&mut state) == 0 {
            return state != QUNS_ACCEPTS_NOTIFICATIONS && state != QUNS_APP;
        }
    }
    false
}

/// Reads Windows 10/11 taskbar theme (true = Dark Mode, false = Light Mode).
pub fn is_windows_taskbar_dark() -> bool {
    unsafe {
        let subkey = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let val_name = to_wide("SystemUsesLightTheme");
        let mut hkey = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return true;
        }
        let mut data = 0u32;
        let mut typ = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let rc = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            null_mut(),
            &mut typ,
            &mut data as *mut u32 as *mut u8,
            &mut size,
        );
        RegCloseKey(hkey);
        if rc == 0 {
            data == 0
        } else {
            true
        }
    }
}
