//! Safe wrappers around native/desktop.cpp: see and operate the Windows desktop.
use std::{ffi::c_void, time::Duration};

type Bytes = extern "C" fn(*mut c_void, *const u8, i32);
type Text = extern "C" fn(*mut c_void, *const u16);
type Found = extern "C" fn(*mut c_void, *const i32, *const u16, *const u16, *const u16);
unsafe extern "C" {
    fn desk_start(hotkey: Option<extern "C" fn()>);
    fn desk_watch(on: bool);
    fn desk_panic() -> bool;
    fn desk_idle() -> u64;
    fn desk_shot(most: i32, frame: *mut i32, sink: Bytes, arg: *mut c_void) -> bool;
    fn desk_thumb(out: *mut u8);
    fn desk_tree(limit: i32, sink: Found, arg: *mut c_void);
    fn desk_name(x: i32, y: i32, sink: Text, arg: *mut c_void);
    fn desk_click(x: i32, y: i32, button: i32, count: i32) -> bool;
    fn desk_drag(x: i32, y: i32, tx: i32, ty: i32) -> bool;
    fn desk_scroll(x: i32, y: i32, notches: i32) -> bool;
    fn desk_keys(vk: *const u16, n: i32) -> bool;
    fn desk_type(text: *const u16) -> bool;
    fn desk_windows(sink: Text, arg: *mut c_void);
    fn desk_focus(title: *const u16) -> bool;
    fn desk_yield();
    fn desk_front() -> usize;
    fn desk_open(target: *const u16) -> bool;
    #[allow(clippy::too_many_arguments)]
    fn desk_draw(
        kind: i32,
        x: i32,
        y: i32,
        tx: i32,
        ty: i32,
        ms: i32,
        color: u32,
        text: *const u16,
    );
    fn desk_undraw();
    fn desk_has_app(name: *const u16) -> bool;
    fn desk_confirm(what: *const u16) -> bool;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().filter(|&c| c != 0).chain([0]).collect()
}
fn string(p: *const u16) -> String {
    let n = (0..).take_while(|&i| unsafe { *p.add(i) } != 0).count();
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) })
}
extern "C" fn push_text(arg: *mut c_void, s: *const u16) {
    unsafe { &mut *arg.cast::<Vec<String>>() }.push(string(s));
}

/// One visible control. `at` is its middle, in desktop pixels.
pub struct Element {
    pub kind: String,
    pub name: String,
    pub value: String,
    pub at: (i32, i32),
}
/// A picture of the active monitor and how its pixels map to the desktop.
#[derive(Default)]
pub struct Shot {
    pub jpeg: Vec<u8>,
    frame: [i32; 6],
}
impl Shot {
    pub fn take(most: i32) -> Option<Self> {
        extern "C" fn keep(arg: *mut c_void, p: *const u8, n: i32) {
            unsafe { &mut *arg.cast::<Vec<u8>>() }
                .extend_from_slice(unsafe { std::slice::from_raw_parts(p, n as usize) });
        }
        let mut s = Self::default();
        let ok = unsafe { desk_shot(most, s.frame.as_mut_ptr(), keep, (&raw mut s.jpeg).cast()) };
        (ok && !s.jpeg.is_empty()).then_some(s)
    }
    pub fn size(&self) -> (i32, i32) {
        (self.frame[4], self.frame[5])
    }
    /// Image pixels to desktop pixels, kept inside the monitor.
    pub fn point(&self, x: f64, y: f64) -> (i32, i32) {
        let [left, top, w, h, iw, ih] = self.frame.map(f64::from);
        (
            (left + (x * w / iw).clamp(0., w - 1.)) as i32,
            (top + (y * h / ih).clamp(0., h - 1.)) as i32,
        )
    }
    /// The same mapping without the picture.
    pub fn same_place(&self) -> Self {
        Self {
            jpeg: Vec::new(),
            frame: self.frame,
        }
    }
}

