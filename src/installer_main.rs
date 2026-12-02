#![windows_subsystem = "windows"]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, EndPaint, HBITMAP, HDC, InvalidateRect, PAINTSTRUCT,
    SRCCOPY, SelectObject,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    FillModeAlternate, FontStyleBold, FontStyleRegular, GdipAddPathArc, GdipClosePathFigure,
    GdipCreateBitmapFromScan0, GdipCreateFont, GdipCreateFontFamilyFromName,
    GdipCreateLineBrushFromRect, GdipCreatePath, GdipCreatePen1, GdipCreateSolidFill,
    GdipCreateStringFormat, GdipDeleteBrush, GdipDeleteFont, GdipDeleteFontFamily,
    GdipDeleteGraphics, GdipDeletePath, GdipDeletePen, GdipDeleteStringFormat, GdipDisposeImage,
    GdipDrawImageRectRectI, GdipDrawLine, GdipDrawPath, GdipDrawString, GdipFillPath,
    GdipFillRectangle, GdipGetImageGraphicsContext, GdipGetImageHeight, GdipGetImageWidth,
    GdipGraphicsClear, GdipSetInterpolationMode, GdipSetPenEndCap, GdipSetPenStartCap,
    GdipSetSmoothingMode, GdipSetStringFormatAlign, GdipSetStringFormatFlags,
    GdipSetStringFormatLineAlign, GdipSetStringFormatTrimming, GdipSetTextRenderingHint,
    GdiplusShutdown, GdiplusStartup, GdiplusStartupInput, GpBitmap, GpBrush, GpFont,
    GpFontFamily, GpGraphics, GpImage, GpLineGradient, GpPath, GpPen, GpSolidFill,
    GpStringFormat, InterpolationModeHighQualityBicubic, LineCapRound, LinearGradientModeVertical,
    RectF, SmoothingModeAntiAlias, StringAlignmentCenter, StringAlignmentNear,
    StringFormatFlagsNoWrap, StringTrimmingEllipsisPath, WrapModeTileFlipXY,
};
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    FindWindowW, GetClientRect, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, IDC_ARROW,
    IDC_HAND, IDYES, LoadCursorW, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_YESNO,
    MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassW, SM_CXSCREEN,
    SM_CYSCREEN, SW_MINIMIZE, SW_SHOW, SendMessageW, SetCursor, SetWindowLongPtrW, ShowWindow,
    TranslateMessage, WM_CLOSE, WM_DESTROY, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCLBUTTONDOWN, WM_PAINT, WM_SETCURSOR, WNDCLASSW, WS_MINIMIZEBOX, WS_POPUP, WS_VISIBLE,
};
use windows_sys::core::GUID;

const APP_NAME: &str = "Havaii Cavalo Gay Taskbar";
const APP_EXE_NAME: &str = "Havaii Cavalo Gay Taskbar.exe";
const APP_VERSION: &str = "2.0.1";
const RUN_REG_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const UNINSTALL_REG_PATH: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\HavaiiCavaloGayTaskbar";
const INSTALLER_CLASS: &str = "HCGSetupWindowClass";
const WM_INSTALL_UPDATE: u32 = 0x8000 + 51;

const LOGICAL_W: f32 = 760.0;
const LOGICAL_H: f32 = 468.0;

static CREATOR_PHOTO: &[u8] = include_bytes!("../assets/creator.jpg");
static EMBEDDED_APP_EXE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/embedded_app.exe"));

#[link(name = "shlwapi")]
unsafe extern "system" {
    fn SHCreateMemStream(pinit: *const u8, cbinit: u32) -> *mut c_void;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHCreateItemFromParsingName(
        pszpath: *const u16,
        pbc: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> i32;
}

#[link(name = "gdiplus")]
unsafe extern "system" {
    fn GdipCreateBitmapFromStream(stream: *mut c_void, bitmap: *mut *mut GpBitmap) -> i32;
}

const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E200B;
const UNIT_PIXEL: i32 = 2;
const TEXT_RENDERING_HINT_ANTI_ALIAS_GRID_FIT: i32 = 3;

#[inline]
const fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn default_install_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    base.join(APP_NAME)
}

/// Reads the previously registered InstallLocation from HKCU Uninstall registry, if present.
fn read_installed_location() -> Option<PathBuf> {
    unsafe {
        let subkey = to_wide(UNINSTALL_REG_PATH);
        let val_name = to_wide("InstallLocation");
        let mut hkey = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let mut typ = 0u32;
        let mut size = 0u32;
        let rc = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            null_mut(),
            &mut typ,
            null_mut(),
            &mut size,
        );
        if rc != 0 || typ != REG_SZ || size < 4 {
            RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let rc2 = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            null_mut(),
            &mut typ,
            buf.as_mut_ptr(),
            &mut size,
        );
        RegCloseKey(hkey);
        if rc2 != 0 {
            return None;
        }
        let u16s: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let end = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
        let s = String::from_utf16_lossy(&u16s[..end]).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(PathBuf::from(s))
        }
    }
}

fn initial_install_dir() -> PathBuf {
    if let Some(loc) = read_installed_location() {
        if loc.join(APP_EXE_NAME).exists() {
            return loc;
        }
    }
    default_install_dir()
}

fn start_menu_lnk_path() -> Option<PathBuf> {
    let appdata = PathBuf::from(std::env::var_os("APPDATA")?);
    Some(
        appdata
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join(format!("{}.lnk", APP_NAME)),
    )
}

fn desktop_lnk_path() -> Option<PathBuf> {
    let profile = PathBuf::from(std::env::var_os("USERPROFILE")?);
    Some(profile.join("Desktop").join(format!("{}.lnk", APP_NAME)))
}

fn is_installed_at(dir: &Path) -> bool {
    dir.join(APP_EXE_NAME).exists()
}

/// Normalizes a user-picked folder so loose app files are never dumped into a shared directory
/// (like `D:\Programas` or `C:\Program Files`): appends `Havaii Cavalo Gay Taskbar` unless the
/// chosen folder is already named accordingly or is completely empty.
fn normalize_picked_install_dir(picked: PathBuf) -> PathBuf {
    let already_named = picked
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.eq_ignore_ascii_case(APP_NAME))
        .unwrap_or(false);
    if already_named {
        return picked;
    }
    let is_empty_dir = picked.is_dir()
        && std::fs::read_dir(&picked)
            .map(|mut it| it.next().is_none())
            .unwrap_or(false);
    if is_empty_dir && picked.parent().is_some() {
        // Dedicated empty folder created by the user — keep as-is!
        return picked;
    }
    picked.join(APP_NAME)
}

