use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, GetClientRect, GetSystemMetrics,
    GetWindowLongPtrW, HWND_TOPMOST, IDC_ARROW, IsWindowVisible, LoadCursorW, PostMessageW,
    RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WA_INACTIVE, WM_ACTIVATE, WM_KEYDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{APP_NAME, to_wide};
use crate::devices::PeripheralState;
use crate::ui::gdiplus::{HAlign, Surface, VAlign, argb};
use crate::ui::icons::{draw_peripheral_icon, state_colors};
use crate::ui::taskbar::query_taskbar_geometry;

pub const WM_POPUP_REFRESH: u32 = 0x8000 + 30;
pub const WM_POPUP_DIAGNOSE: u32 = 0x8000 + 31;

const POPUP_CLASS: &str = "HCGTaskbarFlyoutClass";

pub struct PopupData {
    pub main_hwnd: HWND,
    pub states: Vec<PeripheralState>,
    pub dark_theme: bool,
    pub dpi: u32,
    pub hover_btn: Option<u8>,
    pub btn1_rect: RECT,
    pub btn2_rect: RECT,
}

fn compute_popup_size(count: usize, scale: f32) -> (i32, i32) {
    let visible = count.min(8);
    let w = (408.0 * scale).round() as i32;
    let card_h = if visible > 5 { 56.0 } else { 68.0 };
    let card_gap = 7.0;
    let body_h = if visible == 0 {
        104.0
    } else {
        visible as f32 * card_h + (visible.saturating_sub(1) as f32) * card_gap
    };
    let total_h = (44.0 + body_h + 50.0) * scale;
    (w, total_h.round() as i32)
}

pub fn create_popup_window(main_hwnd: HWND, states: Vec<PeripheralState>, dark: bool) -> HWND {
    unsafe {
        let hinst = GetModuleHandleW(null());
        let cls = to_wide(POPUP_CLASS);
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(popup_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            cls.as_ptr(),
            to_wide(APP_NAME).as_ptr(),
            WS_POPUP,
            0,
            0,
            400,
            340,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );

        let corner_pref: u32 = 2;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &corner_pref as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );

        let data = Box::new(PopupData {
            main_hwnd,
            states,
            dark_theme: dark,
            dpi: 96,
            hover_btn: None,
            btn1_rect: std::mem::zeroed(),
            btn2_rect: std::mem::zeroed(),
        });
        SetWindowLongPtrW(hwnd, -21, Box::into_raw(data) as isize);
        hwnd
    }
}

fn position_popup(popup_hwnd: HWND, count: usize) {
    unsafe {
        let geom = query_taskbar_geometry();
        let dpi = geom.map(|g| g.dpi).unwrap_or(96);
        let scale = (dpi as f32 / 96.0).max(1.0);
        let (w, h) = compute_popup_size(count, scale);

        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let margin = (12.0 * scale).round() as i32;

        let (x, y) = if let Some(g) = geom {
            let px = (g.taskbar_rect.right - w - margin).max(8);
            let py = (g.taskbar_rect.top - h - margin).max(8);
            (px, py)
        } else {
            ((screen_w - w - margin).max(8), (screen_h - h - 56).max(8))
        };

        if let Some(d) = get_popup_data(popup_hwnd) {
            d.dpi = dpi;
        }
        SetWindowPos(popup_hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
    }
}

pub fn toggle_popup(popup_hwnd: HWND, states: &[PeripheralState], dark_theme: bool) {
    unsafe {
        if IsWindowVisible(popup_hwnd) != 0 {
            ShowWindow(popup_hwnd, SW_HIDE);
            return;
        }
        update_popup_data(popup_hwnd, states, dark_theme);
        position_popup(popup_hwnd, states.len());
        ShowWindow(popup_hwnd, SW_SHOW);
        SetForegroundWindow(popup_hwnd);
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(popup_hwnd, null(), 0);
    }
}

pub fn update_popup_data(popup_hwnd: HWND, states: &[PeripheralState], dark_theme: bool) {
    unsafe {
        if let Some(d) = get_popup_data(popup_hwnd) {
            let count_changed = d.states.len() != states.len();
            d.states = states.to_vec();
            d.dark_theme = dark_theme;
            if IsWindowVisible(popup_hwnd) != 0 {
                if count_changed {
                    position_popup(popup_hwnd, states.len());
                }
                windows_sys::Win32::Graphics::Gdi::InvalidateRect(popup_hwnd, null(), 0);
            }
        }
    }
}

unsafe fn get_popup_data<'a>(hwnd: HWND) -> Option<&'a mut PopupData> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, -21) } as *mut PopupData;
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { &mut *ptr })
    }
}