/// Start the shared desktop thread. `hotkey` runs on Ctrl + Shift + Space.
pub fn start(hotkey: Option<extern "C" fn()>) {
    unsafe { desk_start(hotkey) }
}
/// Notice the user's own input, and Escape pressed twice, while on.
pub fn watch(on: bool) {
    unsafe { desk_watch(on) }
}
pub fn panicked() -> bool {
    unsafe { desk_panic() }
}
pub fn user_busy() -> bool {
    unsafe { desk_idle() < 900 }
}
pub fn elements(limit: i32) -> Vec<Element> {
    extern "C" fn keep(
        arg: *mut c_void,
        b: *const i32,
        kind: *const u16,
        name: *const u16,
        value: *const u16,
    ) {
        let b = unsafe { std::slice::from_raw_parts(b, 4) };
        unsafe { &mut *arg.cast::<Vec<Element>>() }.push(Element {
            kind: string(kind),
            name: string(name),
            value: string(value),
            at: ((b[0] + b[2]) / 2, (b[1] + b[3]) / 2),
        });
    }
    let mut out = Vec::<Element>::new();
    unsafe { desk_tree(limit, keep, (&raw mut out).cast()) };
    out
}
pub fn name_at((x, y): (i32, i32)) -> String {
    let mut out = Vec::<String>::new();
    unsafe { desk_name(x, y, push_text, (&raw mut out).cast()) };
    out.pop().unwrap_or_default()
}
/// The active window's title and class, then the titles of the others.
pub fn windows() -> (String, String, Vec<String>) {
    let mut out = Vec::<String>::new();
    unsafe { desk_windows(push_text, (&raw mut out).cast()) };
    let rest = out.split_off(2);
    let class = out.pop().unwrap();
    (out.pop().unwrap(), class, rest)
}
/// Identifies the active window.
pub fn front() -> usize {
    unsafe { desk_front() }
}
/// Button 0 is left, 1 right, 2 middle. A count of 0 only moves the mouse.
pub fn click((x, y): (i32, i32), button: i32, count: i32) -> bool {
    unsafe { desk_click(x, y, button, count) }
}
pub fn drag(from: (i32, i32), to: (i32, i32)) -> bool {
    unsafe { desk_drag(from.0, from.1, to.0, to.1) }
}
pub fn scroll((x, y): (i32, i32), notches: i32) -> bool {
    unsafe { desk_scroll(x, y, notches) }
}
pub fn type_text(s: &str) -> bool {
    unsafe { desk_type(wide(s).as_ptr()) }
}
pub fn press(vk: &[u16]) -> bool {
    unsafe { desk_keys(vk.as_ptr(), vk.len() as i32) }
}
pub fn focus(title: &str) -> bool {
    unsafe { desk_focus(wide(title).as_ptr()) }
}
/// Give the foreground to the window behind this app.
pub fn step_back() {
    unsafe { desk_yield() }
}
pub fn open(target: &str) -> bool {
    unsafe { desk_open(wide(target).as_ptr()) }
}
static LIGHT_CARD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn light_cards(light: bool) {
    LIGHT_CARD.store(light, std::sync::atomic::Ordering::Relaxed);
}
const ORANGE: u32 = 0x00ff_7a1a;
/// Circle a point on screen for a moment. Clicks go through it.
pub fn mark((x, y): (i32, i32), r: i32, ms: i32) {
    unsafe { desk_draw(0, x, y, r, 0, ms, ORANGE, wide("").as_ptr()) }
}
/// Drawings for the user, above every window. Clicks go through them and
/// screenshots leave them out.
#[derive(Clone, Copy, PartialEq)]
pub enum Draw {
    /// Around `from`, with the radius in `to`.
    Circle,
    Arrow,
    Box,
    /// A card with text.
    Note,
    /// A card that stays until `clear`.
    Ask,
}
pub fn draw(kind: Draw, from: (i32, i32), to: (i32, i32), text: &str) {
    // Long enough to read twice.
    let ms = match kind {
        Draw::Ask => 0,
        _ => 5000 + 70 * text.chars().count().min(400) as i32,
    };
    let text = wide(&text.replace("**", ""));
    let (kind, r) = (kind as i32, to);
    let theme = if LIGHT_CARD.load(std::sync::atomic::Ordering::Relaxed) {
        0x0100_0000
    } else {
        0
    };
    unsafe {
        desk_draw(
            kind,
            from.0,
            from.1,
            r.0,
            r.1,
            ms,
            ORANGE | theme,
            text.as_ptr(),
        )
    }
}
/// A message on the screen that goes away by itself.
pub fn note(text: &str) {
    draw(Draw::Note, (0, 0), (0, 0), text);
}
pub fn clear() {
    unsafe { desk_undraw() }
}
/// Whether an installed app has this name. Learns the list of apps when first asked.
pub fn has_app(name: &str) -> bool {
    unsafe { desk_has_app(wide(name).as_ptr()) }
}
/// Ask in a system dialog, for callers without a window of their own.
pub fn confirm(what: &str) -> bool {
    unsafe { desk_confirm(wide(what).as_ptr()) }
}
/// Wait until the screen stops changing, for `most` at the longest.
pub fn settle(most: Duration) {
    let thumb = || {
        let mut t = vec![0u8; 160 * 90 * 4];
        unsafe { desk_thumb(t.as_mut_ptr()) };
        t
    };
    let begun = std::time::Instant::now();
    std::thread::sleep(Duration::from_millis(50));
    let mut last = thumb();
    while begun.elapsed() < most {
        std::thread::sleep(Duration::from_millis(35));
        let now = thumb();
        // A blinking caret or a spinner may keep a few pixels moving.
        let moved = now
            .chunks(4)
            .zip(last.chunks(4))
            .filter(|(a, b)| a[..3].iter().zip(&b[..3]).any(|(a, b)| a.abs_diff(*b) > 12))
            .count();
        if moved < 30 {
            return;
        }
        last = now;
    }
}