/// Opens the modern native Windows Explorer folder picker (`IFileOpenDialog` + `FOS_PICKFOLDERS`).
fn pick_install_folder(owner: HWND, current: &Path) -> Option<PathBuf> {
    const CLSID_FILE_OPEN_DIALOG: GUID = GUID {
        data1: 0xDC1C5A9C,
        data2: 0xE88A,
        data3: 0x4DDE,
        data4: [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7],
    };
    const IID_IFILE_OPEN_DIALOG: GUID = GUID {
        data1: 0xD57C7288,
        data2: 0xD4AD,
        data3: 0x4768,
        data4: [0xBE, 0x02, 0x9D, 0x96, 0x95, 0x32, 0xD9, 0x60],
    };
    const IID_ISHELL_ITEM: GUID = GUID {
        data1: 0x43826D1E,
        data2: 0xE718,
        data3: 0x42EE,
        data4: [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE],
    };
    const FOS_PICKFOLDERS: u32 = 0x0000_0020;
    const FOS_FORCEFILESYSTEM: u32 = 0x0000_0040;
    const FOS_PATHMUSTEXIST: u32 = 0x0000_0800;
    const SIGDN_FILESYSPATH: u32 = 0x8005_8000;

    unsafe {
        let hr_init = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let need_uninit = hr_init >= 0;

        let mut dlg_ptr: *mut c_void = null_mut();
        let hr = CoCreateInstance(
            &CLSID_FILE_OPEN_DIALOG,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IFILE_OPEN_DIALOG,
            &mut dlg_ptr,
        );
        if hr < 0 || dlg_ptr.is_null() {
            if need_uninit {
                CoUninitialize();
            }
            return None;
        }

        let vtbl = *(dlg_ptr as *const *const usize);
        let release: unsafe extern "system" fn(*mut c_void) -> u32 =
            std::mem::transmute(*vtbl.add(2));
        let show: unsafe extern "system" fn(*mut c_void, HWND) -> i32 =
            std::mem::transmute(*vtbl.add(3));
        let set_options: unsafe extern "system" fn(*mut c_void, u32) -> i32 =
            std::mem::transmute(*vtbl.add(9));
        let get_options: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
            std::mem::transmute(*vtbl.add(10));
        let set_folder: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
            std::mem::transmute(*vtbl.add(12));
        let set_title: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(*vtbl.add(17));
        let get_result: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
            std::mem::transmute(*vtbl.add(20));

        let mut opts = 0u32;
        if get_options(dlg_ptr, &mut opts) >= 0 {
            set_options(
                dlg_ptr,
                opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST,
            );
        }

        let title_w = to_wide("Escolher pasta de instalação — Havaii Cavalo Gay Taskbar");
        set_title(dlg_ptr, title_w.as_ptr());

        // Start dialog at current folder (or its nearest existing parent)
        let mut seed = current.to_path_buf();
        while !seed.exists() {
            match seed.parent() {
                Some(p) => seed = p.to_path_buf(),
                None => break,
            }
        }
        if seed.exists() {
            let seed_w = to_wide(&seed.to_string_lossy());
            let mut item_ptr: *mut c_void = null_mut();
            if SHCreateItemFromParsingName(
                seed_w.as_ptr(),
                null_mut(),
                &IID_ISHELL_ITEM,
                &mut item_ptr,
            ) >= 0
                && !item_ptr.is_null()
            {
                set_folder(dlg_ptr, item_ptr);
                let item_vtbl = *(item_ptr as *const *const usize);
                let item_rel: unsafe extern "system" fn(*mut c_void) -> u32 =
                    std::mem::transmute(*item_vtbl.add(2));
                item_rel(item_ptr);
            }
        }

        let mut chosen: Option<PathBuf> = None;
        if show(dlg_ptr, owner) >= 0 {
            let mut res_item: *mut c_void = null_mut();
            if get_result(dlg_ptr, &mut res_item) >= 0 && !res_item.is_null() {
                let item_vtbl = *(res_item as *const *const usize);
                let item_rel: unsafe extern "system" fn(*mut c_void) -> u32 =
                    std::mem::transmute(*item_vtbl.add(2));
                let get_name: unsafe extern "system" fn(
                    *mut c_void,
                    u32,
                    *mut *mut u16,
                ) -> i32 = std::mem::transmute(*item_vtbl.add(5));

                let mut name_ptr: *mut u16 = null_mut();
                if get_name(res_item, SIGDN_FILESYSPATH, &mut name_ptr) >= 0 && !name_ptr.is_null()
                {
                    let mut len = 0usize;
                    while *name_ptr.add(len) != 0 {
                        len += 1;
                    }
                    let path_str = String::from_utf16_lossy(std::slice::from_raw_parts(name_ptr, len));
                    CoTaskMemFree(name_ptr as *const c_void);
                    if !path_str.trim().is_empty() {
                        chosen = Some(normalize_picked_install_dir(PathBuf::from(path_str)));
                    }
                }
                item_rel(res_item);
            }
        }

        release(dlg_ptr);
        if need_uninit {
            CoUninitialize();
        }
        chosen
    }
}

// ============================================================================
// GDI+ Surface & Embedded Creator Image Loader
// ============================================================================
struct GdiPlusGuard {
    token: usize,
}

impl GdiPlusGuard {
    fn start() -> Self {
        let mut token = 0usize;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        unsafe {
            GdiplusStartup(&mut token, &input, null_mut());
        }
        Self { token }
    }
}

impl Drop for GdiPlusGuard {
    fn drop(&mut self) {
        if self.token != 0 {
            unsafe {
                GdiplusShutdown(self.token);
            }
        }
    }
}

struct EmbeddedBitmap {
    bmp: *mut GpBitmap,
    width: u32,
    height: u32,
}

impl EmbeddedBitmap {
    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        unsafe {
            let stream = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
            if stream.is_null() {
                return None;
            }
            let mut bmp: *mut GpBitmap = null_mut();
            let status = GdipCreateBitmapFromStream(stream, &mut bmp);
            // Release IStream via IUnknown::Release (vtable index 2)
            let vtbl = *(stream as *const *const usize);
            let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(*vtbl.add(2));
            release(stream);

            if status != 0 || bmp.is_null() {
                return None;
            }
            let mut w = 0u32;
            let mut h = 0u32;
            GdipGetImageWidth(bmp as *mut GpImage, &mut w);
            GdipGetImageHeight(bmp as *mut GpImage, &mut h);
            if w == 0 || h == 0 {
                GdipDisposeImage(bmp as *mut GpImage);
                return None;
            }
            Some(Self {
                bmp,
                width: w,
                height: h,
            })
        }
    }
}

impl Drop for EmbeddedBitmap {
    fn drop(&mut self) {
        if !self.bmp.is_null() {
            unsafe {
                GdipDisposeImage(self.bmp as *mut GpImage);
            }
        }
    }
}

#[derive(Clone, Copy)]
enum HAlign {
    Left,
    Center,
}

#[derive(Clone, Copy)]
enum VAlign {
    Top,
    Center,
}

struct Surface {
    #[allow(dead_code)]
    width: i32,
    #[allow(dead_code)]
    height: i32,
    mem_dc: HDC,
    hbmp: HBITMAP,
    old_obj: *mut c_void,
    #[cfg(test)]
    bits_ptr: *const u8,
    gp_bitmap: *mut GpBitmap,
    gp_graphics: *mut GpGraphics,
}