fn pt_in_rect(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

unsafe extern "system" fn popup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ACTIVATE => {
            let state = (wparam & 0xFFFF) as u32;
            if state == WA_INACTIVE {
                unsafe { ShowWindow(hwnd, SW_HIDE) };
            }
            0
        }
        WM_KEYDOWN => {
            if wparam as u16 == VK_ESCAPE {
                unsafe { ShowWindow(hwnd, SW_HIDE) };
            }
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            if let Some(d) = unsafe { get_popup_data(hwnd) } {
                let next = if pt_in_rect(&d.btn1_rect, x, y) {
                    Some(1)
                } else if pt_in_rect(&d.btn2_rect, x, y) {
                    Some(2)
                } else {
                    None
                };
                if next != d.hover_btn {
                    d.hover_btn = next;
                    unsafe { windows_sys::Win32::Graphics::Gdi::InvalidateRect(hwnd, null(), 0) };
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            if let Some(d) = unsafe { get_popup_data(hwnd) } {
                if pt_in_rect(&d.btn1_rect, x, y) {
                    unsafe { PostMessageW(d.main_hwnd, WM_POPUP_REFRESH, 0, 0) };
                } else if pt_in_rect(&d.btn2_rect, x, y) {
                    unsafe {
                        ShowWindow(hwnd, SW_HIDE);
                        PostMessageW(d.main_hwnd, WM_POPUP_DIAGNOSE, 0, 0);
                    }
                }
            }
            0
        }
        WM_PAINT => {
            unsafe {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let w = (rc.right - rc.left).max(1);
                let h = (rc.bottom - rc.top).max(1);

                if let Some(d) = get_popup_data(hwnd) {
                    if let Some(surf) = render_popup_surface(d, w, h) {
                        windows_sys::Win32::Graphics::Gdi::BitBlt(
                            hdc,
                            0,
                            0,
                            w,
                            h,
                            surf.hdc_raw(),
                            0,
                            0,
                            windows_sys::Win32::Graphics::Gdi::SRCCOPY,
                        );
                    }
                }
                EndPaint(hwnd, &ps);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn render_popup_surface(d: &mut PopupData, w: i32, h: i32) -> Option<Surface> {
    let scale = (d.dpi as f32 / 96.0).max(1.0);
    let surf = Surface::new(w, h)?;
    let dark = d.dark_theme;

    let bg = if dark {
        argb(255, 28, 30, 36)
    } else {
        argb(255, 246, 248, 252)
    };
    let card_bg = if dark {
        argb(255, 38, 41, 49)
    } else {
        argb(255, 255, 255, 255)
    };
    let border = if dark {
        argb(255, 58, 63, 74)
    } else {
        argb(255, 222, 226, 234)
    };
    let title_clr = if dark {
        argb(255, 244, 246, 250)
    } else {
        argb(255, 20, 24, 31)
    };
    let sub_clr = if dark {
        argb(255, 160, 168, 182)
    } else {
        argb(255, 95, 105, 120)
    };

    surf.clear(bg);
    surf.stroke_rounded_rect(0.5, 0.5, w as f32 - 1.0, h as f32 - 1.0, 8.0 * scale, 1.0, border);

    let pad = 14.0 * scale;
    let card_w = w as f32 - pad * 2.0;

    // Header
    surf.draw_text(
        APP_NAME,
        pad,
        10.0 * scale,
        card_w - 70.0 * scale,
        24.0 * scale,
        "Segoe UI",
        13.0 * scale,
        true,
        title_clr,
        HAlign::Left,
        VAlign::Center,
    );
    surf.draw_text(
        "v2.0.1 Universal",
        pad + card_w - 92.0 * scale,
        11.0 * scale,
        92.0 * scale,
        22.0 * scale,
        "Segoe UI",
        9.0 * scale,
        false,
        sub_clr,
        HAlign::Right,
        VAlign::Center,
    );

    let mut cy = 42.0 * scale;
    let visible: Vec<&PeripheralState> = d.states.iter().take(8).collect();

    if visible.is_empty() {
        let empty_h = 98.0 * scale;
        surf.fill_rounded_rect(pad, cy, card_w, empty_h, 8.0 * scale, card_bg);
        surf.stroke_rounded_rect(pad, cy, card_w, empty_h, 8.0 * scale, 1.0, border);
        surf.draw_text(
            "Nenhum periférico sem fio detectado",
            pad + 14.0 * scale,
            cy + 16.0 * scale,
            card_w - 28.0 * scale,
            22.0 * scale,
            "Segoe UI Semibold",
            11.0 * scale,
            false,
            title_clr,
            HAlign::Center,
            VAlign::Center,
        );
        surf.draw_text(
            "Conecte seu mouse, teclado, headset ou controle via\nDongle 2.4GHz, USB ou Bluetooth e clique em Atualizar.",
            pad + 14.0 * scale,
            cy + 42.0 * scale,
            card_w - 28.0 * scale,
            40.0 * scale,
            "Segoe UI",
            9.3 * scale,
            false,
            sub_clr,
            HAlign::Center,
            VAlign::Center,
        );
    } else {
        let compact = visible.len() > 5;
        let card_h = (if compact { 56.0 } else { 68.0 }) * scale;
        let card_gap = 7.0 * scale;

        for st in visible {
            surf.fill_rounded_rect(pad, cy, card_w, card_h, 8.0 * scale, card_bg);
            surf.stroke_rounded_rect(pad, cy, card_w, card_h, 8.0 * scale, 1.0, border);

            let (icon_clr, text_clr, accent_clr) = state_colors(st, dark);

            let ico_sz = (if compact { 22.0 } else { 25.0 }) * scale;
            draw_peripheral_icon(
                &surf,
                st.kind,
                pad + 11.0 * scale,
                cy + (card_h - ico_sz) * 0.45,
                ico_sz,
                icon_clr,
            );

            let tx = pad + 44.0 * scale;
            surf.draw_text(
                &st.model_name,
                tx,
                cy + (if compact { 5.0 } else { 8.0 }) * scale,
                card_w - 118.0 * scale,
                20.0 * scale,
                "Segoe UI Semibold",
                (if compact { 10.8 } else { 11.5 }) * scale,
                false,
                title_clr,
                HAlign::Left,
                VAlign::Center,
            );

            let badge = st.badge_text();
            surf.draw_text(
                &badge,
                pad + card_w - 82.0 * scale,
                cy + (if compact { 5.0 } else { 8.0 }) * scale,
                72.0 * scale,
                22.0 * scale,
                "Segoe UI",
                (if compact { 12.0 } else { 13.0 }) * scale,
                true,
                text_clr,
                HAlign::Right,
                VAlign::Center,
            );

            surf.draw_text(
                &st.detail,
                tx,
                cy + (if compact { 23.0 } else { 29.0 }) * scale,
                card_w - 56.0 * scale,
                20.0 * scale,
                "Segoe UI",
                (if compact { 8.8 } else { 9.3 }) * scale,
                false,
                sub_clr,
                HAlign::Left,
                VAlign::Center,
            );

            let bar_x = tx;
            let bar_y = cy + card_h - (if compact { 8.5 } else { 10.5 }) * scale;
            let bar_w = card_w - 56.0 * scale;
            let bar_h = 3.8 * scale;
            let track = if dark {
                argb(255, 55, 60, 72)
            } else {
                argb(255, 226, 230, 238)
            };
            surf.fill_rounded_rect(bar_x, bar_y, bar_w, bar_h, bar_h * 0.5, track);
            if let Some(pct) = st.percentage {
                let fw = (bar_w * (pct as f32 / 100.0)).max(bar_h);
                surf.fill_rounded_rect(bar_x, bar_y, fw, bar_h, bar_h * 0.5, accent_clr);
            } else if st.connected && st.charging {
                surf.fill_rounded_rect(bar_x, bar_y, bar_w, bar_h, bar_h * 0.5, accent_clr);
            }

            cy += card_h + card_gap;
        }
    }

    // Footer action buttons
    let btn_y = h as f32 - 38.0 * scale;
    let btn_h = 26.0 * scale;
    let btn_w = (card_w - 8.0 * scale) * 0.5;

    let btn_bg = |hovered: bool| {
        if dark {
            if hovered {
                argb(255, 62, 68, 82)
            } else {
                argb(255, 48, 52, 64)
            }
        } else if hovered {
            argb(255, 224, 230, 240)
        } else {
            argb(255, 236, 240, 246)
        }
    };

    surf.fill_rounded_rect(pad, btn_y, btn_w, btn_h, 6.0 * scale, btn_bg(d.hover_btn == Some(1)));
    surf.stroke_rounded_rect(pad, btn_y, btn_w, btn_h, 6.0 * scale, 1.0, border);
    surf.draw_text(
        "Atualizar agora",
        pad,
        btn_y,
        btn_w,
        btn_h,
        "Segoe UI Semibold",
        10.5 * scale,
        false,
        title_clr,
        HAlign::Center,
        VAlign::Center,
    );
    d.btn1_rect = RECT {
        left: pad as i32,
        top: btn_y as i32,
        right: (pad + btn_w) as i32,
        bottom: (btn_y + btn_h) as i32,
    };

    let b2_x = pad + btn_w + 8.0 * scale;
    surf.fill_rounded_rect(b2_x, btn_y, btn_w, btn_h, 6.0 * scale, btn_bg(d.hover_btn == Some(2)));
    surf.stroke_rounded_rect(b2_x, btn_y, btn_w, btn_h, 6.0 * scale, 1.0, border);
    surf.draw_text(
        "Diagnóstico",
        b2_x,
        btn_y,
        btn_w,
        btn_h,
        "Segoe UI Semibold",
        10.5 * scale,
        false,
        title_clr,
        HAlign::Center,
        VAlign::Center,
    );
    d.btn2_rect = RECT {
        left: b2_x as i32,
        top: btn_y as i32,
        right: (b2_x + btn_w) as i32,
        bottom: (btn_y + btn_h) as i32,
    };

    Some(surf)
}
