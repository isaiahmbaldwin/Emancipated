#[path = "src/mark.rs"]
mod mark;
use std::{env, fs, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed=src/mark.rs");
    cc::Build::new()
        .cpp(true)
        .flag("/std:c++17")
        .flag("/EHsc")
        .include("native/include")
        .file("native/bridge.cpp")
        .compile("local_inference");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // Build both the taskbar icon and the window icon.
    let mut ico = vec![0, 0, 1, 0, 1, 0, 64, 64, 0, 0, 1, 0, 32, 0];
    for v in [
        40u32 + 64 * 64 * 4 + 512,
        22,
        40,
        64,
        128,
        0x200001,
        0,
        16384,
        0,
        0,
        0,
        0,
    ] {
        ico.extend(v.to_le_bytes());
    }
    let mut pixels = Vec::new();
    for y in 0i32..64 {
        for x in 0i32..64 {
            let ink = mark::MARK.iter().any(|&(l, t, r, b)| {
                (12 + l * 4..12 + r * 4).contains(&x) && (12 + t * 4..12 + b * 4).contains(&y)
            });
            // Orange tile with a dark mark, in the style of the ArtCraft app icons.
            let color = if ink {
                [12, 12, 15, 255]
            } else {
                [255, 122, 26, 255]
            };
            pixels.extend(color);
        }
    }
    // Round the tile corners (squircle-style) by clearing alpha outside a rounded rect.
    let rad = 14.0f32;
    for y in 0..64 {
        for x in 0..64 {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (cx, cy) = (px.clamp(rad, 64.0 - rad), py.clamp(rad, 64.0 - rad));
            if (px - cx).hypot(py - cy) > rad {
                pixels[(y * 64 + x) * 4 + 3] = 0;
            }
        }
    }
    for row in pixels.chunks(256).rev() {
        for p in row.chunks(4) {
            ico.extend([p[2], p[1], p[0], p[3]]);
        }
    }
    ico.extend([0; 512]);
    fs::write(out.join("icon.rgba"), pixels).unwrap();
    fs::write(out.join("icon.ico"), ico).unwrap();
    winresource::WindowsResource::new()
        .set_icon(out.join("icon.ico").to_str().unwrap())
        .set("ProductName", "Emancipated")
        .set("FileDescription", "Emancipated")
        .compile()
        .unwrap();
}
