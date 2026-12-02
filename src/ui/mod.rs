pub mod gdiplus;
pub mod icons;
pub mod popup;
pub mod taskbar;
pub mod tray;

use std::ptr::{null, null_mut};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, VK_SHIFT,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongPtrW, HWND_TOPMOST, IDC_HAND,
    KillTimer, LoadCursorW, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, TrackPopupMenu,
    TranslateMessage, WM_CONTEXTMENU, WM_DESTROY, WM_DEVICECHANGE, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{
    APP_NAME, AppConfig, DisplayMode, is_autostart_enabled, set_autostart, to_wide,
};
use crate::devices::{
    PeripheralKind, PeripheralState, build_diagnostic_report, poll_all_peripherals,
};
use crate::ui::gdiplus::GdiPlusGuard;
use crate::ui::icons::{BarLayout, render_taskbar_bar};
use crate::ui::popup::{
    WM_POPUP_DIAGNOSE, WM_POPUP_REFRESH, create_popup_window, toggle_popup, update_popup_data,
};
use crate::ui::taskbar::{
    compute_bar_position, is_fullscreen_app_active, is_windows_taskbar_dark, query_taskbar_geometry,
};
use crate::ui::tray::{TrayManager, WM_TRAY_CALLBACK};

const MAIN_CLASS: &str = "HavaiiCavaloGayTaskbarBarClass";
const WM_APP_DATA_READY: u32 = 0x8000 + 10;

const TIMER_LAYOUT_ID: usize = 1;
const TIMER_HOTPLUG_DEBOUNCE_ID: usize = 2;

const CMD_REFRESH: u32 = 1001;
const CMD_OPEN_POPUP: u32 = 1002;
const CMD_MODE_BAR: u32 = 1010;
const CMD_MODE_TRAY: u32 = 1011;
const CMD_MODE_BOTH: u32 = 1012;
const CMD_TOGGLE_DISCONNECTED: u32 = 1020;
const CMD_OFFSET_LEFT: u32 = 1021;
const CMD_OFFSET_RIGHT: u32 = 1022;
const CMD_OFFSET_RESET: u32 = 1023;
const CMD_TOGGLE_AUTOSTART: u32 = 1030;
const CMD_DIAGNOSE: u32 = 1040;
const CMD_OPEN_FOLDER: u32 = 1041;
const CMD_EXIT: u32 = 1099;

struct SharedPollResult {
    states: Mutex<[PeripheralState; 4]>,
    cfg: Mutex<AppConfig>,
}

struct AppState {
    hwnd: HWND,
    popup_hwnd: HWND,
    tray: TrayManager,
    cfg: AppConfig,
    states: [PeripheralState; 4],
    shared: Arc<SharedPollResult>,
    poll_tx: Sender<()>,
    dark_theme: bool,
    bar_layout: Option<BarLayout>,
    hover_idx: Option<usize>,
    tracking_mouse: bool,
    dragging: bool,
    drag_start_cursor_x: i32,
    drag_start_offset_x: i32,
    taskbar_created_msg: u32,
    last_pos: Option<(i32, i32, i32, i32)>,
    bar_visible: bool,
}

