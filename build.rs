use std::{env, fs, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-changed=native");
    cc::Build::new()
        .cpp(true)
        .flag("/std:c++17")
        .flag("/EHsc")
        .include("native/include")
        .file("native/bridge.cpp")
        .compile("local_inference");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // A tilted, three-stroke E. Build both the taskbar icon and the window icon.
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
            let dx = (x - 31).abs().saturating_sub(18).max(0);
            let dy = (y - 31).abs().saturating_sub(18).max(0);
            let u = x + y / 4 - 8;
            let color = if dx * dx + dy * dy > 169 {
                [0u8; 4]
            } else if (14..22).contains(&y) && (16..49).contains(&u)
                || (28..36).contains(&y) && (16..42).contains(&u)
                || (42..50).contains(&y) && (16..49).contains(&u)
            {
                [121, 237, 197, 255]
            } else {
                [17, 34, 32, 255]
            };
            pixels.extend(color);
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
