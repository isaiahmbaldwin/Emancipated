//! Lucide bird, v0.468.0. See fonts/lucide-LICENSE.txt.
use eframe::egui::*;
pub fn mark(p: &Painter, at: Pos2, size: f32, color: Color32) {
    super::ink_text(
        p,
        at,
        Align2::CENTER_CENTER,
        '\u{e3c8}',
        FontId::new(size, FontFamily::Name("icons".into())),
        color,
    );
}
pub fn icon() -> IconData {
    const N: u32 = 64;
    let mut rgba = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let point = pos2(x as f32 + 0.5, y as f32 + 0.5);
            let d = (point - point.clamp(pos2(15., 15.), pos2(49., 49.))).length();
            let v = (point - pos2(32., 32.)) / 2.25 + vec2(12., 12.);
            // Distance to the licensed bird's lines and circular arcs.
            let line = |x, y, z, w| {
                let a = vec2(x, y);
                let ab = vec2(z, w) - a;
                let av = v - a;
                (av - ab * (av.dot(ab) / ab.length_sq()).clamp(0., 1.)).length()
            };
            let mut distance = line(3.4, 18., 12., 18.)
                .min(line(20., 10., 20., 7.))
                .min(line(12.72, 4.7, 2., 20.))
                .min(line(20., 7., 22., 7.5))
                .min(line(22., 7.5, 20., 8.))
                .min(line(10., 18., 10., 21.))
                .min(line(14., 17.75, 14., 21.))
                .min((v - vec2(16., 7.)).length());
            for (center, radius, start, end) in [
                (vec2(12., 10.), 8., 0., 90.),
                (vec2(16., 7.), 4., -145., 0.),
                (vec2(7., 12.), 6., -50., 90.),
            ] {
                let delta = v - center;
                let angle = delta.angle().to_degrees();
                if (start..=end).contains(&angle) {
                    distance = distance.min((delta.length() - radius).abs());
                }
            }
            let ink = ((1.38 - distance) * 2.25).clamp(0., 1.);
            for (bg, fg) in [(255., 21.), (122., 18.), (26., 23.)] {
                rgba.push((bg + (fg - bg) * ink) as u8);
            }
            rgba.push(((15.5 - d).clamp(0., 1.) * 255.) as u8);
        }
    }
    IconData {
        rgba,
        width: N,
        height: N,
    }
}

// winit sets ICON_SMALL. Mirror that same borrowed handle to the Windows
// taskbar and restore ICON_BIG before winit releases the session icon.
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ICON_BIG, ICON_SMALL, SendMessageW, WM_GETICON, WM_SETICON,
};
pub fn set_large(hwnd: isize, icon: isize) -> isize {
    // Called on the owning UI thread for this app's viewport only.
    unsafe { SendMessageW(hwnd as _, WM_SETICON, ICON_BIG as usize, icon) }
}
pub fn small(hwnd: isize) -> isize {
    if hwnd == 0 {
        return 0;
    }
    unsafe { SendMessageW(hwnd as _, WM_GETICON, ICON_SMALL as usize, 0) }
}
pub fn use_window_icon(hwnd: isize, previous: isize) -> Option<isize> {
    // A resize can cause another layout pass before winit handles the icon change.
    let icon = small(hwnd);
    (icon != 0 && icon != previous).then(|| set_large(hwnd, icon))
}

// A Win32 region clips the actual frameless window, including its backing surface.
use windows_sys::Win32::Graphics::Gdi::{
    CombineRgn, CreateEllipticRgn, CreateRoundRectRgn, DeleteObject, RGN_OR, SetWindowRgn,
};
pub fn clip(hwnd: isize, size: [i32; 2], scale: f32) -> bool {
    if hwnd == 0 {
        return false;
    }
    let [w, h] = size;
    let d = (38. * scale).round() as i32;
    let bar = (44. * scale).round() as i32;
    if h < d + bar + 2 || w < bar {
        return false;
    }
    unsafe {
        let shape = CreateRoundRectRgn(0, h - bar, w + 1, h + 1, bar, bar);
        if shape.is_null() {
            return false;
        }
        let disk = CreateEllipticRgn((w - d) / 2, 0, (w - d) / 2 + d, d);
        if disk.is_null() {
            DeleteObject(shape);
            return false;
        }
        let combined = CombineRgn(shape, shape, disk, RGN_OR);
        DeleteObject(disk);
        if combined == 0 {
            DeleteObject(shape);
            return false;
        }
        if SetWindowRgn(hwnd as _, shape, 1) == 0 {
            DeleteObject(shape);
            return false;
        }
        true
    }
}
pub fn unclip(hwnd: isize) {
    unsafe {
        SetWindowRgn(hwnd as _, std::ptr::null_mut(), 1);
    }
}

/// The model menu. Windows draws it, since the bar's own window is cut to its outline.
pub fn choose(owner: isize, rows: &[(&str, bool, bool)], current: usize) -> Option<usize> {
    use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::*};
    unsafe {
        let menu = CreatePopupMenu();
        for (i, (name, claude, ready)) in rows.iter().enumerate() {
            if i > 0 && rows[i - 1].1 != *claude {
                AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            }
            let plan = if *claude {
                "Claude plan"
            } else {
                "ChatGPT plan"
            };
            let note = if *ready { plan } else { "not installed" };
            let label: Vec<u16> = format!("{name}\t{note}\0").encode_utf16().collect();
            let on = if *ready { MF_STRING } else { MF_GRAYED };
            let tick = if i == current { MF_CHECKED } else { 0 };
            AppendMenuW(menu, on | tick, i + 1, label.as_ptr());
        }
        let mut at: POINT = std::mem::zeroed();
        GetCursorPos(&mut at);
        let picked = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY,
            at.x,
            at.y,
            0,
            owner as _,
            std::ptr::null(),
        );
        DestroyMenu(menu);
        (picked as usize).checked_sub(1)
    }
}