pub fn run_app(mut cfg: AppConfig) {
    let _gdip = GdiPlusGuard::start();

    // Sync auto-start on startup: if config says auto_start=true, make sure HKCU\...\Run points to current exe
    if cfg.auto_start {
        let _ = set_autostart(true);
    } else if is_autostart_enabled() {
        cfg.auto_start = true;
        let _ = cfg.save();
    }

    let initial_states = [
        PeripheralState::disconnected(PeripheralKind::Mouse, "Attack Shark R5 Ultra"),
        PeripheralState::disconnected(PeripheralKind::Keyboard, "Redragon Azure K652GG-RGB-PRO"),
        PeripheralState::disconnected(PeripheralKind::Headset, "Redragon H510-PRO (Zeus Pro)"),
        PeripheralState::disconnected(PeripheralKind::Controller, "Flydigi Direwolf 4"),
    ];

    let dark_theme = is_windows_taskbar_dark();

    unsafe {
        let hinst = GetModuleHandleW(null());
        let cls = to_wide(MAIN_CLASS);
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(main_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_HAND),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            cls.as_ptr(),
            to_wide(APP_NAME).as_ptr(),
            WS_POPUP,
            0,
            0,
            240,
            40,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            return;
        }

        let popup_hwnd = create_popup_window(hwnd, initial_states.clone(), dark_theme);
        let taskbar_created_msg = RegisterWindowMessageW(to_wide("TaskbarCreated").as_ptr());

        let shared = Arc::new(SharedPollResult {
            states: Mutex::new(initial_states.clone()),
            cfg: Mutex::new(cfg.clone()),
        });

        let (poll_tx, poll_rx) = mpsc::channel::<()>();
        spawn_polling_thread(hwnd as isize, Arc::clone(&shared), poll_rx);

        let tray = TrayManager::new(hwnd);

        let state = Box::new(AppState {
            hwnd,
            popup_hwnd,
            tray,
            cfg,
            states: initial_states,
            shared,
            poll_tx,
            dark_theme,
            bar_layout: None,
            hover_idx: None,
            tracking_mouse: false,
            dragging: false,
            drag_start_cursor_x: 0,
            drag_start_offset_x: 0,
            taskbar_created_msg,
            last_pos: None,
            bar_visible: false,
        });

        let state_ptr = Box::into_raw(state);
        SetWindowLongPtrW(hwnd, -21 /* GWLP_USERDATA */, state_ptr as isize);

        // Initial render & tray creation
        (*state_ptr).redraw_all(true);
        // Trigger immediate background poll right away
        let _ = (*state_ptr).poll_tx.send(());

        // Layout & fullscreen watcher timer (500ms)
        SetTimer(hwnd, TIMER_LAYOUT_ID, 500, None);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Clean up heap-allocated AppState on exit
        SetWindowLongPtrW(hwnd, -21, 0);
        drop(Box::from_raw(state_ptr));
    }
}

