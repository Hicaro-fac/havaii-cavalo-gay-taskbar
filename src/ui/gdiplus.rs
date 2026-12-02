use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, POINT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
    SelectObject,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    FillModeAlternate, FontStyleBold, FontStyleRegular, GdipAddPathArc, GdipClosePathFigure,
    GdipCreateBitmapFromScan0, GdipCreateFont, GdipCreateFontFamilyFromName, GdipCreatePath,
    GdipCreatePen1, GdipCreateSolidFill, GdipCreateStringFormat, GdipDeleteBrush, GdipDeleteFont,
    GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen,
    GdipDeleteStringFormat, GdipDisposeImage, GdipDrawArc, GdipDrawEllipse, GdipDrawLine,
    GdipDrawPath, GdipDrawString, GdipFillEllipse, GdipFillPath, GdipFillRectangle,
    GdipGetImageGraphicsContext, GdipGraphicsClear, GdipMeasureString, GdipSetPenEndCap,
    GdipSetPenStartCap, GdipSetSmoothingMode, GdipSetStringFormatAlign,
    GdipSetStringFormatLineAlign, GdipSetTextRenderingHint, GdiplusShutdown, GdiplusStartup,
    GdiplusStartupInput, GpBitmap, GpBrush, GpFont, GpFontFamily, GpGraphics, GpImage, GpPath,
    GpPen, GpSolidFill, GpStringFormat, LineCapRound, RectF, SmoothingModeAntiAlias,
    StringAlignmentCenter, StringAlignmentFar, StringAlignmentNear,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, HICON, ICONINFO, ULW_ALPHA, UpdateLayeredWindow,
};

use crate::config::to_wide;

const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E200B;
const UNIT_PIXEL: i32 = 2;
const TEXT_RENDERING_HINT_ANTI_ALIAS_GRID_FIT: i32 = 3;

#[inline]
pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

#[derive(Clone, Copy)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub enum VAlign {
    Top,
    Center,
    Bottom,
}

pub struct GdiPlusGuard {
    token: usize,
}

