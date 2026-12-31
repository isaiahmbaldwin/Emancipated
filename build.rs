#[path = "src/mark.rs"]
mod mark;
use std::{env, fs, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed=src/mark.rs");
    cc::Build::new()
        .cpp(true)
        .flag("/std:c++20")
        .flag("/EHsc")
        .include("native/include")
        .file("native/bridge.cpp")
        .file("native/voice.cpp")
        .file("native/desktop.cpp")
        .file("native/window_reader.cpp")
        .flag("/bigobj")
        .compile("local_inference");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // One orange tile, drawn at every size Windows asks for so none is rescaled.
    let sizes = [16, 20, 24, 32, 40, 48, 64, 256];
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut images = Vec::new();
    for size in sizes {
        let pixels = tile(size);
        let mask = size.div_ceil(32) * 4 * size;
        let start = 6 + 16 * sizes.len() + images.len();
        // A width of 256 is stored as 0.
        ico.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend(((40 + pixels.len() + mask) as u32).to_le_bytes());
        ico.extend((start as u32).to_le_bytes());
        for v in [40, size, size * 2, 0x200001, 0, pixels.len(), 0, 0, 0, 0] {
            images.extend((v as u32).to_le_bytes());
        }
        for row in pixels.chunks(size * 4).rev() {
            for p in row.chunks(4) {
                images.extend([p[2], p[1], p[0], p[3]]);
            }
        }
        images.extend(vec![0; mask]);
    }
    ico.extend(images);
    fs::write(out.join("icon.rgba"), tile(256)).unwrap();
    fs::write(out.join("icon.ico"), ico).unwrap();
    winresource::WindowsResource::new()
        .set_icon(out.join("icon.ico").to_str().unwrap())
        .set("ProductName", "Emancipated")
        .set("FileDescription", "Emancipated")
        .compile()
        .unwrap();
}
// RGBA pixels of the app icon: an orange rounded tile with the dark mark. The
// geometry is on a 64-unit grid; 4x4 samples per pixel smooth the edges.
fn tile(size: usize) -> Vec<u8> {
    const RAD: f32 = 14.;
    let mut pixels = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let (mut inside, mut ink) = (0, 0);
            for s in 0..16 {
                let at =
                    |p: usize, q: usize| (p as f32 + (q as f32 + 0.5) / 4.) * 64. / size as f32;
                let (px, py) = (at(x, s % 4), at(y, s / 4));
                let (cx, cy) = (px.clamp(RAD, 64. - RAD), py.clamp(RAD, 64. - RAD));
                if (px - cx).hypot(py - cy) > RAD {
                    continue;
                }
                inside += 1;
                let (mx, my) = ((px - 12.) / 4., (py - 12.) / 4.);
                ink += mark::MARK.iter().any(|&(l, t, r, b)| {
                    (l as f32..r as f32).contains(&mx) && (t as f32..b as f32).contains(&my)
                }) as i32;
            }
            for (orange, dark) in [(255, 12), (122, 12), (26, 15)] {
                pixels.push(if inside == 0 {
                    orange as u8
                } else {
                    ((orange * (inside - ink) + dark * ink) / inside) as u8
                });
            }
            pixels.push((inside * 255 / 16) as u8);
        }
    }
    pixels
}
