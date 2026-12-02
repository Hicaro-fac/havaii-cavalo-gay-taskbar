#![windows_subsystem = "windows"]

mod config;
mod devices;
mod ui;

use std::ptr::null;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

use config::{AppConfig, to_wide};

fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let args: Vec<String> = std::env::args().collect();

    // CLI diagnostic mode: writes report to diagnostico_bateria.txt (and prints if attached to console)
    if args.iter().any(|a| a == "--diagnose" || a == "-d") {
        let cfg = AppConfig::load_or_create();
        let report = devices::build_diagnostic_report(&cfg);
        let out_path = AppConfig::exe_dir().join("diagnostico_bateria.txt");
        let _ = std::fs::write(&out_path, &report);
        return;
    }

    // CLI flag to register or remove Windows auto-start directly
    if args.iter().any(|a| a == "--enable-autostart") {
        let mut cfg = AppConfig::load_or_create();
        if config::set_autostart(true).is_ok() {
            cfg.auto_start = true;
            let _ = cfg.save();
        }
        return;
    }
    if args.iter().any(|a| a == "--disable-autostart") {
        let mut cfg = AppConfig::load_or_create();
        if config::set_autostart(false).is_ok() {
            cfg.auto_start = false;
            let _ = cfg.save();
        }
        return;
    }

    // Prevent duplicate instances
    let mutex_name = to_wide("Local\\HavaiiCavaloGayTaskbar_SingleInstance_v1");
    let mutex = unsafe { CreateMutexW(null(), 1, mutex_name.as_ptr()) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        if !mutex.is_null() {
            unsafe { CloseHandle(mutex) };
        }
        return;
    }

    let cfg = AppConfig::load_or_create();
    ui::run_app(cfg);

    if !mutex.is_null() {
        unsafe { CloseHandle(mutex) };
    }
}