impl Surface {
    fn new(width: i32, height: i32) -> Option<Self> {
        let w = width.max(1);
        let h = height.max(1);
        unsafe {
            let mem_dc = CreateCompatibleDC(null_mut());
            if mem_dc.is_null() {
                return None;
            }
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            let mut bits: *mut c_void = null_mut();
            let hbmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if hbmp.is_null() || bits.is_null() {
                DeleteDC(mem_dc);
                return None;
            }
            let old_obj = SelectObject(mem_dc, hbmp as *mut c_void);
            let mut gp_bitmap: *mut GpBitmap = null_mut();
            if GdipCreateBitmapFromScan0(
                w,
                h,
                w * 4,
                PIXEL_FORMAT_32BPP_PARGB,
                bits as *mut u8,
                &mut gp_bitmap,
            ) != 0
                || gp_bitmap.is_null()
            {
                SelectObject(mem_dc, old_obj);
                DeleteObject(hbmp as *mut c_void);
                DeleteDC(mem_dc);
                return None;
            }
            let mut gp_graphics: *mut GpGraphics = null_mut();
            if GdipGetImageGraphicsContext(gp_bitmap as *mut GpImage, &mut gp_graphics) != 0
                || gp_graphics.is_null()
            {
                GdipDisposeImage(gp_bitmap as *mut GpImage);
                SelectObject(mem_dc, old_obj);
                DeleteObject(hbmp as *mut c_void);
                DeleteDC(mem_dc);
                return None;
            }
            GdipSetSmoothingMode(gp_graphics, SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(gp_graphics, TEXT_RENDERING_HINT_ANTI_ALIAS_GRID_FIT);
            GdipSetInterpolationMode(gp_graphics, InterpolationModeHighQualityBicubic);

            Some(Self {
                width: w,
                height: h,
                mem_dc,
                hbmp,
                old_obj,
                #[cfg(test)]
                bits_ptr: bits as *const u8,
                gp_bitmap,
                gp_graphics,
            })
        }
    }

    fn clear(&self, color: u32) {
        unsafe {
            GdipGraphicsClear(self.gp_graphics, color);
        }
    }

    fn fill_gradient_v(&self, x: f32, y: f32, w: f32, h: f32, top_color: u32, bottom_color: u32) {
        if w <= 0.5 || h <= 0.5 {
            return;
        }
        unsafe {
            let rect = RectF {
                X: x,
                Y: y,
                Width: w,
                Height: h,
            };
            let mut brush: *mut GpLineGradient = null_mut();
            if GdipCreateLineBrushFromRect(
                &rect,
                top_color,
                bottom_color,
                LinearGradientModeVertical,
                WrapModeTileFlipXY,
                &mut brush,
            ) == 0
                && !brush.is_null()
            {
                GdipFillRectangle(self.gp_graphics, brush as *mut GpBrush, x, y, w, h);
                GdipDeleteBrush(brush as *mut GpBrush);
            }
        }
    }

    /// Draws an image fitting cleanly inside `(dx, dy, dw, dh)` without cropping (aspect-preserving contain).
    fn draw_image_contain(&self, img: &EmbeddedBitmap, dx: i32, dy: i32, dw: i32, dh: i32) {
        let sw = img.width as f32;
        let sh = img.height as f32;
        let scale = (dw as f32 / sw.max(1.0)).min(dh as f32 / sh.max(1.0));
        let tw = (sw * scale).round() as i32;
        let th = (sh * scale).round() as i32;
        let ox = dx + (dw - tw) / 2;
        let oy = dy + (dh - th) / 2;

        unsafe {
            GdipDrawImageRectRectI(
                self.gp_graphics,
                img.bmp as *mut GpImage,
                ox,
                oy,
                tw,
                th,
                0,
                0,
                img.width as i32,
                img.height as i32,
                UNIT_PIXEL,
                null(),
                0,
                null_mut(),
            );
        }
    }

    fn build_rounded_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> *mut GpPath {
        unsafe {
            let mut path: *mut GpPath = null_mut();
            if GdipCreatePath(FillModeAlternate, &mut path) != 0 || path.is_null() {
                return null_mut();
            }
            let r = radius.min(w * 0.5).min(h * 0.5).max(0.5);
            let d = r * 2.0;
            GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
            path
        }
    }

    fn fill_rounded_rect(&self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        if w <= 0.5 || h <= 0.5 {
            return;
        }
        unsafe {
            let path = Self::build_rounded_path(x, y, w, h, r);
            if path.is_null() {
                return;
            }
            let mut brush: *mut GpSolidFill = null_mut();
            if GdipCreateSolidFill(color, &mut brush) == 0 && !brush.is_null() {
                GdipFillPath(self.gp_graphics, brush as *mut GpBrush, path);
                GdipDeleteBrush(brush as *mut GpBrush);
            }
            GdipDeletePath(path);
        }
    }

    fn stroke_rounded_rect(&self, x: f32, y: f32, w: f32, h: f32, r: f32, stroke: f32, color: u32) {
        if w <= 0.5 || h <= 0.5 {
            return;
        }
        unsafe {
            let path = Self::build_rounded_path(x, y, w, h, r);
            if path.is_null() {
                return;
            }
            let mut pen: *mut GpPen = null_mut();
            if GdipCreatePen1(color, stroke, UNIT_PIXEL, &mut pen) == 0 && !pen.is_null() {
                GdipDrawPath(self.gp_graphics, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }

    fn draw_line(&self, x1: f32, y1: f32, x2: f32, y2: f32, stroke: f32, color: u32) {
        unsafe {
            let mut pen: *mut GpPen = null_mut();
            if GdipCreatePen1(color, stroke, UNIT_PIXEL, &mut pen) == 0 && !pen.is_null() {
                GdipSetPenStartCap(pen, LineCapRound);
                GdipSetPenEndCap(pen, LineCapRound);
                GdipDrawLine(self.gp_graphics, pen, x1, y1, x2, y2);
                GdipDeletePen(pen);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &self,
        text: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        font_name: &str,
        size_px: f32,
        bold: bool,
        color: u32,
        h_align: HAlign,
        v_align: VAlign,
    ) {
        let wide_text: Vec<u16> = text.encode_utf16().collect();
        let wide_font = to_wide(font_name);
        unsafe {
            let mut family: *mut GpFontFamily = null_mut();
            if GdipCreateFontFamilyFromName(wide_font.as_ptr(), null_mut(), &mut family) != 0
                || family.is_null()
            {
                let fb = to_wide("Segoe UI");
                if GdipCreateFontFamilyFromName(fb.as_ptr(), null_mut(), &mut family) != 0
                    || family.is_null()
                {
                    return;
                }
            }
            let mut font: *mut GpFont = null_mut();
            let style = if bold { FontStyleBold } else { FontStyleRegular };
            if GdipCreateFont(family, size_px, style, UNIT_PIXEL, &mut font) != 0 || font.is_null() {
                GdipDeleteFontFamily(family);
                return;
            }
            let mut fmt: *mut GpStringFormat = null_mut();
            GdipCreateStringFormat(0, 0, &mut fmt);
            if !fmt.is_null() {
                let ha = match h_align {
                    HAlign::Left => StringAlignmentNear,
                    HAlign::Center => StringAlignmentCenter,
                };
                let va = match v_align {
                    VAlign::Top => StringAlignmentNear,
                    VAlign::Center => StringAlignmentCenter,
                };
                GdipSetStringFormatAlign(fmt, ha);
                GdipSetStringFormatLineAlign(fmt, va);
            }
            let mut brush: *mut GpSolidFill = null_mut();
            if GdipCreateSolidFill(color, &mut brush) == 0 && !brush.is_null() {
                let rect = RectF {
                    X: x,
                    Y: y,
                    Width: w,
                    Height: h,
                };
                GdipDrawString(
                    self.gp_graphics,
                    wide_text.as_ptr(),
                    wide_text.len() as i32,
                    font,
                    &rect,
                    fmt,
                    brush as *mut GpBrush,
                );
                GdipDeleteBrush(brush as *mut GpBrush);
            }
            if !fmt.is_null() {
                GdipDeleteStringFormat(fmt);
            }
            GdipDeleteFont(font);
            GdipDeleteFontFamily(family);
        }
    }

    /// Draws a single-line filesystem path using GDI+ middle-ellipsis trimming (`C:\...\App`).
    #[allow(clippy::too_many_arguments)]
    fn draw_path_text(
        &self,
        text: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        font_name: &str,
        size_px: f32,
        color: u32,
    ) {
        let wide_text: Vec<u16> = text.encode_utf16().collect();
        let wide_font = to_wide(font_name);
        unsafe {
            let mut family: *mut GpFontFamily = null_mut();
            if GdipCreateFontFamilyFromName(wide_font.as_ptr(), null_mut(), &mut family) != 0
                || family.is_null()
            {
                return;
            }
            let mut font: *mut GpFont = null_mut();
            if GdipCreateFont(family, size_px, FontStyleRegular, UNIT_PIXEL, &mut font) != 0
                || font.is_null()
            {
                GdipDeleteFontFamily(family);
                return;
            }
            let mut fmt: *mut GpStringFormat = null_mut();
            GdipCreateStringFormat(0, 0, &mut fmt);
            if !fmt.is_null() {
                GdipSetStringFormatAlign(fmt, StringAlignmentNear);
                GdipSetStringFormatLineAlign(fmt, StringAlignmentCenter);
                GdipSetStringFormatFlags(fmt, StringFormatFlagsNoWrap);
                GdipSetStringFormatTrimming(fmt, StringTrimmingEllipsisPath);
            }
            let mut brush: *mut GpSolidFill = null_mut();
            if GdipCreateSolidFill(color, &mut brush) == 0 && !brush.is_null() {
                let rect = RectF {
                    X: x,
                    Y: y,
                    Width: w,
                    Height: h,
                };
                GdipDrawString(
                    self.gp_graphics,
                    wide_text.as_ptr(),
                    wide_text.len() as i32,
                    font,
                    &rect,
                    fmt,
                    brush as *mut GpBrush,
                );
                GdipDeleteBrush(brush as *mut GpBrush);
            }
            if !fmt.is_null() {
                GdipDeleteStringFormat(fmt);
            }
            GdipDeleteFont(font);
            GdipDeleteFontFamily(family);
        }
    }

    #[cfg(test)]
    fn save_bmp(&self, path: &Path) {
        use std::io::Write;
        let w = self.width as usize;
        let h = self.height as usize;
        let pixels = unsafe { std::slice::from_raw_parts(self.bits_ptr, w * h * 4) };
        let row_bytes = (w * 3 + 3) & !3;
        let img_size = row_bytes * h;
        let file_size = 54 + img_size;
        let mut out = Vec::with_capacity(file_size);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(file_size as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(w as i32).to_le_bytes());
        out.extend_from_slice(&(h as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(img_size as u32).to_le_bytes());
        out.extend_from_slice(&2835i32.to_le_bytes());
        out.extend_from_slice(&2835i32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        for y in (0..h).rev() {
            let mut row = vec![0u8; row_bytes];
            for x in 0..w {
                let i = (y * w + x) * 4;
                row[x * 3] = pixels[i];
                row[x * 3 + 1] = pixels[i + 1];
                row[x * 3 + 2] = pixels[i + 2];
            }
            out.extend_from_slice(&row);
        }
        if let Some(p) = path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let mut f = std::fs::File::create(path).unwrap();
        f.write_all(&out).unwrap();
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            if !self.gp_graphics.is_null() {
                GdipDeleteGraphics(self.gp_graphics);
            }
            if !self.gp_bitmap.is_null() {
                GdipDisposeImage(self.gp_bitmap as *mut GpImage);
            }
            if !self.mem_dc.is_null() {
                SelectObject(self.mem_dc, self.old_obj);
                DeleteObject(self.hbmp as *mut c_void);
                DeleteDC(self.mem_dc);
            }
        }
    }
}

// ============================================================================
// Pure Win32 COM IShellLinkW Shortcut Creation + Registry & Install Engine
// ============================================================================
fn create_shortcut(
    lnk_path: &Path,
    target_exe: &Path,
    work_dir: &Path,
    description: &str,
) -> Result<(), String> {
    const CLSID_SHELL_LINK: GUID = GUID {
        data1: 0x00021401,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_ISHELL_LINK_W: GUID = GUID {
        data1: 0x000214F9,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IPERSIST_FILE: GUID = GUID {
        data1: 0x0000010B,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    if let Some(parent) = lnk_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    unsafe {
        let hr_init = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let need_uninit = hr_init >= 0;

        let mut sl_ptr: *mut c_void = null_mut();
        let hr = CoCreateInstance(
            &CLSID_SHELL_LINK,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELL_LINK_W,
            &mut sl_ptr,
        );
        if hr < 0 || sl_ptr.is_null() {
            if need_uninit {
                CoUninitialize();
            }
            return Err(format!("CoCreateInstance IShellLinkW falhou (0x{:08X})", hr));
        }

        let sl_vtbl = *(sl_ptr as *const *const usize);
        let qi: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 =
            std::mem::transmute(*sl_vtbl.add(0));
        let sl_release: unsafe extern "system" fn(*mut c_void) -> u32 =
            std::mem::transmute(*sl_vtbl.add(2));
        let set_desc: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(*sl_vtbl.add(7));
        let set_workdir: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(*sl_vtbl.add(9));
        let set_icon: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32 =
            std::mem::transmute(*sl_vtbl.add(17));
        let set_path: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(*sl_vtbl.add(20));

        let target_w = to_wide(&target_exe.to_string_lossy());
        let workdir_w = to_wide(&work_dir.to_string_lossy());
        let desc_w = to_wide(description);
        let lnk_w = to_wide(&lnk_path.to_string_lossy());

        set_path(sl_ptr, target_w.as_ptr());
        set_workdir(sl_ptr, workdir_w.as_ptr());
        set_desc(sl_ptr, desc_w.as_ptr());
        set_icon(sl_ptr, target_w.as_ptr(), 0);

        let mut pf_ptr: *mut c_void = null_mut();
        let hr_qi = qi(sl_ptr, &IID_IPERSIST_FILE, &mut pf_ptr);
        let result = if hr_qi >= 0 && !pf_ptr.is_null() {
            let pf_vtbl = *(pf_ptr as *const *const usize);
            let pf_release: unsafe extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(*pf_vtbl.add(2));
            let pf_save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32 =
                std::mem::transmute(*pf_vtbl.add(6));
            let hr_save = pf_save(pf_ptr, lnk_w.as_ptr(), 1);
            pf_release(pf_ptr);
            if hr_save >= 0 {
                Ok(())
            } else {
                Err(format!("IPersistFile::Save falhou (0x{:08X})", hr_save))
            }
        } else {
            Err(format!("QueryInterface IPersistFile falhou (0x{:08X})", hr_qi))
        };

        sl_release(sl_ptr);
        if need_uninit {
            CoUninitialize();
        }
        result
    }
}

fn reg_set_sz(hkey: windows_sys::Win32::System::Registry::HKEY, name: &str, value: &str) {
    let n = to_wide(name);
    let v = to_wide(value);
    unsafe {
        RegSetValueExW(
            hkey,
            n.as_ptr(),
            0,
            REG_SZ,
            v.as_ptr() as *const u8,
            (v.len() * 2) as u32,
        );
    }
}

fn reg_set_dword(hkey: windows_sys::Win32::System::Registry::HKEY, name: &str, value: u32) {
    let n = to_wide(name);
    unsafe {
        RegSetValueExW(
            hkey,
            n.as_ptr(),
            0,
            REG_DWORD,
            &value as *const u32 as *const u8,
            4,
        );
    }
}

fn configure_autostart_registry(exe_path: &Path, enable: bool) -> Result<(), String> {
    unsafe {
        let subkey = to_wide(RUN_REG_PATH);
        let val_name = to_wide(APP_NAME);
        let mut hkey = null_mut();
        let rc = RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_WRITE | KEY_READ, &mut hkey);
        if rc != 0 {
            return Err(format!("Falha ao abrir Registro Run (código {})", rc));
        }
        let res = if enable {
            let quoted = format!("\"{}\"", exe_path.to_string_lossy());
            let w = to_wide(&quoted);
            RegSetValueExW(
                hkey,
                val_name.as_ptr(),
                0,
                REG_SZ,
                w.as_ptr() as *const u8,
                (w.len() * 2) as u32,
            )
        } else {
            let del = RegDeleteValueW(hkey, val_name.as_ptr());
            if del == 2 { 0 } else { del }
        };
        RegCloseKey(hkey);
        if res == 0 {
            Ok(())
        } else {
            Err(format!("Falha ao gravar inicialização (código {})", res))
        }
    }
}

fn register_uninstall_entry(install_dir: &Path, app_exe: &Path, uninst_exe: &Path) {
    unsafe {
        let subkey = to_wide(UNINSTALL_REG_PATH);
        let mut hkey = null_mut();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            null(),
            0,
            KEY_WRITE,
            null(),
            &mut hkey,
            null_mut(),
        ) == 0
        {
            reg_set_sz(hkey, "DisplayName", APP_NAME);
            reg_set_sz(hkey, "DisplayVersion", APP_VERSION);
            reg_set_sz(hkey, "Publisher", "Havaii Cavalo Gay");
            reg_set_sz(hkey, "InstallLocation", &install_dir.to_string_lossy());
            reg_set_sz(hkey, "DisplayIcon", &format!("{},0", app_exe.to_string_lossy()));
            reg_set_sz(
                hkey,
                "UninstallString",
                &format!("\"{}\" --uninstall", uninst_exe.to_string_lossy()),
            );
            reg_set_sz(
                hkey,
                "URLInfoAbout",
                "https://github.com/Hicaro-fac/havaii-cavalo-gay-taskbar",
            );
            let kb = ((EMBEDDED_APP_EXE.len() + 600_000) / 1024) as u32;
            reg_set_dword(hkey, "EstimatedSize", kb);
            reg_set_dword(hkey, "NoModify", 1);
            reg_set_dword(hkey, "NoRepair", 1);
            RegCloseKey(hkey);
        }
    }
}

fn stop_running_app() {
    unsafe {
        let cls = to_wide("HavaiiCavaloGayTaskbarBarClass");
        let hwnd = FindWindowW(cls.as_ptr(), null());
        if !hwnd.is_null() {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
            thread::sleep(Duration::from_millis(350));
        }
    }
    // Safety fallback if the window didn't close cleanly
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/IM", APP_EXE_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    thread::sleep(Duration::from_millis(250));
}

#[derive(Clone)]
struct InstallOptions {
    install_dir: PathBuf,
    autostart: bool,
    start_menu: bool,
    desktop: bool,
    launch_after: bool,
}

enum ProgressMsg {
    Step(f32, String),
    Done(String),
    Error(String),
}

fn run_install_worker(opts: InstallOptions, hwnd_raw: isize, tx: mpsc::Sender<ProgressMsg>) {
    let notify = |msg: ProgressMsg| {
        let _ = tx.send(msg);
        unsafe {
            PostMessageW(hwnd_raw as HWND, WM_INSTALL_UPDATE, 0, 0);
        }
    };

    if EMBEDDED_APP_EXE.len() < 10_000 {
        notify(ProgressMsg::Error(
            "Binário principal não embutido neste build.".into(),
        ));
        return;
    }

    notify(ProgressMsg::Step(0.15, "Encerrando instâncias anteriores...".into()));
    stop_running_app();

    let install_dir = opts.install_dir.clone();
    if let Err(e) = std::fs::create_dir_all(&install_dir) {
        notify(ProgressMsg::Error(format!("Erro ao criar pasta: {}", e)));
        return;
    }

    notify(ProgressMsg::Step(0.40, "Copiando Havaii Cavalo Gay Taskbar.exe...".into()));
    let app_exe = install_dir.join(APP_EXE_NAME);
    if let Err(e) = std::fs::write(&app_exe, EMBEDDED_APP_EXE) {
        notify(ProgressMsg::Error(format!("Erro ao gravar executável: {}", e)));
        return;
    }

    // Copy self as Uninstall.exe inside install folder
    let uninst_exe = install_dir.join("Uninstall.exe");
    if let Ok(cur_exe) = std::env::current_exe() {
        if cur_exe != uninst_exe {
            let _ = std::fs::copy(&cur_exe, &uninst_exe);
        }
    }

    notify(ProgressMsg::Step(0.62, "Configurando inicialização com o Windows...".into()));
    if let Err(e) = configure_autostart_registry(&app_exe, opts.autostart) {
        notify(ProgressMsg::Error(e));
        return;
    }

    // Sync config.json auto_start flag so app matches installer choice
    let cfg_path = install_dir.join("config.json");
    let mut cfg_val = std::fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    if let Some(obj) = cfg_val.as_object_mut() {
        obj.insert("auto_start".into(), serde_json::Value::Bool(opts.autostart));
    }
    if let Ok(pretty) = serde_json::to_string_pretty(&cfg_val) {
        let _ = std::fs::write(&cfg_path, pretty);
    }

    notify(ProgressMsg::Step(0.80, "Criando atalhos e registrando no Windows...".into()));
    if opts.start_menu {
        if let Some(lnk) = start_menu_lnk_path() {
            let _ = create_shortcut(
                &lnk,
                &app_exe,
                &install_dir,
                "Monitor Universal de Bateria na Barra de Tarefas",
            );
        }
    }
    if opts.desktop {
        if let Some(lnk) = desktop_lnk_path() {
            let _ = create_shortcut(
                &lnk,
                &app_exe,
                &install_dir,
                "Monitor Universal de Bateria na Barra de Tarefas",
            );
        }
    }
    register_uninstall_entry(&install_dir, &app_exe, &uninst_exe);

    if opts.launch_after {
        notify(ProgressMsg::Step(0.95, "Iniciando Havaii Cavalo Gay Taskbar...".into()));
        let exe_w = to_wide(&app_exe.to_string_lossy());
        let dir_w = to_wide(&install_dir.to_string_lossy());
        unsafe {
            ShellExecuteW(
                null_mut(),
                to_wide("open").as_ptr(),
                exe_w.as_ptr(),
                null(),
                dir_w.as_ptr(),
                SW_SHOW,
            );
        }
    }

    thread::sleep(Duration::from_millis(200));
    notify(ProgressMsg::Done(
        "Instalação concluída com sucesso!".into(),
    ));
}

fn perform_uninstall(target_dir: Option<&Path>) -> Result<(), String> {
    stop_running_app();
    let install_dir = target_dir
        .map(Path::to_path_buf)
        .or_else(read_installed_location)
        .unwrap_or_else(default_install_dir);
    let _ = configure_autostart_registry(&install_dir.join(APP_EXE_NAME), false);

    unsafe {
        let subkey = to_wide(UNINSTALL_REG_PATH);
        RegDeleteTreeW(HKEY_CURRENT_USER, subkey.as_ptr());
    }

    if let Some(lnk) = start_menu_lnk_path() {
        let _ = std::fs::remove_file(lnk);
    }
    if let Some(lnk) = desktop_lnk_path() {
        let _ = std::fs::remove_file(lnk);
    }

    // Remove only our own files so a user-chosen shared folder can never lose unrelated files
    let _ = std::fs::remove_file(install_dir.join(APP_EXE_NAME));
    let _ = std::fs::remove_file(install_dir.join("config.json"));
    let _ = std::fs::remove_file(install_dir.join("diagnostico_bateria.txt"));

    let cur = std::env::current_exe().ok();
    let uninst_path = install_dir.join("Uninstall.exe");
    let inside_install = cur
        .as_ref()
        .map(|p| p.starts_with(&install_dir))
        .unwrap_or(false);
    if inside_install {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        // Delete Uninstall.exe and remove folder ONLY if empty (rmdir without /s is 100% safe!)
        let cmd = format!(
            "ping 127.0.0.1 -n 3 > nul & del /f /q \"{}\" > nul 2>&1 & rmdir \"{}\" > nul 2>&1",
            uninst_path.to_string_lossy(),
            install_dir.to_string_lossy()
        );
        let _ = std::process::Command::new("cmd.exe")
            .args(["/C", &cmd])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    } else {
        let _ = std::fs::remove_file(&uninst_path);
        // Only removes the directory if it is now completely empty
        let _ = std::fs::remove_dir(&install_dir);
    }

    Ok(())
}

// ============================================================================
// Installer UI State & Rendering (Creator Photo Layout)
// ============================================================================
#[derive(PartialEq, Eq, Clone, Copy)]
enum Phase {
    Ready,
    Installing,
    Done,
    Uninstalled,
    Error,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum HitZone {
    None,
    CloseBtn,
    MinBtn,
    BrowseBtn,
    ChkAutostart,
    ChkStartMenu,
    ChkDesktop,
    ChkLaunch,
    PrimaryBtn,
    SecondaryBtn,
}

struct InstallerState {
    photo: Option<EmbeddedBitmap>,
    dpi: u32,
    already_installed: bool,
    opts: InstallOptions,
    phase: Phase,
    progress: f32,
    status_text: String,
    hover: HitZone,
    rx: Option<Receiver<ProgressMsg>>,
    // Computed hit rects
    rc_close: RECT,
    rc_min: RECT,
    rc_path_box: RECT,
    rc_browse: RECT,
    rc_chk_auto: RECT,
    rc_chk_start: RECT,
    rc_chk_desk: RECT,
    rc_chk_launch: RECT,
    rc_primary: RECT,
    rc_secondary: RECT,
    drag_max_y: i32,
    hero_right_x: i32,
}

impl InstallerState {
    fn new(photo: Option<EmbeddedBitmap>, dpi: u32) -> Self {
        let dir = initial_install_dir();
        let installed = is_installed_at(&dir);
        Self {
            photo,
            dpi,
            already_installed: installed,
            opts: InstallOptions {
                install_dir: dir,
                autostart: true,
                start_menu: true,
                desktop: true,
                launch_after: true,
            },
            phase: Phase::Ready,
            progress: 0.0,
            status_text: if installed {
                "Versão anterior detectada — pronto para atualizar ou remover.".into()
            } else {
                "Pronto para instalar e configurar a inicialização automática.".into()
            },
            hover: HitZone::None,
            rx: None,
            rc_close: unsafe { std::mem::zeroed() },
            rc_min: unsafe { std::mem::zeroed() },
            rc_path_box: unsafe { std::mem::zeroed() },
            rc_browse: unsafe { std::mem::zeroed() },
            rc_chk_auto: unsafe { std::mem::zeroed() },
            rc_chk_start: unsafe { std::mem::zeroed() },
            rc_chk_desk: unsafe { std::mem::zeroed() },
            rc_chk_launch: unsafe { std::mem::zeroed() },
            rc_primary: unsafe { std::mem::zeroed() },
            rc_secondary: unsafe { std::mem::zeroed() },
            drag_max_y: 44,
            hero_right_x: 312,
        }
    }

    fn hit_test(&self, x: i32, y: i32) -> HitZone {
        let inside = |r: &RECT| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
        if inside(&self.rc_close) {
            return HitZone::CloseBtn;
        }
        if inside(&self.rc_min) {
            return HitZone::MinBtn;
        }
        if self.phase == Phase::Ready || self.phase == Phase::Error {
            if inside(&self.rc_browse) || inside(&self.rc_path_box) {
                return HitZone::BrowseBtn;
            }
            if inside(&self.rc_chk_auto) {
                return HitZone::ChkAutostart;
            }
            if inside(&self.rc_chk_start) {
                return HitZone::ChkStartMenu;
            }
            if inside(&self.rc_chk_desk) {
                return HitZone::ChkDesktop;
            }
            if inside(&self.rc_chk_launch) {
                return HitZone::ChkLaunch;
            }
        }
        if self.phase != Phase::Installing && inside(&self.rc_primary) {
            return HitZone::PrimaryBtn;
        }
        if self.already_installed
            && (self.phase == Phase::Ready || self.phase == Phase::Error)
            && inside(&self.rc_secondary)
        {
            return HitZone::SecondaryBtn;
        }
        HitZone::None
    }
}

fn to_rect(x: f32, y: f32, w: f32, h: f32) -> RECT {
    RECT {
        left: x.round() as i32,
        top: y.round() as i32,
        right: (x + w).round() as i32,
        bottom: (y + h).round() as i32,
    }
}

fn render_installer(st: &mut InstallerState, w: i32, h: i32) -> Option<Surface> {
    let s = (st.dpi as f32 / 96.0).max(1.0);
    let surf = Surface::new(w, h)?;

    // Palette harmonized with the Play 4 All emblem (matte obsidian charcoal + burnt orange + warm sand)
    let bg_hero = argb(255, 16, 17, 19);
    let bg_panel = argb(255, 20, 22, 27);
    let card_bg = argb(255, 28, 31, 39);
    let card_border = argb(255, 48, 53, 66);
    let accent_orange = argb(255, 232, 108, 28);
    let accent_orange_hover = argb(255, 249, 128, 46);
    let accent_gold = argb(255, 242, 191, 114);
    let accent_green = argb(255, 52, 211, 153);
    let text_primary = argb(255, 248, 247, 244);
    let text_secondary = argb(255, 166, 171, 182);
    let text_muted = argb(255, 125, 132, 146);

    surf.clear(bg_panel);

    // ========================================================================
    // LEFT HERO COLUMN: Full Emblem Artwork (zero crop) + Branding Below
    // ========================================================================
    let hero_w = (312.0 * s).round() as i32;
    st.hero_right_x = hero_w;

    // Matching matte charcoal backdrop for the hero column
    surf.fill_gradient_v(0.0, 0.0, hero_w as f32, h as f32, bg_hero, argb(255, 13, 14, 17));

    if let Some(ref photo) = st.photo {
        // Fit full 1:1 crest cleanly across the top of the hero column so nothing is cut off
        surf.draw_image_contain(photo, 0, 0, hero_w, hero_w);
    }

    // Soft feather blend along the bottom of the square artwork into the branding area
    let feather_h = 34.0 * s;
    surf.fill_gradient_v(
        0.0,
        hero_w as f32 - feather_h,
        hero_w as f32,
        feather_h + 2.0 * s,
        argb(0, 15, 16, 19),
        argb(255, 15, 16, 19),
    );

    // Glowing burnt-orange-to-gold divider stripe between artwork and setup panel
    surf.fill_gradient_v(
        hero_w as f32 - 2.0 * s,
        0.0,
        2.0 * s,
        h as f32,
        argb(230, 232, 108, 28),
        argb(145, 242, 191, 114),
    );

    // Bottom hero branding (completely below the crest — zero overlap!)
    let hp = 18.0 * s;
    let badge_y = h as f32 - 146.0 * s;
    surf.fill_rounded_rect(hp, badge_y, 170.0 * s, 21.0 * s, 10.5 * s, argb(220, 28, 24, 20));
    surf.stroke_rounded_rect(
        hp,
        badge_y,
        170.0 * s,
        21.0 * s,
        10.5 * s,
        1.0 * s,
        argb(210, 232, 108, 28),
    );
    surf.draw_text(
        "EDIÇÃO OFICIAL • v2.0.1",
        hp,
        badge_y,
        170.0 * s,
        21.0 * s,
        "Segoe UI",
        8.8 * s,
        true,
        argb(255, 253, 212, 168),
        HAlign::Center,
        VAlign::Center,
    );

    let htw = hero_w as f32 - hp * 2.0;
    surf.draw_text(
        "Havaii Cavalo Gay",
        hp,
        h as f32 - 118.0 * s,
        htw,
        28.0 * s,
        "Segoe UI",
        20.5 * s,
        true,
        text_primary,
        HAlign::Left,
        VAlign::Center,
    );
    surf.draw_text(
        "Taskbar",
        hp,
        h as f32 - 90.0 * s,
        htw,
        26.0 * s,
        "Segoe UI",
        20.5 * s,
        true,
        accent_orange_hover,
        HAlign::Left,
        VAlign::Center,
    );
    surf.draw_text(
        "Monitor Universal de Bateria\n+500 periféricos • 2.4GHz • USB • BT",
        hp,
        h as f32 - 56.0 * s,
        htw,
        38.0 * s,
        "Segoe UI",
        10.2 * s,
        false,
        argb(235, 198, 202, 210),
        HAlign::Left,
        VAlign::Top,
    );

    // ========================================================================
    // RIGHT SETUP PANEL
    // ========================================================================
    let rx = hero_w as f32 + 24.0 * s;
    let rw = (w - hero_w) as f32 - 48.0 * s;
    st.drag_max_y = (42.0 * s).round() as i32;

    // Top bar label + Minimize / Close buttons
    surf.draw_text(
        "INSTALADOR OFICIAL • WINDOWS 10 / 11",
        rx,
        14.0 * s,
        rw - 72.0 * s,
        20.0 * s,
        "Segoe UI Semibold",
        9.0 * s,
        false,
        text_muted,
        HAlign::Left,
        VAlign::Center,
    );

    let btn_sz = 26.0 * s;
    let close_x = w as f32 - 14.0 * s - btn_sz;
    let min_x = close_x - btn_sz - 6.0 * s;
    let win_btn_y = 11.0 * s;

    // Minimize button
    let min_bg = if st.hover == HitZone::MinBtn {
        argb(255, 48, 53, 66)
    } else {
        argb(0, 0, 0, 0)
    };
    surf.fill_rounded_rect(min_x, win_btn_y, btn_sz, btn_sz, 6.0 * s, min_bg);
    surf.draw_line(
        min_x + 8.0 * s,
        win_btn_y + btn_sz * 0.55,
        min_x + btn_sz - 8.0 * s,
        win_btn_y + btn_sz * 0.55,
        1.6 * s,
        text_secondary,
    );
    st.rc_min = to_rect(min_x, win_btn_y, btn_sz, btn_sz);

    // Close button
    let close_bg = if st.hover == HitZone::CloseBtn {
        argb(255, 220, 38, 38)
    } else {
        argb(0, 0, 0, 0)
    };
    let close_fg = if st.hover == HitZone::CloseBtn {
        text_primary
    } else {
        text_secondary
    };
    surf.fill_rounded_rect(close_x, win_btn_y, btn_sz, btn_sz, 6.0 * s, close_bg);
    let pad_x = 8.5 * s;
    surf.draw_line(
        close_x + pad_x,
        win_btn_y + pad_x,
        close_x + btn_sz - pad_x,
        win_btn_y + btn_sz - pad_x,
        1.6 * s,
        close_fg,
    );
    surf.draw_line(
        close_x + btn_sz - pad_x,
        win_btn_y + pad_x,
        close_x + pad_x,
        win_btn_y + btn_sz - pad_x,
        1.6 * s,
        close_fg,
    );
    st.rc_close = to_rect(close_x, win_btn_y, btn_sz, btn_sz);

    // Main heading
    let heading = match st.phase {
        Phase::Done => "Tudo Pronto!",
        Phase::Uninstalled => "Desinstalado",
        _ if st.already_installed => "Atualizar ou Gerenciar",
        _ => "Instalar e Configurar",
    };
    surf.draw_text(
        heading,
        rx,
        44.0 * s,
        rw,
        30.0 * s,
        "Segoe UI",
        20.5 * s,
        true,
        text_primary,
        HAlign::Left,
        VAlign::Center,
    );

    // Compatibility highlight card
    let card_y = 82.0 * s;
    let card_h = 62.0 * s;
    surf.fill_rounded_rect(rx, card_y, rw, card_h, 9.0 * s, card_bg);
    surf.stroke_rounded_rect(rx, card_y, rw, card_h, 9.0 * s, 1.0 * s, card_border);
    surf.draw_text(
        "Compatibilidade Universal Integrada",
        rx + 12.0 * s,
        card_y + 7.0 * s,
        rw - 24.0 * s,
        17.0 * s,
        "Segoe UI Semibold",
        10.2 * s,
        false,
        accent_gold,
        HAlign::Left,
        VAlign::Center,
    );
    surf.draw_text(
        "Logitech • Razer • SteelSeries • HyperX • Corsair • ASUS ROG • Sony\nAttack Shark • Redragon • Flydigi • VXE • MCHOSE • Xbox • Bluetooth",
        rx + 12.0 * s,
        card_y + 25.0 * s,
        rw - 24.0 * s,
        32.0 * s,
        "Segoe UI",
        9.1 * s,
        false,
        text_secondary,
        HAlign::Left,
        VAlign::Top,
    );

    // Destination folder readout + "Alterar..." folder picker button
    let dir_y = 156.0 * s;
    surf.draw_text(
        "Pasta de instalação:",
        rx,
        dir_y,
        rw,
        16.0 * s,
        "Segoe UI Semibold",
        9.5 * s,
        false,
        text_secondary,
        HAlign::Left,
        VAlign::Center,
    );
    let path_box_y = dir_y + 19.0 * s;
    let path_box_h = 28.0 * s;
    let browse_w = 82.0 * s;
    let browse_gap = 8.0 * s;
    let path_box_w = rw - browse_w - browse_gap;
    let can_edit = st.phase == Phase::Ready || st.phase == Phase::Error;
    let browse_hover = can_edit && st.hover == HitZone::BrowseBtn;

    surf.fill_rounded_rect(rx, path_box_y, path_box_w, path_box_h, 6.0 * s, argb(255, 15, 17, 21));
    surf.stroke_rounded_rect(
        rx,
        path_box_y,
        path_box_w,
        path_box_h,
        6.0 * s,
        1.0 * s,
        if browse_hover { accent_orange } else { card_border },
    );
    let dir_display = st.opts.install_dir.to_string_lossy().to_string();
    surf.draw_path_text(
        &dir_display,
        rx + 9.0 * s,
        path_box_y,
        path_box_w - 18.0 * s,
        path_box_h,
        "Segoe UI",
        9.2 * s,
        if can_edit {
            argb(255, 218, 222, 230)
        } else {
            text_muted
        },
    );
    st.rc_path_box = to_rect(rx, path_box_y, path_box_w, path_box_h);

    let bx_btn = rx + path_box_w + browse_gap;
    let browse_bg = if !can_edit {
        argb(255, 22, 24, 30)
    } else if browse_hover {
        argb(255, 48, 38, 30)
    } else {
        card_bg
    };
    surf.fill_rounded_rect(bx_btn, path_box_y, browse_w, path_box_h, 6.0 * s, browse_bg);
    surf.stroke_rounded_rect(
        bx_btn,
        path_box_y,
        browse_w,
        path_box_h,
        6.0 * s,
        1.1 * s,
        if browse_hover { accent_orange } else { card_border },
    );
    surf.draw_text(
        "Alterar...",
        bx_btn,
        path_box_y,
        browse_w,
        path_box_h,
        "Segoe UI Semibold",
        9.4 * s,
        false,
        if !can_edit {
            text_muted
        } else if browse_hover {
            accent_orange_hover
        } else {
            text_primary
        },
        HAlign::Center,
        VAlign::Center,
    );
    st.rc_browse = to_rect(bx_btn, path_box_y, browse_w, path_box_h);

    // 4 Interactive Checkboxes
    let checks = [
        (
            "Iniciar automaticamente junto com o Windows",
            st.opts.autostart,
            HitZone::ChkAutostart,
        ),
        (
            "Criar atalho no Menu Iniciar",
            st.opts.start_menu,
            HitZone::ChkStartMenu,
        ),
        (
            "Criar atalho na Área de Trabalho",
            st.opts.desktop,
            HitZone::ChkDesktop,
        ),
        (
            "Abrir o programa ao concluir a instalação",
            st.opts.launch_after,
            HitZone::ChkLaunch,
        ),
    ];

    let mut cy = 216.0 * s;
    let row_h = 30.0 * s;
    let disabled_checks =
        st.phase == Phase::Installing || st.phase == Phase::Done || st.phase == Phase::Uninstalled;

    let mut chk_rects = [to_rect(0.0, 0.0, 0.0, 0.0); 4];
    for (idx, (label, checked, zone)) in checks.iter().enumerate() {
        let hovered = !disabled_checks && st.hover == *zone;
        if hovered {
            surf.fill_rounded_rect(
                rx - 6.0 * s,
                cy - 2.0 * s,
                rw + 12.0 * s,
                row_h,
                6.0 * s,
                argb(255, 34, 37, 46),
            );
        }

        let box_sz = 17.0 * s;
        let bx = rx;
        let by = cy + (row_h - box_sz) * 0.5 - 2.0 * s;

        if *checked {
            let fill = if disabled_checks {
                argb(140, 232, 108, 28)
            } else {
                accent_orange
            };
            surf.fill_rounded_rect(bx, by, box_sz, box_sz, 4.5 * s, fill);
            surf.draw_line(
                bx + 4.0 * s,
                by + 8.8 * s,
                bx + 7.2 * s,
                by + 12.0 * s,
                2.0 * s,
                text_primary,
            );
            surf.draw_line(
                bx + 7.2 * s,
                by + 12.0 * s,
                bx + 13.0 * s,
                by + 5.2 * s,
                2.0 * s,
                text_primary,
            );
        } else {
            surf.fill_rounded_rect(bx, by, box_sz, box_sz, 4.5 * s, argb(255, 15, 17, 21));
            surf.stroke_rounded_rect(
                bx,
                by,
                box_sz,
                box_sz,
                4.5 * s,
                1.4 * s,
                if hovered { accent_orange } else { card_border },
            );
        }

        surf.draw_text(
            label,
            bx + box_sz + 10.0 * s,
            cy - 2.0 * s,
            rw - box_sz - 12.0 * s,
            row_h,
            "Segoe UI",
            10.5 * s,
            false,
            if disabled_checks {
                text_muted
            } else {
                text_primary
            },
            HAlign::Left,
            VAlign::Center,
        );

        chk_rects[idx] = to_rect(rx - 6.0 * s, cy - 2.0 * s, rw + 12.0 * s, row_h);
        cy += row_h + 2.0 * s;
    }
    st.rc_chk_auto = chk_rects[0];
    st.rc_chk_start = chk_rects[1];
    st.rc_chk_desk = chk_rects[2];
    st.rc_chk_launch = chk_rects[3];

    // Status text & progress bar
    let prog_y = h as f32 - 102.0 * s;
    let status_clr = match st.phase {
        Phase::Done | Phase::Uninstalled => accent_green,
        Phase::Error => argb(255, 248, 113, 113),
        Phase::Installing => accent_gold,
        Phase::Ready => text_secondary,
    };
    surf.draw_text(
        &st.status_text,
        rx,
        prog_y,
        rw,
        18.0 * s,
        "Segoe UI Semibold",
        9.4 * s,
        false,
        status_clr,
        HAlign::Left,
        VAlign::Center,
    );

    let bar_y = prog_y + 22.0 * s;
    let bar_h = 6.0 * s;
    surf.fill_rounded_rect(rx, bar_y, rw, bar_h, bar_h * 0.5, argb(255, 34, 38, 48));
    if st.progress > 0.0 {
        let fill_w = (rw * st.progress.clamp(0.05, 1.0)).max(bar_h);
        let fill_clr = match st.phase {
            Phase::Done | Phase::Uninstalled => accent_green,
            Phase::Error => argb(255, 239, 68, 68),
            _ => accent_orange,
        };
        surf.fill_rounded_rect(rx, bar_y, fill_w, bar_h, bar_h * 0.5, fill_clr);
    }

    // Bottom CTA Action Buttons
    let cta_y = h as f32 - 56.0 * s;
    let cta_h = 38.0 * s;

    let show_secondary =
        st.already_installed && (st.phase == Phase::Ready || st.phase == Phase::Error);
    let (prim_x, prim_w) = if show_secondary {
        let sec_w = 124.0 * s;
        let gap = 10.0 * s;
        let sec_bg = if st.hover == HitZone::SecondaryBtn {
            argb(255, 58, 32, 32)
        } else {
            card_bg
        };
        surf.fill_rounded_rect(rx, cta_y, sec_w, cta_h, 8.0 * s, sec_bg);
        surf.stroke_rounded_rect(
            rx,
            cta_y,
            sec_w,
            cta_h,
            8.0 * s,
            1.2 * s,
            argb(255, 195, 72, 68),
        );
        surf.draw_text(
            "Desinstalar",
            rx,
            cta_y,
            sec_w,
            cta_h,
            "Segoe UI Semibold",
            11.0 * s,
            false,
            argb(255, 252, 165, 165),
            HAlign::Center,
            VAlign::Center,
        );
        st.rc_secondary = to_rect(rx, cta_y, sec_w, cta_h);
        (rx + sec_w + gap, rw - sec_w - gap)
    } else {
        st.rc_secondary = to_rect(0.0, 0.0, 0.0, 0.0);
        (rx, rw)
    };

    let prim_label = match st.phase {
        Phase::Ready | Phase::Error => {
            if st.already_installed {
                "Atualizar / Reinstalar"
            } else {
                "Instalar Agora"
            }
        }
        Phase::Installing => "Instalando...",
        Phase::Done => "Concluir",
        Phase::Uninstalled => "Fechar",
    };

    let prim_bg = match st.phase {
        Phase::Installing => argb(160, 232, 108, 28),
        Phase::Done | Phase::Uninstalled => {
            if st.hover == HitZone::PrimaryBtn {
                argb(255, 34, 197, 94)
            } else {
                argb(255, 22, 163, 74)
            }
        }
        _ => {
            if st.hover == HitZone::PrimaryBtn {
                accent_orange_hover
            } else {
                accent_orange
            }
        }
    };
    surf.fill_rounded_rect(prim_x, cta_y, prim_w, cta_h, 8.0 * s, prim_bg);
    surf.draw_text(
        prim_label,
        prim_x,
        cta_y,
        prim_w,
        cta_h,
        "Segoe UI",
        12.0 * s,
        true,
        text_primary,
        HAlign::Center,
        VAlign::Center,
    );
    st.rc_primary = to_rect(prim_x, cta_y, prim_w, cta_h);

    // Outer subtle border around entire borderless window
    surf.stroke_rounded_rect(
        0.5,
        0.5,
        w as f32 - 1.0,
        h as f32 - 1.0,
        8.0 * s,
        1.0,
        argb(255, 56, 62, 76),
    );

    Some(surf)
}

// ============================================================================
// Window Proc & Entrypoint
// ============================================================================
unsafe fn get_state<'a>(hwnd: HWND) -> Option<&'a mut InstallerState> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, -21) } as *mut InstallerState;
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { &mut *ptr })
    }
}

unsafe extern "system" fn installer_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_INSTALL_UPDATE => {
            if let Some(st) = unsafe { get_state(hwnd) } {
                let mut finished = false;
                if let Some(ref rx) = st.rx {
                    while let Ok(m) = rx.try_recv() {
                        match m {
                            ProgressMsg::Step(p, txt) => {
                                st.progress = p;
                                st.status_text = txt;
                            }
                            ProgressMsg::Done(txt) => {
                                st.progress = 1.0;
                                st.phase = Phase::Done;
                                st.already_installed = true;
                                st.status_text = txt;
                                finished = true;
                            }
                            ProgressMsg::Error(err) => {
                                st.progress = 0.0;
                                st.phase = Phase::Error;
                                st.status_text = err;
                                finished = true;
                            }
                        }
                    }
                }
                if finished {
                    st.rx = None;
                }
                unsafe { InvalidateRect(hwnd, null(), 0) };
            }
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            if let Some(st) = unsafe { get_state(hwnd) } {
                let next = st.hit_test(x, y);
                if next != st.hover {
                    st.hover = next;
                    unsafe { InvalidateRect(hwnd, null(), 0) };
                }
            }
            0
        }
        WM_SETCURSOR => {
            if let Some(st) = unsafe { get_state(hwnd) } {
                let cur = if st.hover != HitZone::None {
                    IDC_HAND
                } else {
                    IDC_ARROW
                };
                unsafe { SetCursor(LoadCursorW(null_mut(), cur)) };
                return 1;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            if let Some(st) = unsafe { get_state(hwnd) } {
                if st.hit_test(x, y) == HitZone::None && (y <= st.drag_max_y || x <= st.hero_right_x)
                {
                    unsafe {
                        ReleaseCapture();
                        SendMessageW(hwnd, WM_NCLBUTTONDOWN, 2 /* HTCAPTION */, 0);
                    }
                    return 0;
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            if let Some(st) = unsafe { get_state(hwnd) } {
                match st.hit_test(x, y) {
                    HitZone::CloseBtn => {
                        if st.phase != Phase::Installing {
                            unsafe { DestroyWindow(hwnd) };
                        }
                    }
                    HitZone::MinBtn => {
                        unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
                    }
                    HitZone::BrowseBtn => {
                        if let Some(new_dir) = pick_install_folder(hwnd, &st.opts.install_dir) {
                            st.opts.install_dir = new_dir;
                            st.already_installed = is_installed_at(&st.opts.install_dir);
                            st.status_text = if st.already_installed {
                                "Instalação existente detectada nesta pasta — pronto para atualizar.".into()
                            } else {
                                "Pasta de instalação atualizada — pronto para instalar.".into()
                            };
                            unsafe { InvalidateRect(hwnd, null(), 0) };
                        }
                    }
                    HitZone::ChkAutostart => {
                        st.opts.autostart = !st.opts.autostart;
                        unsafe { InvalidateRect(hwnd, null(), 0) };
                    }
                    HitZone::ChkStartMenu => {
                        st.opts.start_menu = !st.opts.start_menu;
                        unsafe { InvalidateRect(hwnd, null(), 0) };
                    }
                    HitZone::ChkDesktop => {
                        st.opts.desktop = !st.opts.desktop;
                        unsafe { InvalidateRect(hwnd, null(), 0) };
                    }
                    HitZone::ChkLaunch => {
                        st.opts.launch_after = !st.opts.launch_after;
                        unsafe { InvalidateRect(hwnd, null(), 0) };
                    }
                    HitZone::PrimaryBtn => match st.phase {
                        Phase::Ready | Phase::Error => {
                            st.phase = Phase::Installing;
                            st.progress = 0.08;
                            st.status_text = "Preparando instalação...".into();
                            let (tx, rx) = mpsc::channel();
                            st.rx = Some(rx);
                            let opts = st.opts.clone();
                            let hwnd_raw = hwnd as isize;
                            thread::spawn(move || run_install_worker(opts, hwnd_raw, tx));
                            unsafe { InvalidateRect(hwnd, null(), 0) };
                        }
                        Phase::Done | Phase::Uninstalled => {
                            unsafe { DestroyWindow(hwnd) };
                        }
                        Phase::Installing => {}
                    },
                    HitZone::SecondaryBtn => {
                        let ans = unsafe {
                            MessageBoxW(
                                hwnd,
                                to_wide("Deseja realmente desinstalar o Havaii Cavalo Gay Taskbar e remover a inicialização automática?").as_ptr(),
                                to_wide(APP_NAME).as_ptr(),
                                MB_YESNO | MB_ICONQUESTION,
                            )
                        };
                        if ans == IDYES {
                            match perform_uninstall(Some(&st.opts.install_dir)) {
                                Ok(()) => {
                                    st.phase = Phase::Uninstalled;
                                    st.already_installed = false;
                                    st.progress = 1.0;
                                    st.status_text =
                                        "Programa e inicialização removidos com sucesso.".into();
                                }
                                Err(e) => {
                                    st.phase = Phase::Error;
                                    st.status_text = e;
                                }
                            }
                            unsafe { InvalidateRect(hwnd, null(), 0) };
                        }
                    }
                    HitZone::None => {}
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

                if let Some(st) = get_state(hwnd) {
                    if let Some(surf) = render_installer(st, w, h) {
                        BitBlt(hdc, 0, 0, w, h, surf.mem_dc, 0, 0, SRCCOPY);
                    }
                }
                EndPaint(hwnd, &ps);
            }
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let args: Vec<String> = std::env::args().collect();

    // Direct CLI / Windows Settings uninstall mode
    if args.iter().any(|a| a == "--uninstall") {
        let silent = args.iter().any(|a| a == "--silent" || a == "/S");
        let confirmed = silent
            || unsafe {
                MessageBoxW(
                    null_mut(),
                    to_wide("Deseja desinstalar o Havaii Cavalo Gay Taskbar e remover sua inicialização automática com o Windows?").as_ptr(),
                    to_wide("Desinstalar — Havaii Cavalo Gay Taskbar").as_ptr(),
                    MB_YESNO | MB_ICONQUESTION,
                ) == IDYES
            };
        if confirmed {
            let _ = perform_uninstall(None);
            if !silent {
                unsafe {
                    MessageBoxW(
                        null_mut(),
                        to_wide("Havaii Cavalo Gay Taskbar foi desinstalado com sucesso.").as_ptr(),
                        to_wide(APP_NAME).as_ptr(),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
            }
        }
        return;
    }

    let _gdip = GdiPlusGuard::start();

    unsafe {
        let hinst = GetModuleHandleW(null());
        let cls = to_wide(INSTALLER_CLASS);
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(installer_wnd_proc),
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

        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);

        // Create temporarily to query exact monitor DPI, then resize & center crisply
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            to_wide("Instalador — Havaii Cavalo Gay Taskbar").as_ptr(),
            WS_POPUP | WS_MINIMIZEBOX | WS_VISIBLE,
            (screen_w - 740) / 2,
            (screen_h - 468) / 2,
            740,
            468,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            return;
        }

        let dpi = GetDpiForWindow(hwnd).max(96);
        let scale = dpi as f32 / 96.0;
        let win_w = (LOGICAL_W * scale).round() as i32;
        let win_h = (LOGICAL_H * scale).round() as i32;
        let win_x = ((screen_w - win_w) / 2).max(16);
        let win_y = ((screen_h - win_h) / 2).max(16);

        windows_sys::Win32::UI::WindowsAndMessaging::SetWindowPos(
            hwnd,
            null_mut(),
            win_x,
            win_y,
            win_w,
            win_h,
            0,
        );

        let corner_pref: u32 = 2; // DWMWCP_ROUND
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &corner_pref as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );

        let photo = EmbeddedBitmap::from_bytes(CREATOR_PHOTO);
        let state = Box::new(InstallerState::new(photo, dpi));
        let ptr = Box::into_raw(state);
        SetWindowLongPtrW(hwnd, -21, ptr as isize);

        ShowWindow(hwnd, SW_SHOW);
        InvalidateRect(hwnd, null(), 0);

        let mut msg: windows_sys::Win32::UI::WindowsAndMessaging::MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        SetWindowLongPtrW(hwnd, -21, 0);
        drop(Box::from_raw(ptr));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_installer_visual_preview() {
        let _gdip = GdiPlusGuard::start();
        let photo = EmbeddedBitmap::from_bytes(CREATOR_PHOTO);
        assert!(photo.is_some(), "creator.jpg must decode cleanly via GDI+");
        let dpi = 144u32; // 150% DPI for ultra-sharp inspection
        let scale = dpi as f32 / 96.0;
        let w = (LOGICAL_W * scale).round() as i32;
        let h = (LOGICAL_H * scale).round() as i32;

        let mut st = InstallerState::new(photo, dpi);
        st.already_installed = false;
        st.hover = HitZone::PrimaryBtn;
        let surf = render_installer(&mut st, w, h).expect("render installer surface");
        assert_eq!(surf.width, w);
        assert_eq!(surf.height, h);

        if let Ok(out_dir) = std::env::var("HCG_PREVIEW_DIR") {
            let bmp_path = Path::new(&out_dir).join("installer_preview.bmp");
            surf.save_bmp(&bmp_path);
        }
    }

    #[test]
    fn test_normalize_picked_install_dir() {
        let already = PathBuf::from(r"D:\Apps\Havaii Cavalo Gay Taskbar");
        assert_eq!(normalize_picked_install_dir(already.clone()), already);

        let shared = PathBuf::from(r"C:\Program Files");
        assert_eq!(
            normalize_picked_install_dir(shared),
            PathBuf::from(r"C:\Program Files\Havaii Cavalo Gay Taskbar")
        );
    }
}