/// "ctrl+shift+s" as virtual key codes, or None if a name is unknown.
pub fn keys(combo: &str) -> Option<Vec<u16>> {
    let combo = combo.trim().to_lowercase();
    let names: Vec<&str> = match combo.as_str() {
        "+" => vec!["+"],
        s => s.split('+').map(str::trim).collect(),
    };
    names
        .into_iter()
        .map(|k| {
            let mut chars = k.chars();
            Some(match (chars.next()?, chars.next()) {
                (c @ ('a'..='z' | '0'..='9'), None) => c.to_ascii_uppercase() as u16,
                ('f', Some('1'..='9')) => match k[1..].parse::<u16>().ok()? {
                    n @ 1..=24 => 0x6f + n,
                    _ => return None,
                },
                _ => match k {
                    "ctrl" | "control" => 0x11,
                    "shift" => 0x10,
                    "alt" => 0x12,
                    "win" | "windows" | "meta" | "super" | "cmd" => 0x5b,
                    "enter" | "return" => 0x0d,
                    "esc" | "escape" => 0x1b,
                    "tab" => 0x09,
                    "space" => 0x20,
                    "backspace" => 0x08,
                    "delete" | "del" => 0x2e,
                    "insert" => 0x2d,
                    "home" => 0x24,
                    "end" => 0x23,
                    "pageup" | "pgup" | "page_up" => 0x21,
                    "pagedown" | "pgdn" | "page_down" => 0x22,
                    "left" => 0x25,
                    "up" => 0x26,
                    "right" => 0x27,
                    "down" => 0x28,
                    "printscreen" => 0x2c,
                    "volumeup" => 0xaf,
                    "volumedown" => 0xae,
                    "mute" => 0xad,
                    "playpause" => 0xb3,
                    "nexttrack" => 0xb0,
                    "prevtrack" => 0xb1,
                    ";" => 0xba,
                    "=" | "+" | "plus" => 0xbb,
                    "," => 0xbc,
                    "-" | "minus" => 0xbd,
                    "." => 0xbe,
                    "/" => 0xbf,
                    "`" => 0xc0,
                    "[" => 0xdb,
                    "\\" => 0xdc,
                    "]" => 0xdd,
                    "'" => 0xde,
                    _ => return None,
                },
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_key_names() {
        assert_eq!(keys("Ctrl+Shift+S"), Some(vec![0x11, 0x10, 0x53]));
        assert_eq!(keys("f12"), Some(vec![0x7b]));
        assert_eq!(keys("f"), Some(vec![0x46]));
        assert_eq!(keys("alt + F4"), Some(vec![0x12, 0x73]));
        assert_eq!(keys("ctrl+banana"), None);
        assert_eq!(keys(""), None);
    }
    // Types into a file of its own in the real Notepad, saves it and compares.
    #[test]
    #[ignore = "Takes the keyboard for a few seconds"]
    fn types_exactly() {
        start(None);
        let path =
            std::env::temp_dir().join(format!("emancipated-typing-{}.txt", std::process::id()));
        std::fs::write(&path, "").unwrap();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(open(&path.to_string_lossy()));
        let begun = std::time::Instant::now();
        // Never type unless this file is the one in front.
        let front = || windows().0.contains(&name);
        while !front() && begun.elapsed().as_secs() < 6 {
            std::thread::sleep(Duration::from_millis(30));
        }
        settle(Duration::from_millis(1500));
        let long = "The quick brown fox jumps over 13 lazy dogs; \"Ünïcode\" — it's 100% fine! "
            .repeat(12);
        let mut want = String::new();
        for part in [
            "Hey",
            "\n",
            &long,
            "\n",
            "Line one\nLine two\tTabbed\n",
            "ok",
        ] {
            assert!(front(), "another window came to the front");
            let now = std::time::Instant::now();
            assert!(type_text(part));
            println!("{} letters in {:?}", part.chars().count(), now.elapsed());
            want.push_str(part);
        }
        assert!(front());
        press(&keys("ctrl+s").unwrap());
        std::thread::sleep(Duration::from_millis(900));
        let got = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        if front() {
            press(&keys("ctrl+w").unwrap());
        }
        std::thread::sleep(Duration::from_millis(400));
        let _ = std::fs::remove_file(&path);
        assert_eq!(got.trim_start_matches('\u{feff}'), want);
    }
    #[test]
    #[ignore = "Draws on the screen and saves a screenshot to DRAW_SHOT"]
    fn drawings_show() {
        start(None);
        draw(Draw::Circle, (700, 500), (34, 0), "Click here");
        draw(Draw::Arrow, (1100, 300), (1400, 560), "Drag it here");
        draw(Draw::Box, (1500, 400), (1900, 700), "This part");
        draw(
            Draw::Ask,
            (0, 0),
            (0, 0),
            "Which account should I use, the work one or the personal one? Both are signed in.",
        );
        std::thread::sleep(Duration::from_millis(600));
        let shot = Shot::take(1568).unwrap();
        std::fs::write(std::env::var("DRAW_SHOT").unwrap(), &shot.jpeg).unwrap();
        clear();
        std::thread::sleep(Duration::from_millis(200));
    }
}
