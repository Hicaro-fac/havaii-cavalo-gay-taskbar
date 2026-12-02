use windows_sys::Win32::UI::WindowsAndMessaging::HICON;

use crate::devices::{ConnectionMode, PeripheralKind, PeripheralState};
use crate::ui::gdiplus::{HAlign, Surface, VAlign, argb};

/// Returns (icon_color, text_color, accent_bar_color) tailored to theme & battery state.
pub fn state_colors(state: &PeripheralState, dark_theme: bool) -> (u32, u32, u32) {
    if !state.connected {
        let dim = if dark_theme {
            argb(115, 210, 215, 224)
        } else {
            argb(120, 45, 50, 60)
        };
        return (dim, dim, argb(0, 0, 0, 0));
    }

    if state.charging {
        let c = if dark_theme {
            argb(255, 76, 194, 255)
        } else {
            argb(255, 0, 112, 204)
        };
        let txt = if dark_theme {
            argb(255, 224, 245, 255)
        } else {
            argb(255, 0, 92, 175)
        };
        return (c, txt, c);
    }

    if let Some(pct) = state.percentage {
        if pct <= 15 {
            let red = if dark_theme {
                argb(255, 255, 102, 102)
            } else {
                argb(255, 215, 38, 56)
            };
            return (red, red, red);
        }
        if pct <= 30 {
            let amber = if dark_theme {
                argb(255, 252, 211, 77)
            } else {
                argb(255, 194, 120, 3)
            };
            return (amber, amber, amber);
        }
        let icon = if dark_theme {
            argb(255, 240, 244, 250)
        } else {
            argb(255, 28, 32, 40)
        };
        let green = if dark_theme {
            argb(255, 74, 222, 128)
        } else {
            argb(255, 22, 163, 74)
        };
        return (icon, icon, green);
    }

    // Connected without numeric telemetry (e.g. 2.4G dongle on K652 / H510-PRO)
    match state.connection {
        ConnectionMode::Usb => {
            let c = if dark_theme {
                argb(255, 76, 194, 255)
            } else {
                argb(255, 0, 112, 204)
            };
            (c, c, c)
        }
        _ => {
            let icon = if dark_theme {
                argb(215, 200, 212, 228)
            } else {
                argb(215, 55, 65, 81)
            };
            let accent = if dark_theme {
                argb(140, 148, 163, 184)
            } else {
                argb(150, 100, 116, 139)
            };
            (icon, icon, accent)
        }
    }
}

/// Draws crisp vector icon for each peripheral category inside `(x, y, s, s)`.
pub fn draw_peripheral_icon(
    surf: &Surface,
    kind: PeripheralKind,
    x: f32,
    y: f32,
    s: f32,
    color: u32,
) {
    let sw = (s * 0.105).max(1.3);
    match kind {
        PeripheralKind::Mouse => {
            let mx = x + s * 0.21;
            let mw = s * 0.58;
            let my = y + s * 0.08;
            let mh = s * 0.84;
            surf.stroke_rounded_rect(mx, my, mw, mh, mw * 0.48, sw, color);
            let cx = x + s * 0.50;
            surf.draw_line(
                mx + sw * 0.6,
                my + mh * 0.40,
                mx + mw - sw * 0.6,
                my + mh * 0.40,
                sw * 0.78,
                color,
            );
            surf.draw_line(cx, my + sw * 0.5, cx, my + mh * 0.40, sw * 0.78, color);
            let wr = (s * 0.075).max(1.1);
            surf.fill_rounded_rect(cx - wr, my + mh * 0.15, wr * 2.0, mh * 0.18, wr, color);
        }
        PeripheralKind::Keyboard => {
            let kx = x + s * 0.04;
            let kw = s * 0.92;
            let ky = y + s * 0.22;
            let kh = s * 0.58;
            surf.stroke_rounded_rect(kx, ky, kw, kh, s * 0.12, sw, color);
            let key_w = s * 0.11;
            let key_h = s * 0.095;
            let row1_y = ky + kh * 0.22;
            let row2_y = ky + kh * 0.45;
            for i in 0..4 {
                let gx = kx + kw * (0.14 + i as f32 * 0.205);
                surf.fill_rounded_rect(gx, row1_y, key_w, key_h, 0.8, color);
                surf.fill_rounded_rect(gx, row2_y, key_w, key_h, 0.8, color);
            }
            surf.fill_rounded_rect(
                kx + kw * 0.24,
                ky + kh * 0.70,
                kw * 0.52,
                key_h * 0.95,
                0.8,
                color,
            );
        }
        PeripheralKind::Headset => {
            let ax = x + s * 0.15;
            let ay = y + s * 0.12;
            let aw = s * 0.70;
            let ah = s * 0.66;
            surf.draw_arc(ax, ay, aw, ah, 185.0, 170.0, sw * 1.05, color);
            let ew = s * 0.18;
            let eh = s * 0.34;
            let ey = y + s * 0.44;
            surf.fill_rounded_rect(x + s * 0.08, ey, ew, eh, ew * 0.45, color);
            surf.fill_rounded_rect(x + s * 0.74, ey, ew, eh, ew * 0.45, color);
            surf.draw_arc(
                x + s * 0.18,
                y + s * 0.56,
                s * 0.38,
                s * 0.34,
                90.0,
                90.0,
                sw * 0.85,
                color,
            );
            let mic_r = (s * 0.065).max(1.0);
            surf.fill_ellipse(x + s * 0.36, y + s * 0.84, mic_r * 2.0, mic_r * 1.7, color);
        }
        PeripheralKind::Controller => {
            let gx = x + s * 0.06;
            let gy = y + s * 0.22;
            let gw = s * 0.88;
            let gh = s * 0.56;
            surf.stroke_rounded_rect(gx, gy, gw, gh, gh * 0.44, sw, color);
            let dcx = gx + gw * 0.27;
            let dcy = gy + gh * 0.50;
            let arm = s * 0.10;
            surf.draw_line(dcx - arm, dcy, dcx + arm, dcy, sw * 0.9, color);
            surf.draw_line(dcx, dcy - arm, dcx, dcy + arm, sw * 0.9, color);
            let br = (s * 0.065).max(1.1);
            let bx = gx + gw * 0.72;
            surf.fill_ellipse(bx - br * 2.1, dcy - br * 0.2, br * 1.8, br * 1.8, color);
            surf.fill_ellipse(bx + br * 0.4, dcy - br * 1.9, br * 1.8, br * 1.8, color);
        }
    }
}

