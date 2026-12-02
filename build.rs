use std::fs::File;
use std::io::Write;
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/creator.jpg");
    println!("cargo:rerun-if-changed=target/release/havaii_cavalo_gay_taskbar.exe");

    // Stage the compiled main app binary into OUT_DIR for embedding inside the standalone installer.
    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR not set");
    let embedded_dst = Path::new(&out_dir).join("embedded_app.exe");
    let release_app = Path::new("target/release/havaii_cavalo_gay_taskbar.exe");
    if release_app.exists() {
        std::fs::copy(release_app, &embedded_dst).expect("copy release app for installer embedding");
    } else if !embedded_dst.exists() {
        // Placeholder so `cargo check` / `cargo test` work before the first release build
        std::fs::write(&embedded_dst, &[]).expect("create placeholder embedded_app.exe");
    }

    let ico_path = Path::new("assets/app.ico");
    if let Some(parent) = ico_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    generate_app_ico(ico_path);

    let mut res = winres::WindowsResource::new();
    res.set_icon("assets/app.ico");
    res.set_manifest_file("app.manifest");
    res.set("ProductName", "Havaii Cavalo Gay Taskbar");
    res.set("FileDescription", "Havaii Cavalo Gay Taskbar - Monitor Universal de Bateria de Perifericos");
    res.set("LegalCopyright", "Havaii Cavalo Gay Taskbar");
    res.compile().expect("Failed to compile Windows resources");
}

/// Generates a clean 32x32 32-bit RGBA Windows .ico depicting a glowing battery with lightning bolt.
fn generate_app_ico(path: &Path) {
    const W: usize = 32;
    const H: usize = 32;
    let mut bgra = vec![0u8; W * H * 4];

    let set_px = |buf: &mut [u8], x: usize, y: usize, r: u8, g: u8, b: u8, a: u8| {
        if x < W && y < H {
            // ICO BMP pixel data is bottom-up
            let row = H - 1 - y;
            let idx = (row * W + x) * 4;
            buf[idx] = b;
            buf[idx + 1] = g;
            buf[idx + 2] = r;
            buf[idx + 3] = a;
        }
    };

    // Draw rounded dark-slate square badge with bright emerald battery icon
    for y in 0..H {
        for x in 0..W {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            // Rounded rect (2..30, r=7)
            let cx = fx.clamp(9.0, 23.0);
            let cy = fy.clamp(9.0, 23.0);
            let dist = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            if dist <= 7.0 {
                // Subtle vertical gradient dark blue-gray
                let t = y as f32 / H as f32;
                let r = (24.0 + t * 14.0) as u8;
                let g = (28.0 + t * 18.0) as u8;
                let b = (40.0 + t * 22.0) as u8;
                let a = if dist > 6.2 { ((7.0 - dist) / 0.8 * 255.0) as u8 } else { 255 };
                set_px(&mut bgra, x, y, r, g, b, a);
            }
        }
    }

    // Battery body outline (x: 6..24, y: 10..22) and terminal nub (x: 24..27, y: 13..19)
    for y in 10..=21 {
        for x in 6..=23 {
            let border = x == 6 || x == 7 || x == 22 || x == 23 || y == 10 || y == 11 || y == 20 || y == 21;
            if border {
                set_px(&mut bgra, x, y, 235, 242, 250, 255);
            } else if x >= 9 && x <= 19 && y >= 13 && y <= 18 {
                // Battery charge fill (vibrant green -> cyan gradient)
                let t = (x - 9) as f32 / 10.0;
                let r = (76.0 * (1.0 - t) + 56.0 * t) as u8;
                let g = (217.0 * (1.0 - t) + 189.0 * t) as u8;
                let b = (100.0 * (1.0 - t) + 248.0 * t) as u8;
                set_px(&mut bgra, x, y, r, g, b, 255);
            }
        }
    }
    for y in 13..=18 {
        for x in 24..=26 {
            set_px(&mut bgra, x, y, 235, 242, 250, 255);
        }
    }

    // Build ICO binary (ICONDIR + ICONDIRENTRY + BITMAPINFOHEADER + BGRA + AND mask)
    let and_mask_size = (W / 8) * H; // 128 bytes
    let dib_size = 40 + bgra.len() + and_mask_size;
    let mut ico = Vec::with_capacity(6 + 16 + dib_size);
    // ICONDIR
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type = ICO
    ico.extend_from_slice(&1u16.to_le_bytes()); // count = 1
    // ICONDIRENTRY
    ico.push(W as u8);
    ico.push(H as u8);
    ico.push(0); // color count
    ico.push(0); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // planes
    ico.extend_from_slice(&32u16.to_le_bytes()); // bpp
    ico.extend_from_slice(&(dib_size as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes()); // offset = 6 + 16
    // BITMAPINFOHEADER
    ico.extend_from_slice(&40u32.to_le_bytes());
    ico.extend_from_slice(&(W as i32).to_le_bytes());
    ico.extend_from_slice(&((H * 2) as i32).to_le_bytes()); // height * 2 for XOR + AND mask
    ico.extend_from_slice(&1u16.to_le_bytes()); // planes
    ico.extend_from_slice(&32u16.to_le_bytes()); // bpp
    ico.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    ico.extend_from_slice(&(bgra.len() as u32).to_le_bytes());
    ico.extend_from_slice(&0i32.to_le_bytes());
    ico.extend_from_slice(&0i32.to_le_bytes());
    ico.extend_from_slice(&0u32.to_le_bytes());
    ico.extend_from_slice(&0u32.to_le_bytes());
    ico.extend_from_slice(&bgra);
    ico.extend_from_slice(&vec![0u8; and_mask_size]);

    let mut f = File::create(path).expect("create app.ico");
    f.write_all(&ico).expect("write app.ico");
}
