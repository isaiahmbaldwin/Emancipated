//! An original swept-wing bird on a 24-unit grid, shared by the UI and Windows icon.
use eframe::egui::*;

const OUTLINE: &[(f32, f32)] = &[
    (2., 5.),
    (6., 5.6),
    (9., 6.6),
    (13., 9.),
    (15., 7.2),
    (16.5, 6.5),
    (18., 6.5),
    (19.5, 7.2),
    (20.5, 8.6),
    (23., 9.5),
    (20., 10.8),
    (18.8, 13.5),
    (17., 15.5),
    (14.5, 16.7),
    (11., 17.2),
    (3., 21.),
    (6.8, 15.4),
    (2., 14.),
    (7.6, 12.7),
    (5., 10.),
    (2., 5.),
];
pub fn mark(p: &Painter, at: Pos2, size: f32, color: Color32) {
    let points = OUTLINE
        .iter()
        .map(|&(x, y)| at + vec2(x - 12., y - 12.) * (size / 24.))
        .collect();
    p.add(Shape::closed_line(points, Stroke::new(size / 12., color)));
}
pub fn icon() -> IconData {
    const N: u32 = 64;
    let mut rgba = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let point = pos2(x as f32 + 0.5, y as f32 + 0.5);
            let d = (point - point.clamp(pos2(15., 15.), pos2(49., 49.))).length();
            let v = (point - pos2(32., 32.)) / 2.25 + vec2(12., 12.);
            let distance = OUTLINE
                .windows(2)
                .map(|line| {
                    let a = vec2(line[0].0, line[0].1);
                    let ab = vec2(line[1].0, line[1].1) - a;
                    let av = v - a;
                    (av - ab * (av.dot(ab) / ab.length_sq()).clamp(0., 1.)).length()
                })
                .fold(f32::INFINITY, f32::min);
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