/// Measures and renders the horizontal taskbar widget for any number of dynamic peripherals.
pub struct BarLayout {
    pub width: i32,
    pub height: i32,
    pub item_rects: Vec<(usize, i32, i32)>,
}

pub fn render_taskbar_bar(
    states: &[PeripheralState],
    show_disconnected: bool,
    dark_theme: bool,
    dpi: u32,
    bar_height: i32,
    hover_idx: Option<usize>,
) -> Option<(Surface, BarLayout)> {
    let scale = (dpi as f32 / 96.0).max(1.0);
    let visible: Vec<usize> = (0..states.len())
        .filter(|&i| show_disconnected || states[i].connected)
        .take(8) // keep taskbar tidy if someone plugs in 8+ devices
        .collect();

    let indices: Vec<usize> = if visible.is_empty() && !states.is_empty() {
        (0..states.len().min(6)).collect()
    } else {
        visible
    };

    let font_size = (12.0 * scale).round();
    let icon_size = (15.5 * scale).round();
    let pad_x = (7.0 * scale).round();
    let inner_gap = (4.0 * scale).round();
    let item_gap = (4.0 * scale).round();
    let outer_pad = (4.0 * scale).round();

    let height = bar_height.max((28.0 * scale) as i32);

    // Empty state (no wireless peripherals detected yet): sleek compact battery badge
    if indices.is_empty() {
        let width = (62.0 * scale).ceil() as i32;
        let surf = Surface::new(width, height)?;
        surf.clear(argb(0, 0, 0, 0));
        let base_bg = if dark_theme {
            argb(14, 255, 255, 255)
        } else {
            argb(14, 0, 0, 0)
        };
        surf.fill_rounded_rect(
            1.0,
            2.0,
            (width - 2) as f32,
            (height - 4) as f32,
            6.0 * scale,
            base_bg,
        );
        let dim = if dark_theme {
            argb(175, 210, 218, 230)
        } else {
            argb(175, 55, 65, 81)
        };
        let bx = 9.0 * scale;
        let by = (height as f32 - 10.0 * scale) * 0.5;
        surf.stroke_rounded_rect(bx, by, 16.0 * scale, 10.0 * scale, 2.5 * scale, 1.4 * scale, dim);
        surf.fill_rounded_rect(
            bx + 16.5 * scale,
            by + 2.8 * scale,
            2.2 * scale,
            4.4 * scale,
            1.0,
            dim,
        );
        surf.draw_text(
            "--",
            bx + 22.0 * scale,
            0.0,
            28.0 * scale,
            height as f32,
            "Segoe UI Semibold",
            font_size,
            false,
            dim,
            HAlign::Left,
            VAlign::Center,
        );
        return Some((
            surf,
            BarLayout {
                width,
                height,
                item_rects: vec![(0, 0, width)],
            },
        ));
    }

    let measure_surf = Surface::new(64, 32)?;
    let mut item_widths: Vec<(usize, f32, String)> = Vec::with_capacity(indices.len());
    let mut total_w = outer_pad * 2.0;

    for (pos, &idx) in indices.iter().enumerate() {
        let label = states[idx].badge_text();
        let tw = measure_surf
            .measure_text_width(&label, "Segoe UI Semibold", font_size, false)
            .max(16.0 * scale);
        let w = pad_x + icon_size + inner_gap + tw + pad_x;
        item_widths.push((idx, w, label));
        total_w += w;
        if pos + 1 < indices.len() {
            total_w += item_gap;
        }
    }

    let width = total_w.ceil() as i32;
    let surf = Surface::new(width, height)?;
    surf.clear(argb(0, 0, 0, 0));

    let base_bg = if dark_theme {
        argb(14, 255, 255, 255)
    } else {
        argb(14, 0, 0, 0)
    };
    surf.fill_rounded_rect(
        1.0,
        2.0,
        (width - 2) as f32,
        (height - 4) as f32,
        6.0 * scale,
        base_bg,
    );

    let mut cur_x = outer_pad;
    let mut item_rects = Vec::with_capacity(item_widths.len());
    let cy = height as f32 * 0.5;

    for (pos, (idx, w, label)) in item_widths.into_iter().enumerate() {
        let st = &states[idx];
        let x0 = cur_x;
        let x1 = cur_x + w;
        item_rects.push((idx, x0 as i32, x1 as i32));

        if hover_idx == Some(idx) {
            let hover_bg = if dark_theme {
                argb(28, 255, 255, 255)
            } else {
                argb(22, 0, 0, 0)
            };
            surf.fill_rounded_rect(
                x0,
                2.0 * scale,
                w,
                height as f32 - 4.0 * scale,
                5.0 * scale,
                hover_bg,
            );
        }

        let (icon_clr, text_clr, accent_clr) = state_colors(st, dark_theme);

        let iy = cy - icon_size * 0.5 - 1.5 * scale;
        draw_peripheral_icon(&surf, st.kind, x0 + pad_x, iy, icon_size, icon_clr);

        let tx = x0 + pad_x + icon_size + inner_gap - 1.0 * scale;
        let tw = w - pad_x * 2.0 - icon_size - inner_gap + 4.0 * scale;
        surf.draw_text(
            &label,
            tx,
            -1.0 * scale,
            tw,
            height as f32 - 3.0 * scale,
            "Segoe UI Semibold",
            font_size,
            false,
            text_clr,
            HAlign::Left,
            VAlign::Center,
        );

        let bar_y = height as f32 - 6.0 * scale;
        let bar_h = (2.0 * scale).max(1.8);
        let bar_x = x0 + pad_x;
        let bar_max_w = (w - pad_x * 2.0).max(8.0);
        if let Some(pct) = st.percentage {
            let track = if dark_theme {
                argb(38, 255, 255, 255)
            } else {
                argb(32, 0, 0, 0)
            };
            surf.fill_rounded_rect(bar_x, bar_y, bar_max_w, bar_h, bar_h * 0.5, track);
            let fill_w = (bar_max_w * (pct as f32 / 100.0)).max(bar_h);
            surf.fill_rounded_rect(bar_x, bar_y, fill_w, bar_h, bar_h * 0.5, accent_clr);
        } else if st.connected && st.charging {
            surf.fill_rounded_rect(bar_x, bar_y, bar_max_w, bar_h, bar_h * 0.5, accent_clr);
        }

        if pos + 1 < indices.len() {
            let div_x = x1 + item_gap * 0.5;
            let div_clr = if dark_theme {
                argb(28, 255, 255, 255)
            } else {
                argb(24, 0, 0, 0)
            };
            surf.draw_line(
                div_x,
                height as f32 * 0.27,
                div_x,
                height as f32 * 0.73,
                1.0,
                div_clr,
            );
        }

        cur_x = x1 + item_gap;
    }

    Some((
        surf,
        BarLayout {
            width,
            height,
            item_rects,
        },
    ))
}