impl GdiPlusGuard {
    pub fn start() -> Self {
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

/// Top-down 32bpp premultiplied ARGB DIBSection backed by a GDI+ Graphics context.
/// Works cleanly for both `UpdateLayeredWindow` and `CreateIconIndirect`.
pub struct Surface {
    pub width: i32,
    pub height: i32,
    mem_dc: HDC,
    hbmp: HBITMAP,
    old_obj: *mut c_void,
    #[cfg(test)]
    bits_ptr: *const u8,
    gp_bitmap: *mut GpBitmap,
    gp_graphics: *mut GpGraphics,
}

impl Surface {
    pub fn new(width: i32, height: i32) -> Option<Self> {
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
                biHeight: -h, // top-down DIB so GDI+ scan0 stride is positive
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

            let stride = w * 4;
            let mut gp_bitmap: *mut GpBitmap = null_mut();
            let st1 = GdipCreateBitmapFromScan0(
                w,
                h,
                stride,
                PIXEL_FORMAT_32BPP_PARGB,
                bits as *mut u8,
                &mut gp_bitmap,
            );
            if st1 != 0 || gp_bitmap.is_null() {
                SelectObject(mem_dc, old_obj);
                DeleteObject(hbmp as *mut c_void);
                DeleteDC(mem_dc);
                return None;
            }

            let mut gp_graphics: *mut GpGraphics = null_mut();
            let st2 = GdipGetImageGraphicsContext(gp_bitmap as *mut GpImage, &mut gp_graphics);
            if st2 != 0 || gp_graphics.is_null() {
                GdipDisposeImage(gp_bitmap as *mut GpImage);
                SelectObject(mem_dc, old_obj);
                DeleteObject(hbmp as *mut c_void);
                DeleteDC(mem_dc);
                return None;
            }

            GdipSetSmoothingMode(gp_graphics, SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(gp_graphics, TEXT_RENDERING_HINT_ANTI_ALIAS_GRID_FIT);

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

    pub fn hdc_raw(&self) -> HDC {
        self.mem_dc
    }

    #[cfg(test)]
    pub fn composite_to_bmp(&self, path: &std::path::Path, bg_rgb: (u8, u8, u8)) {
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
                // pixels are premultiplied BGRA
                let pb = pixels[i] as u16;
                let pg = pixels[i + 1] as u16;
                let pr = pixels[i + 2] as u16;
                let a = pixels[i + 3] as u16;
                let inv = 255 - a;
                row[x * 3] = (pb + (bg_rgb.2 as u16 * inv) / 255).min(255) as u8;
                row[x * 3 + 1] = (pg + (bg_rgb.1 as u16 * inv) / 255).min(255) as u8;
                row[x * 3 + 2] = (pr + (bg_rgb.0 as u16 * inv) / 255).min(255) as u8;
            }
            out.extend_from_slice(&row);
        }
        if let Some(p) = path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let mut f = std::fs::File::create(path).unwrap();
        f.write_all(&out).unwrap();
    }

    pub fn clear(&self, color: u32) {
        unsafe {
            GdipGraphicsClear(self.gp_graphics, color);
        }
    }

    #[allow(dead_code)]
    pub fn fill_rect(&self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        unsafe {
            let mut brush: *mut GpSolidFill = null_mut();
            if GdipCreateSolidFill(color, &mut brush) == 0 && !brush.is_null() {
                GdipFillRectangle(self.gp_graphics, brush as *mut GpBrush, x, y, w, h);
                GdipDeleteBrush(brush as *mut GpBrush);
            }
        }
    }

    pub fn fill_ellipse(&self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        unsafe {
            let mut brush: *mut GpSolidFill = null_mut();
            if GdipCreateSolidFill(color, &mut brush) == 0 && !brush.is_null() {
                GdipFillEllipse(self.gp_graphics, brush as *mut GpBrush, x, y, w, h);
                GdipDeleteBrush(brush as *mut GpBrush);
            }
        }
    }

    #[allow(dead_code)]
    pub fn stroke_ellipse(&self, x: f32, y: f32, w: f32, h: f32, stroke: f32, color: u32) {
        unsafe {
            let mut pen: *mut GpPen = null_mut();
            if GdipCreatePen1(color, stroke, UNIT_PIXEL, &mut pen) == 0 && !pen.is_null() {
                GdipDrawEllipse(self.gp_graphics, pen, x, y, w, h);
                GdipDeletePen(pen);
            }
        }
    }

    pub fn draw_line(&self, x1: f32, y1: f32, x2: f32, y2: f32, stroke: f32, color: u32) {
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

    pub fn draw_arc(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        start_deg: f32,
        sweep_deg: f32,
        stroke: f32,
        color: u32,
    ) {
        unsafe {
            let mut pen: *mut GpPen = null_mut();
            if GdipCreatePen1(color, stroke, UNIT_PIXEL, &mut pen) == 0 && !pen.is_null() {
                GdipSetPenStartCap(pen, LineCapRound);
                GdipSetPenEndCap(pen, LineCapRound);
                GdipDrawArc(self.gp_graphics, pen, x, y, w, h, start_deg, sweep_deg);
                GdipDeletePen(pen);
            }
        }
    }

    fn build_rounded_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> *mut GpPath {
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

    pub fn fill_rounded_rect(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32) {
        if w <= 0.5 || h <= 0.5 {
            return;
        }
        unsafe {
            let path = Self::build_rounded_rect_path(x, y, w, h, radius);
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

    pub fn stroke_rounded_rect(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        stroke: f32,
        color: u32,
    ) {
        if w <= 0.5 || h <= 0.5 {
            return;
        }
        unsafe {
            let path = Self::build_rounded_rect_path(x, y, w, h, radius);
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

    pub fn draw_text(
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
                let fallback = to_wide("Segoe UI");
                if GdipCreateFontFamilyFromName(fallback.as_ptr(), null_mut(), &mut family) != 0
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
                    HAlign::Right => StringAlignmentFar,
                };
                let va = match v_align {
                    VAlign::Top => StringAlignmentNear,
                    VAlign::Center => StringAlignmentCenter,
                    VAlign::Bottom => StringAlignmentFar,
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

    pub fn measure_text_width(&self, text: &str, font_name: &str, size_px: f32, bold: bool) -> f32 {
        let wide_text: Vec<u16> = text.encode_utf16().collect();
        let wide_font = to_wide(font_name);
        unsafe {
            let mut family: *mut GpFontFamily = null_mut();
            if GdipCreateFontFamilyFromName(wide_font.as_ptr(), null_mut(), &mut family) != 0
                || family.is_null()
            {
                return text.len() as f32 * size_px * 0.6;
            }
            let mut font: *mut GpFont = null_mut();
            let style = if bold { FontStyleBold } else { FontStyleRegular };
            if GdipCreateFont(family, size_px, style, UNIT_PIXEL, &mut font) != 0 || font.is_null() {
                GdipDeleteFontFamily(family);
                return text.len() as f32 * size_px * 0.6;
            }
            let layout = RectF {
                X: 0.0,
                Y: 0.0,
                Width: 1000.0,
                Height: 100.0,
            };
            let mut bounds = RectF {
                X: 0.0,
                Y: 0.0,
                Width: 0.0,
                Height: 0.0,
            };
            GdipMeasureString(
                self.gp_graphics,
                wide_text.as_ptr(),
                wide_text.len() as i32,
                font,
                &layout,
                null(),
                &mut bounds,
                null_mut(),
                null_mut(),
            );
            GdipDeleteFont(font);
            GdipDeleteFontFamily(family);
            bounds.Width
        }
    }

    /// Presents this transparent premultiplied ARGB surface onto a WS_EX_LAYERED window.
    pub fn present_layered(&self, hwnd: HWND, x: i32, y: i32) {
        unsafe {
            let dst = POINT { x, y };
            let src = POINT { x: 0, y: 0 };
            let size = SIZE {
                cx: self.width,
                cy: self.height,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                hwnd,
                null_mut(),
                &dst,
                &size,
                self.mem_dc,
                &src,
                0,
                &blend,
                ULW_ALPHA,
            );
        }
    }

    /// Converts this 32bpp RGBA surface into a Win32 HICON (caller owns and must DestroyIcon).
    pub fn to_hicon(&self) -> HICON {
        unsafe {
            let mask_dc = CreateCompatibleDC(null_mut());
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: self.width,
                biHeight: -self.height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            let mut mask_bits: *mut c_void = null_mut();
            let hmask = CreateDIBSection(mask_dc, &bmi, DIB_RGB_COLORS, &mut mask_bits, null_mut(), 0);
            let ii = ICONINFO {
                fIcon: 1,
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: hmask,
                hbmColor: self.hbmp,
            };
            let hicon = CreateIconIndirect(&ii);
            if !hmask.is_null() {
                DeleteObject(hmask as *mut c_void);
            }
            if !mask_dc.is_null() {
                DeleteDC(mask_dc);
            }
            hicon
        }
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