fn spawn_polling_thread(
    hwnd_raw: isize,
    shared: Arc<SharedPollResult>,
    rx: mpsc::Receiver<()>,
) {
    thread::spawn(move || {
        let mut last_poll = Instant::now() - Duration::from_secs(3600);
        let mut prev_states: Option<[PeripheralState; 4]> = None;

        loop {
            let interval = {
                let c = shared.cfg.lock().unwrap();
                Duration::from_secs(c.poll_interval_secs.max(3))
            };

            let wait_for = interval.saturating_sub(last_poll.elapsed());
            match rx.recv_timeout(wait_for) {
                Ok(()) => {
                    // Drain coalesced wakeups
                    while rx.try_recv().is_ok() {}
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }

            let cfg_snap = { shared.cfg.lock().unwrap().clone() };
            let next_states = poll_all_peripherals(&cfg_snap, prev_states.as_ref());
            last_poll = Instant::now();
            prev_states = Some(next_states.clone());

            {
                let mut guard = shared.states.lock().unwrap();
                *guard = next_states;
            }

            unsafe {
                PostMessageW(hwnd_raw as HWND, WM_APP_DATA_READY, 0, 0);
            }
        }
    });
}

impl AppState {
    fn sync_shared_config(&self) {
        if let Ok(mut guard) = self.shared.cfg.lock() {
            *guard = self.cfg.clone();
        }
    }

    fn redraw_all(&mut self, force_tray: bool) {
        let geom = query_taskbar_geometry();
        let dpi = geom.map(|g| g.dpi).unwrap_or(96);

        if force_tray {
            self.tray.sync(
                self.cfg.display_mode,
                self.cfg.show_disconnected,
                &self.states,
                self.dark_theme,
                dpi,
            );
        }

        let want_bar = matches!(
            self.cfg.display_mode,
            DisplayMode::TaskbarBar | DisplayMode::Both
        );
        let fullscreen = is_fullscreen_app_active();

        if !want_bar || fullscreen || geom.as_ref().map(|g| !g.is_visible).unwrap_or(true) {
            if self.bar_visible {
                unsafe { ShowWindow(self.hwnd, SW_HIDE) };
                self.bar_visible = false;
            }
            return;
        }

        let geom = geom.unwrap();
        let tb_h = (geom.taskbar_rect.bottom - geom.taskbar_rect.top).max(32);
        let bar_h = (tb_h - 6).max(28);

        if let Some((surf, layout)) = render_taskbar_bar(
            &self.states,
            self.cfg.show_disconnected,
            self.dark_theme,
            geom.dpi,
            bar_h,
            self.hover_idx,
        ) {
            let (x, y) = compute_bar_position(
                &geom,
                layout.width,
                layout.height,
                self.cfg.taskbar_offset_x,
            );
            surf.present_layered(self.hwnd, x, y);
            unsafe {
                if !self.bar_visible {
                    ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    self.bar_visible = true;
                }
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            self.last_pos = Some((x, y, layout.width, layout.height));
            self.bar_layout = Some(layout);
        }
    }

    fn refresh_position_and_zorder(&mut self) {
        let new_dark = is_windows_taskbar_dark();
        if new_dark != self.dark_theme {
            self.dark_theme = new_dark;
            update_popup_data(self.popup_hwnd, &self.states, self.dark_theme);
            self.redraw_all(true);
            return;
        }

        let want_bar = matches!(
            self.cfg.display_mode,
            DisplayMode::TaskbarBar | DisplayMode::Both
        );
        if !want_bar {
            if self.bar_visible {
                unsafe { ShowWindow(self.hwnd, SW_HIDE) };
                self.bar_visible = false;
            }
            return;
        }

        let fullscreen = is_fullscreen_app_active();
        let geom = query_taskbar_geometry();
        if fullscreen || geom.as_ref().map(|g| !g.is_visible).unwrap_or(true) {
            if self.bar_visible {
                unsafe { ShowWindow(self.hwnd, SW_HIDE) };
                self.bar_visible = false;
            }
            return;
        }

        let geom = geom.unwrap();
        let (w, h) = match &self.bar_layout {
            Some(l) => (l.width, l.height),
            None => {
                self.redraw_all(false);
                return;
            }
        };
        let (x, y) = compute_bar_position(&geom, w, h, self.cfg.taskbar_offset_x);
        if self.last_pos != Some((x, y, w, h)) || !self.bar_visible {
            self.redraw_all(false);
        } else {
            // Keep cleanly above Shell_TrayWnd without stealing focus
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    fn show_context_menu(&mut self) {
        unsafe {
            let hmenu = CreatePopupMenu();
            if hmenu.is_null() {
                return;
            }

            let add = |id: u32, text: &str, checked: bool| {
                let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
                AppendMenuW(hmenu, flags, id as usize, to_wide(text).as_ptr());
            };
            let sep = || {
                AppendMenuW(hmenu, MF_SEPARATOR, 0, null());
            };

            add(CMD_OPEN_POPUP, "Ver painel de bateria", false);
            add(CMD_REFRESH, "Atualizar agora", false);
            sep();
            add(
                CMD_MODE_BAR,
                "Exibição: Barra na Taskbar (ao lado do relógio)",
                self.cfg.display_mode == DisplayMode::TaskbarBar,
            );
            add(
                CMD_MODE_TRAY,
                "Exibição: 4 Ícones na Bandeja (System Tray)",
                self.cfg.display_mode == DisplayMode::TrayIcons,
            );
            add(
                CMD_MODE_BOTH,
                "Exibição: Barra + 4 Ícones na Bandeja",
                self.cfg.display_mode == DisplayMode::Both,
            );
            sep();
            add(
                CMD_TOGGLE_DISCONNECTED,
                "Mostrar periféricos desconectados",
                self.cfg.show_disconnected,
            );
            add(CMD_OFFSET_LEFT, "Mover barra para esquerda (ou Shift+Arrastar)", false);
            add(CMD_OFFSET_RIGHT, "Mover barra para direita", false);
            if self.cfg.taskbar_offset_x != 0 {
                add(CMD_OFFSET_RESET, "Centralizar / resetar posição da barra", false);
            }
            sep();
            let auto_on = is_autostart_enabled();
            add(CMD_TOGGLE_AUTOSTART, "Iniciar junto com o Windows", auto_on);
            add(CMD_DIAGNOSE, "Abrir diagnóstico dos periféricos", false);
            add(CMD_OPEN_FOLDER, "Abrir pasta do programa", false);
            sep();
            add(CMD_EXIT, "Sair", false);

            let mut pt: POINT = std::mem::zeroed();
            GetCursorPos(&mut pt);
            SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(
                hmenu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | 0x0100, /* TPM_RETURNCMD */
                pt.x,
                pt.y,
                0,
                self.hwnd,
                null(),
            ) as u32;
            DestroyMenu(hmenu);

            self.handle_menu_command(cmd);
        }
    }

    fn handle_menu_command(&mut self, cmd: u32) {
        match cmd {
            CMD_OPEN_POPUP => {
                toggle_popup(self.popup_hwnd, &self.states, self.dark_theme);
            }
            CMD_REFRESH => {
                let _ = self.poll_tx.send(());
            }
            CMD_MODE_BAR => {
                self.cfg.display_mode = DisplayMode::TaskbarBar;
                let _ = self.cfg.save();
                self.sync_shared_config();
                self.redraw_all(true);
            }
            CMD_MODE_TRAY => {
                self.cfg.display_mode = DisplayMode::TrayIcons;
                let _ = self.cfg.save();
                self.sync_shared_config();
                self.redraw_all(true);
            }
            CMD_MODE_BOTH => {
                self.cfg.display_mode = DisplayMode::Both;
                let _ = self.cfg.save();
                self.sync_shared_config();
                self.redraw_all(true);
            }
            CMD_TOGGLE_DISCONNECTED => {
                self.cfg.show_disconnected = !self.cfg.show_disconnected;
                let _ = self.cfg.save();
                self.sync_shared_config();
                self.redraw_all(true);
            }
            CMD_OFFSET_LEFT => {
                self.cfg.taskbar_offset_x -= 16;
                let _ = self.cfg.save();
                self.redraw_all(false);
            }
            CMD_OFFSET_RIGHT => {
                self.cfg.taskbar_offset_x += 16;
                let _ = self.cfg.save();
                self.redraw_all(false);
            }
            CMD_OFFSET_RESET => {
                self.cfg.taskbar_offset_x = 0;
                let _ = self.cfg.save();
                self.redraw_all(false);
            }
            CMD_TOGGLE_AUTOSTART => {
                let next = !is_autostart_enabled();
                if set_autostart(next).is_ok() {
                    self.cfg.auto_start = next;
                    let _ = self.cfg.save();
                }
            }
            CMD_DIAGNOSE => {
                self.open_diagnostic_notepad();
            }
            CMD_OPEN_FOLDER => {
                let dir = AppConfig::exe_dir().to_string_lossy().to_string();
                unsafe {
                    ShellExecuteW(
                        null_mut(),
                        to_wide("open").as_ptr(),
                        to_wide(&dir).as_ptr(),
                        null(),
                        null(),
                        SW_SHOW,
                    );
                }
            }
            CMD_EXIT => {
                self.tray.remove_all();
                unsafe {
                    DestroyWindow(self.popup_hwnd);
                    DestroyWindow(self.hwnd);
                }
            }
            _ => {}
        }
    }

    fn open_diagnostic_notepad(&self) {
        let report = build_diagnostic_report(&self.cfg);
        let path = AppConfig::exe_dir().join("diagnostico_bateria.txt");
        if std::fs::write(&path, report).is_ok() {
            let p = path.to_string_lossy().to_string();
            unsafe {
                ShellExecuteW(
                    null_mut(),
                    to_wide("open").as_ptr(),
                    to_wide(&p).as_ptr(),
                    null(),
                    null(),
                    SW_SHOW,
                );
            }
        }
    }
}

unsafe fn get_state<'a>(hwnd: HWND) -> Option<&'a mut AppState> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, -21 /* GWLP_USERDATA */) } as *mut AppState;
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { &mut *ptr })
    }
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(st) = unsafe { get_state(hwnd) } {
        if st.taskbar_created_msg != 0 && msg == st.taskbar_created_msg {
            let dpi = query_taskbar_geometry().map(|g| g.dpi).unwrap_or(96);
            st.tray.recreate(
                st.cfg.display_mode,
                st.cfg.show_disconnected,
                &st.states,
                st.dark_theme,
                dpi,
            );
            st.last_pos = None;
            st.redraw_all(false);
            return 0;
        }

        match msg {
            WM_APP_DATA_READY => {
                if let Ok(guard) = st.shared.states.lock() {
                    st.states = guard.clone();
                }
                update_popup_data(st.popup_hwnd, &st.states, st.dark_theme);
                st.redraw_all(true);
                return 0;
            }
            WM_POPUP_REFRESH => {
                let _ = st.poll_tx.send(());
                return 0;
            }
            WM_POPUP_DIAGNOSE => {
                st.open_diagnostic_notepad();
                return 0;
            }
            WM_TRAY_CALLBACK => {
                let event = (lparam & 0xFFFF) as u32;
                if event == WM_LBUTTONUP {
                    toggle_popup(st.popup_hwnd, &st.states, st.dark_theme);
                } else if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                    st.show_context_menu();
                }
                return 0;
            }
            WM_TIMER => {
                if wparam == TIMER_LAYOUT_ID {
                    st.refresh_position_and_zorder();
                } else if wparam == TIMER_HOTPLUG_DEBOUNCE_ID {
                    unsafe { KillTimer(hwnd, TIMER_HOTPLUG_DEBOUNCE_ID) };
                    let _ = st.poll_tx.send(());
                }
                return 0;
            }
            WM_DEVICECHANGE => {
                // Debounce device plug/unplug events (1.2s) before polling HID/PnP
                unsafe { SetTimer(hwnd, TIMER_HOTPLUG_DEBOUNCE_ID, 1200, None) };
                return 0;
            }
            WM_SETTINGCHANGE => {
                st.refresh_position_and_zorder();
                return 0;
            }
            WM_MOUSEMOVE => {
                if st.dragging {
                    let mut pt: POINT = unsafe { std::mem::zeroed() };
                    unsafe { GetCursorPos(&mut pt) };
                    st.cfg.taskbar_offset_x = st.drag_start_offset_x + (pt.x - st.drag_start_cursor_x);
                    st.redraw_all(false);
                    return 0;
                }
                if !st.tracking_mouse {
                    let mut tme = windows_sys::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<
                            windows_sys::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT,
                        >() as u32,
                        dwFlags: windows_sys::Win32::UI::Input::KeyboardAndMouse::TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        windows_sys::Win32::UI::Input::KeyboardAndMouse::TrackMouseEvent(&mut tme);
                    }
                    st.tracking_mouse = true;
                }
                let x = (lparam & 0xFFFF) as i16 as i32;
                let new_hover = st.bar_layout.as_ref().and_then(|l| {
                    l.item_rects
                        .iter()
                        .find(|&&(_, x0, x1)| x >= x0 && x <= x1)
                        .map(|&(idx, _, _)| idx)
                });
                if new_hover != st.hover_idx {
                    st.hover_idx = new_hover;
                    st.redraw_all(false);
                }
                return 0;
            }
            WM_MOUSELEAVE => {
                st.tracking_mouse = false;
                if st.hover_idx.is_some() {
                    st.hover_idx = None;
                    st.redraw_all(false);
                }
                return 0;
            }
            WM_LBUTTONDOWN => {
                let shift_down = unsafe { (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 };
                if shift_down {
                    let mut pt: POINT = unsafe { std::mem::zeroed() };
                    unsafe {
                        GetCursorPos(&mut pt);
                        SetCapture(hwnd);
                    }
                    st.dragging = true;
                    st.drag_start_cursor_x = pt.x;
                    st.drag_start_offset_x = st.cfg.taskbar_offset_x;
                }
                return 0;
            }
            WM_LBUTTONUP => {
                if st.dragging {
                    st.dragging = false;
                    unsafe { ReleaseCapture() };
                    let _ = st.cfg.save();
                } else {
                    toggle_popup(st.popup_hwnd, &st.states, st.dark_theme);
                }
                return 0;
            }
            WM_RBUTTONUP | WM_CONTEXTMENU => {
                st.show_context_menu();
                return 0;
            }
            WM_DESTROY => {
                st.tray.remove_all();
                unsafe {
                    KillTimer(hwnd, TIMER_LAYOUT_ID);
                    PostQuitMessage(0);
                }
                return 0;
            }
            _ => {}
        }
    }

    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