/// Renders a crisp 32x32 (or HiDPI) individual System Tray icon for one peripheral.
pub fn render_single_tray_icon(
    state: &PeripheralState,
    dark_theme: bool,
    size_px: i32,
) -> Option<HICON> {
    let s = size_px.max(32);
    let surf = Surface::new(s, s)?;
    surf.clear(argb(0, 0, 0, 0));

    let (icon_clr, text_clr, _) = state_colors(state, dark_theme);
    let sf = s as f32;

    let icon_sz = sf * 0.52;
    draw_peripheral_icon(&surf, state.kind, (sf - icon_sz) * 0.5, sf * 0.02, icon_sz, icon_clr);

    let txt = state.tray_micro_text();
    let font_sz = if txt.len() >= 3 { sf * 0.40 } else { sf * 0.44 };
    surf.draw_text(
        &txt,
        -2.0,
        sf * 0.50,
        sf + 4.0,
        sf * 0.52,
        "Segoe UI",
        font_sz,
        true,
        text_clr,
        HAlign::Center,
        VAlign::Center,
    );

    Some(surf.to_hicon())
}

/// Renders the master System Tray icon (clean battery badge tinted by lowest connected peripheral).
pub fn render_master_tray_icon(
    states: &[PeripheralState],
    dark_theme: bool,
    size_px: i32,
) -> Option<HICON> {
    let s = size_px.max(32);
    let surf = Surface::new(s, s)?;
    surf.clear(argb(0, 0, 0, 0));
    let sf = s as f32;

    let min_pct = states
        .iter()
        .filter(|st| st.connected)
        .filter_map(|st| st.percentage)
        .min();

    let outline = if dark_theme {
        argb(255, 238, 242, 248)
    } else {
        argb(255, 30, 34, 42)
    };
    let fill_clr = match min_pct {
        Some(p) if p <= 15 => argb(255, 248, 113, 113),
        Some(p) if p <= 30 => argb(255, 250, 204, 21),
        Some(_) => argb(255, 74, 222, 128),
        None => argb(255, 56, 189, 248),
    };

    let bx = sf * 0.08;
    let by = sf * 0.24;
    let bw = sf * 0.74;
    let bh = sf * 0.52;
    let sw = (sf * 0.08).max(2.0);
    surf.stroke_rounded_rect(bx, by, bw, bh, sf * 0.12, sw, outline);
    surf.fill_rounded_rect(
        bx + bw + sw * 0.3,
        by + bh * 0.28,
        sf * 0.10,
        bh * 0.44,
        sf * 0.04,
        outline,
    );
    let frac = min_pct
        .map(|p| (p as f32 / 100.0).clamp(0.12, 1.0))
        .unwrap_or(0.65);
    let pad = sw * 1.1;
    let inner_w = ((bw - pad * 2.0) * frac).max(sf * 0.10);
    surf.fill_rounded_rect(bx + pad, by + pad, inner_w, bh - pad * 2.0, sf * 0.05, fill_clr);

    Some(surf.to_hicon())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::gdiplus::GdiPlusGuard;

    #[test]
    fn render_visual_preview_bar() {
        let _g = GdiPlusGuard::start();
        let states = vec![
            PeripheralState {
                id: "mouse:1".into(),
                kind: PeripheralKind::Mouse,
                model_name: "Attack Shark R5 Ultra".into(),
                connected: true,
                connection: ConnectionMode::Wireless24G,
                percentage: Some(96),
                charging: false,
                detail: "2.4GHz Wireless — 96%".into(),
            },
            PeripheralState {
                id: "kb:1".into(),
                kind: PeripheralKind::Keyboard,
                model_name: "Redragon Azure K652GG-RGB-PRO".into(),
                connected: true,
                connection: ConnectionMode::Bluetooth,
                percentage: Some(82),
                charging: false,
                detail: "Bluetooth — 82%".into(),
            },
            PeripheralState {
                id: "hs:1".into(),
                kind: PeripheralKind::Headset,
                model_name: "Redragon H510-PRO".into(),
                connected: true,
                connection: ConnectionMode::Bluetooth,
                percentage: Some(24),
                charging: false,
                detail: "Bluetooth — 24%".into(),
            },
            PeripheralState {
                id: "ctrl:1".into(),
                kind: PeripheralKind::Controller,
                model_name: "Flydigi Direwolf 4".into(),
                connected: true,
                connection: ConnectionMode::Wireless24G,
                percentage: Some(100),
                charging: true,
                detail: "XInput / SpaceStation — 100%".into(),
            },
        ];

        let (surf, layout) =
            render_taskbar_bar(&states, true, true, 144, 54, Some(0)).expect("render bar");
        assert_eq!(layout.item_rects.len(), 4);
        assert!(layout.width > 200);

        // Also test empty state rendering cleanly
        let (_empty_surf, empty_layout) =
            render_taskbar_bar(&[], true, true, 144, 54, None).expect("render empty bar");
        assert!(empty_layout.width > 40);

        if let Ok(out_dir) = std::env::var("HCG_PREVIEW_DIR") {
            let p = std::path::Path::new(&out_dir).join("taskbar_preview_dark.bmp");
            surf.composite_to_bmp(&p, (28, 30, 34));
        }
    }
}
