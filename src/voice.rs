//! Phone calls with a model: microphone capture, end-of-speech detection, local
//! speech-to-text and natural local speech. Audio stays in memory on this PC.
use std::{
    collections::VecDeque,
    ffi::{CString, c_char, c_void},
    io::Write,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, OnceLock, atomic::*, mpsc},
    time::Duration,
};
use windows_sys::Win32::Media::Audio::*;
use zeroize::Zeroizing;

unsafe extern "C" {
    fn speech_init(dir: *const u16) -> bool;
    fn speech_open(dir: *const c_char, british: bool, threads: i32) -> *const c_void;
    fn speech_close(handle: *const c_void);
    fn speech_make(
        handle: *const c_void,
        text: *const c_char,
        voice: i32,
        sink: extern "C" fn(*mut c_void, *const f32, i32),
        arg: *mut c_void,
    ) -> i32;
}

const RATE: u32 = 16000;
const FRAME: usize = RATE as usize / 50; // 20 ms
const PREROLL: usize = 15; // frames kept from before speech was noticed
const SPOKEN_RATE: u32 = 24000;

pub struct Persona {
    pub name: &'static str,
    pub detail: &'static str,
    id: i32,
    british: bool,
}
const fn persona(name: &'static str, detail: &'static str, id: i32) -> Persona {
    Persona {
        name,
        detail,
        id,
        british: id >= 20,
    }
}
/// The best English voices in the Kokoro model. The library stores the index,
/// so only append.
pub const VOICES: [Persona; 10] = [
    persona("Heart", "Warm, American", 3),
    persona("Bella", "Lively, American", 2),
    persona("Sarah", "Calm, American", 9),
    persona("Nicole", "Soft whisper, American", 6),
    persona("Michael", "Relaxed, American", 16),
    persona("Fenrir", "Deep, American", 14),
    persona("Puck", "Upbeat, American", 18),
    persona("Emma", "Friendly, British", 21),
    persona("Isabella", "Polished, British", 22),
    persona("George", "Mature, British", 26),
];

pub enum Event {
    Heard(String),
    // The user talked over the spoken reply, which has already been silenced.
    Barge,
    Error(String),
}
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u8)]
pub enum State {
    Loading,
    Ready,
    Hearing,
    Decoding,
    Speaking,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    HandsFree,
    PushToTalk,
    // Speaks without opening the microphone, for voice previews.
    SpeakOnly,
}
enum Cmd {
    Say(String, usize),
    Hush,
    Hold(bool),
    Mute(bool),
}
#[derive(Default)]
struct Shared {
    state: AtomicU8,
    // Loudness of the microphone or the spoken reply, 0 to 1000.
    level: AtomicU32,
}
/// A running call. Dropping it closes the microphone and stops speech.
pub struct Voice {
    tx: mpsc::Sender<Cmd>,
    pub events: mpsc::Receiver<Event>,
    shared: Arc<Shared>,
}
impl Voice {
    pub fn installed(root: &Path) -> bool {
        root.join("runtime/whisper/whisper-cli.exe").is_file()
            && root.join("runtime/voice/sherpa-onnx-c-api.dll").is_file()
    }
    /// `models` holds the speech models the catalog installed.
    pub fn start(
        root: &Path,
        models: &Path,
        mode: Mode,
        wake: impl Fn() + Send + Clone + 'static,
    ) -> Self {
        let (tx, cmds) = mpsc::channel();
        let (out, events) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let status = shared.clone();
        let exe = root.join("runtime/whisper/whisper-cli.exe");
        let runtime = root.join("runtime/voice");
        let whisper = models.join(crate::catalog::SPEECH_FILE);
        let kokoro = models.join(crate::catalog::VOICE_DIR);
        std::thread::spawn(move || {
            let send = move |e| {
                let _ = out.send(e);
                wake();
            };
            let hear = Arc::new(move |pcm: &[i16]| transcribe(&exe, &whisper, pcm));
            let maker = Maker::start(runtime, kokoro);
            if let Err(e) = session(mode, cmds, &status, hear, maker, send.clone()) {
                send(Event::Error(e));
            }
        });
        Self { tx, events, shared }
    }
    pub fn say(&self, text: &str, voice: usize) {
        let _ = self.tx.send(Cmd::Say(text.into(), voice));
    }
    pub fn hush(&self) {
        let _ = self.tx.send(Cmd::Hush);
    }
    /// Push-to-talk: record while held.
    pub fn hold(&self, down: bool) {
        let _ = self.tx.send(Cmd::Hold(down));
    }
    pub fn mute(&self, on: bool) {
        let _ = self.tx.send(Cmd::Mute(on));
    }
    pub fn state(&self) -> State {
        match self.shared.state.load(Ordering::Relaxed) {
            0 => State::Loading,
            2 => State::Hearing,
            3 => State::Decoding,
            4 => State::Speaking,
            _ => State::Ready,
        }
    }
    /// How loud the current speaker is, 0 to 1.
    pub fn level(&self) -> f32 {
        self.shared.level.load(Ordering::Relaxed) as f32 / 1000.
    }
}

type Hear = Arc<dyn Fn(&[i16]) -> Result<String, String> + Send + Sync>;
fn session(
    mode: Mode,
    cmds: mpsc::Receiver<Cmd>,
    shared: &Shared,
    hear: Hear,
    maker: Maker,
    send: impl Fn(Event) + Send + Clone + 'static,
) -> Result<(), String> {
    let mut player = Player::open()?;
    let mut mic = if mode == Mode::SpeakOnly {
        None
    } else {
        Some(Mic::open()?)
    };
    let mut vad = Vad::default();
    let mut clip = Zeroizing::new(Vec::<i16>::new());
    let pending = Arc::new(AtomicUsize::new(0));
    let mut ready = false;
    let mut turn = 0; // speech made for an earlier turn is thrown away
    let mut making = 0;
    let (mut held, mut muted) = (false, false);
    let mut tail = 0; // frames still recorded after push-to-talk is released
    let mut echo = 0; // frames for which speakers may still be sounding
    let mut heard = 0.;
    loop {
        let mut hush = false;
        loop {
            match cmds.try_recv() {
                Ok(Cmd::Say(text, voice)) => {
                    if hush {
                        player.stop();
                        turn += 1;
                        making = 0;
                        hush = false;
                    }
                    making += 1;
                    maker.latest.store(turn, Ordering::Relaxed);
                    let _ = maker.tx.send((turn, text, voice));
                }
                Ok(Cmd::Hush) => hush = true,
                Ok(Cmd::Mute(on)) => {
                    muted = on;
                    vad.active = false;
                    clip.clear();
                }
                Ok(Cmd::Hold(down)) => {
                    if down {
                        hush = true;
                        clip.clear();
                    } else if held {
                        tail = 10;
                    }
                    held = down;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => return Ok(()),
            }
        }
        while let Ok(made) = maker.rx.try_recv() {
            match made? {
                None => ready = true,
                Some((t, pcm)) if t == turn && !hush => {
                    making -= 1;
                    player.play(&pcm)?;
                }
                Some(_) => {}
            }
        }
        player.reap();
        for frame in mic.as_mut().map_or(Ok(Vec::new()), Mic::frames)? {
            if muted {
                heard = 0.;
                continue;
            }
            let playing = player.playing();
            echo = if playing {
                15
            } else {
                echo - i32::from(echo > 0)
            };
            heard = level(&frame);
            clip.extend_from_slice(&frame);
            let mut done = false;
            if mode == Mode::HandsFree {
                match vad.push(heard, echo > 0) {
                    Edge::Start if playing || making > 0 => {
                        hush = true;
                        send(Event::Barge);
                    }
                    Edge::End => done = true,
                    _ => {}
                }
                if !vad.active && !done {
                    let extra = clip.len().saturating_sub(PREROLL * FRAME);
                    clip.drain(..extra);
                }
            } else if tail > 0 {
                tail -= 1;
                done = tail == 0;
            } else if !held {
                clip.clear();
            }
            // Whisper reads 30 second windows, so end a longer take there.
            if clip.len() >= 28 * RATE as usize {
                done = true;
                vad.active = false;
            }
            if done {
                let pcm = std::mem::replace(&mut clip, Zeroizing::new(Vec::new()));
                if audible(&pcm) {
                    let (hear, send, pending) = (hear.clone(), send.clone(), pending.clone());
                    pending.fetch_add(1, Ordering::Relaxed);
                    std::thread::spawn(move || {
                        let text = hear(&pcm);
                        pending.fetch_sub(1, Ordering::Relaxed);
                        match text {
                            Ok(t) if t.is_empty() => {}
                            Ok(t) => send(Event::Heard(t)),
                            Err(e) => send(Event::Error(e)),
                        }
                    });
                }
            }
        }
        if hush {
            player.stop();
            turn += 1;
            making = 0;
            maker.latest.store(turn, Ordering::Relaxed);
        }
        let playing = player.playing();
        let now = if held || vad.active {
            State::Hearing
        } else if playing {
            State::Speaking
        } else if pending.load(Ordering::Relaxed) > 0 {
            State::Decoding
        } else if ready {
            State::Ready
        } else {
            State::Loading
        };
        let loud = if playing { player.level() } else { heard };
        shared
            .level
            .store((loud / 6.).min(1000.) as u32, Ordering::Relaxed);
        shared.state.store(now as u8, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn level(frame: &[i16]) -> f32 {
    let sum: f64 = frame.iter().map(|&s| f64::from(s).powi(2)).sum();
    (sum / frame.len().max(1) as f64).sqrt() as f32
}

// Whisper invents words for silence, so a clip needs half a second of recording
// and some sound in it.
fn audible(pcm: &[i16]) -> bool {
    pcm.len() >= RATE as usize / 2 && pcm.chunks(FRAME).any(|f| level(f) > 150.)
}

#[derive(PartialEq, Debug)]
enum Edge {
    None,
    Start,
    End,
}
// Decides when someone starts and stops talking from the loudness of 20 ms
// frames. It learns the room's noise floor and how loudly the microphone picks
// up our own spoken reply.
// shortcut: no echo cancellation, so on loud speakers interrupting takes a
// raised voice; use WASAPI's communications stream if that is not enough.
struct Vad {
    floor: f32,
    echo: f32,
    learned: u32,
    loud: u32,
    quiet: u32,
    active: bool,
}
impl Default for Vad {
    fn default() -> Self {
        Self {
            floor: 100.,
            echo: 0.,
            learned: 0,
            loud: 0,
            quiet: 0,
            active: false,
        }
    }
}
impl Vad {
    fn push(&mut self, level: f32, speaking: bool) -> Edge {
        let room = (self.floor * 3.).max(250.);
        if self.active {
            self.quiet = if level > room * 0.6 {
                0
            } else {
                self.quiet + 1
            };
            if self.quiet < 32 {
                return Edge::None;
            }
            self.active = false;
            return Edge::End;
        }
        let learning = speaking && self.learned < 25;
        let limit = if speaking {
            room.max(self.echo * 2.)
        } else {
            room
        };
        if level > limit && !learning {
            self.loud += 1;
            if self.loud >= if speaking { 12 } else { 5 } {
                self.loud = 0;
                self.quiet = 0;
                self.active = true;
                return Edge::Start;
            }
            // A steady new noise must not lock the detector open forever.
            self.floor += (level - self.floor) * 0.002;
            return Edge::None;
        }
        self.loud = 0;
        if speaking {
            self.learned += 1;
            self.echo = level.max(self.echo * 0.995);
        } else {
            let rate = if level < self.floor { 0.2 } else { 0.02 };
            self.floor += (level - self.floor) * rate;
        }
        Edge::None
    }
}

// Turns text into speech on its own thread, so the call keeps listening.
type Made = Result<Option<(u64, Vec<i16>)>, String>;
struct Maker {
    tx: mpsc::Sender<(u64, String, usize)>,
    rx: mpsc::Receiver<Made>,
    latest: Arc<AtomicU64>,
}
impl Maker {
    fn start(runtime: PathBuf, model: PathBuf) -> Self {
        let (tx, jobs) = mpsc::channel::<(u64, String, usize)>();
        let (out, rx) = mpsc::channel();
        let latest = Arc::new(AtomicU64::new(0));
        let current = latest.clone();
        std::thread::spawn(move || {
            let result = (|| {
                // Load right away: the call shows it is connecting until then.
                let mut speech = Speech::open(&runtime, &model, false)?;
                let _ = out.send(Ok(None));
                for (turn, text, voice) in jobs {
                    if turn != current.load(Ordering::Relaxed) {
                        continue;
                    }
                    let voice = &VOICES[voice.min(VOICES.len() - 1)];
                    if voice.british != speech.british {
                        speech = Speech::open(&runtime, &model, voice.british)?;
                    }
                    let pcm = speech.make(&text, voice.id)?;
                    if out.send(Ok(Some((turn, pcm)))).is_err() {
                        break;
                    }
                }
                Ok(())
            })();
            if let Err(e) = result {
                let _ = out.send(Err(e));
            }
        });
        Self { tx, rx, latest }
    }
}
struct Speech {
    handle: *const c_void,
    british: bool,
}
impl Speech {
    fn open(runtime: &Path, model: &Path, british: bool) -> Result<Self, String> {
        static LOADED: OnceLock<bool> = OnceLock::new();
        let wide: Vec<u16> = runtime.as_os_str().encode_wide().chain([0]).collect();
        if !LOADED.get_or_init(|| unsafe { speech_init(wide.as_ptr()) }) {
            return Err("Voice files are missing or damaged. Reinstall the app.".into());
        }
        let dir = CString::new(model.to_string_lossy().as_bytes()).unwrap();
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2);
        let handle = unsafe { speech_open(dir.as_ptr(), british, threads.clamp(2, 8) as i32) };
        if handle.is_null() {
            return Err("The voice model could not be loaded.".into());
        }
        Ok(Self { handle, british })
    }
    fn make(&self, text: &str, voice: i32) -> Result<Vec<i16>, String> {
        extern "C" fn collect(arg: *mut c_void, samples: *const f32, n: i32) {
            if n > 0 {
                let out = unsafe { &mut *arg.cast::<Vec<i16>>() };
                let samples = unsafe { std::slice::from_raw_parts(samples, n as usize) };
                out.extend(samples.iter().map(|s| (s * 32767.) as i16));
            }
        }
        let mut pcm = Vec::<i16>::new();
        let text = CString::new(text.replace('\0', "")).unwrap();
        let rate = unsafe {
            speech_make(
                self.handle,
                text.as_ptr(),
                voice,
                collect,
                (&raw mut pcm).cast(),
            )
        };
        // Text with nothing to pronounce makes no audio.
        if rate != 0 && rate != SPOKEN_RATE as i32 {
            return Err("The voice model does not match this version of the app.".into());
        }
        Ok(pcm)
    }
}
impl Drop for Speech {
    fn drop(&mut self) {
        unsafe { speech_close(self.handle) };
    }
}

fn format(rate: u32) -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: 1, // PCM
        nChannels: 1,
        nSamplesPerSec: rate,
        nAvgBytesPerSec: rate * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    }
}
// The driver sets the flag from another thread.
fn finished(head: &WAVEHDR) -> bool {
    let flags = unsafe { (&raw const head.dwFlags).read_volatile() };
    fence(Ordering::Acquire);
    flags & WHDR_DONE != 0
}
const HEAD: u32 = size_of::<WAVEHDR>() as u32;

// The default speakers. Queued in short pieces so its loudness can be followed.
struct Player {
    handle: HWAVEOUT,
    queue: VecDeque<(Box<WAVEHDR>, Box<[i16]>, f32)>,
}
impl Player {
    fn open() -> Result<Self, String> {
        let mut handle = std::ptr::null_mut();
        if unsafe { waveOutOpen(&mut handle, WAVE_MAPPER, &format(SPOKEN_RATE), 0, 0, 0) } != 0 {
            return Err("No speakers or headphones available.".into());
        }
        Ok(Self {
            handle,
            queue: VecDeque::new(),
        })
    }
    fn play(&mut self, pcm: &[i16]) -> Result<(), String> {
        for part in pcm.chunks(SPOKEN_RATE as usize / 25) {
            let mut data: Box<[i16]> = part.into();
            let mut head = Box::new(WAVEHDR {
                lpData: data.as_mut_ptr().cast(),
                dwBufferLength: (data.len() * 2) as u32,
                ..Default::default()
            });
            let failed = unsafe {
                waveOutPrepareHeader(self.handle, &mut *head, HEAD) != 0
                    || waveOutWrite(self.handle, &mut *head, HEAD) != 0
            };
            if failed {
                return Err("The speakers were disconnected.".into());
            }
            self.queue.push_back((head, data, level(part)));
        }
        Ok(())
    }
    fn reap(&mut self) {
        while self.queue.front().is_some_and(|(h, ..)| finished(h)) {
            let (mut head, ..) = self.queue.pop_front().unwrap();
            unsafe { waveOutUnprepareHeader(self.handle, &mut *head, HEAD) };
        }
    }
    fn stop(&mut self) {
        unsafe { waveOutReset(self.handle) };
        self.reap();
    }
    fn playing(&self) -> bool {
        !self.queue.is_empty()
    }
    fn level(&self) -> f32 {
        self.queue.front().map_or(0., |(_, _, l)| *l)
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
        unsafe { waveOutClose(self.handle) };
    }
}

// The default microphone as 16 kHz mono frames. Windows converts the format.
struct Mic {
    handle: HWAVEIN,
    // Boxed because the driver keeps pointers to both until the device closes.
    buffers: Vec<(Box<WAVEHDR>, Box<[i16; FRAME]>)>,
    next: usize,
}
impl Mic {
    fn open() -> Result<Self, String> {
        let mut handle = std::ptr::null_mut();
        if unsafe { waveInOpen(&mut handle, WAVE_MAPPER, &format(RATE), 0, 0, 0) } != 0 {
            return Err(
                "No microphone available. Connect one and allow desktop apps to use it in \
                 Windows Settings, Privacy, Microphone."
                    .into(),
            );
        }
        let mut mic = Self {
            handle,
            buffers: Vec::new(),
            next: 0,
        };
        for _ in 0..100 {
            let mut data = Box::new([0i16; FRAME]);
            let mut head = Box::new(WAVEHDR {
                lpData: data.as_mut_ptr().cast(),
                dwBufferLength: (FRAME * 2) as u32,
                ..Default::default()
            });
            unsafe {
                waveInPrepareHeader(handle, &mut *head, HEAD);
                waveInAddBuffer(handle, &mut *head, HEAD);
            }
            mic.buffers.push((head, data));
        }
        if unsafe { waveInStart(handle) } != 0 {
            return Err("The microphone could not be started.".into());
        }
        Ok(mic)
    }
    // Frames recorded since the last call, oldest first.
    fn frames(&mut self) -> Result<Vec<Zeroizing<Vec<i16>>>, String> {
        let mut out = Vec::new();
        for _ in 0..self.buffers.len() {
            let (head, data) = &mut self.buffers[self.next];
            if !finished(head) {
                break;
            }
            let n = head.dwBytesRecorded as usize / 2;
            out.push(Zeroizing::new(data[..n.min(FRAME)].to_vec()));
            if unsafe { waveInAddBuffer(self.handle, &mut **head, HEAD) } != 0 {
                return Err("The microphone was disconnected.".into());
            }
            self.next = (self.next + 1) % self.buffers.len();
        }
        Ok(out)
    }
}
impl Drop for Mic {
    fn drop(&mut self) {
        unsafe {
            waveInReset(self.handle);
            for (head, data) in &mut self.buffers {
                waveInUnprepareHeader(self.handle, &mut **head, HEAD);
                data.fill(0);
            }
            waveInClose(self.handle);
        }
    }
}

// whisper.cpp ships its own ggml build, which cannot share a process with
// llama.cpp's, so it runs as a hidden child. Audio goes in through a pipe.
fn transcribe(exe: &Path, model: &Path, pcm: &[i16]) -> Result<String, String> {
    let fail = |e: std::io::Error| format!("Speech recognition failed: {e}");
    let mut child = Command::new(exe)
        .arg("-m")
        .arg(model)
        // Encoding only as much audio as there is makes short turns much faster.
        .args(["-ac", &(pcm.len() / FRAME + 128).min(1500).to_string()])
        .args([
            "-t", "6", "-nt", "-np", "-sns", "-otxt", "-of", "-", "-f", "-",
        ])
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(fail)?;
    let sent = child.stdin.take().unwrap().write_all(&wav(pcm));
    let out = child.wait_with_output().map_err(fail)?;
    sent.map_err(fail)?;
    if !out.status.success() {
        return Err("Speech recognition failed. Reinstall the speech model.".into());
    }
    Ok(clean(&String::from_utf8_lossy(&out.stdout)))
}
fn wav(pcm: &[i16]) -> Zeroizing<Vec<u8>> {
    let bytes = (pcm.len() * 2) as u32;
    let mut w = Zeroizing::new(Vec::with_capacity(44 + pcm.len() * 2));
    w.extend(b"RIFF");
    w.extend((36 + bytes).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend([1, 0, 1, 0]);
    w.extend(RATE.to_le_bytes());
    w.extend((RATE * 2).to_le_bytes());
    w.extend([2, 0, 16, 0]);
    w.extend(b"data");
    w.extend(bytes.to_le_bytes());
    w.extend(pcm.iter().flat_map(|s| s.to_le_bytes()));
    w
}
// Drop whisper's notes about sounds, such as [BLANK_AUDIO] or (coughing).
fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for ch in text.chars() {
        match ch {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.chars().any(char::is_alphanumeric) {
        out
    } else {
        String::new()
    }
}

/// The next part of a streaming answer that is ready to be spoken, and the
/// offset to continue from. Waits for whole sentences until `done`, and leaves
/// out code blocks, formatting marks and tool calls.
pub fn speakable(answer: &str, from: usize, done: bool) -> (String, usize) {
    let text = answer.split("<tool_call>").next().unwrap_or("");
    let Some(rest) = text.get(from..) else {
        return (String::new(), from);
    };
    let end = if done {
        rest.len()
    } else {
        let stop = [". ", "! ", "? ", ": ", "\n"]
            .iter()
            .filter_map(|p| rest.rfind(p).map(|i| i + p.len()))
            .max();
        match stop {
            Some(n) => n,
            None => return (String::new(), from),
        }
    };
    let mut code = text[..from].matches("```").count() % 2 == 1;
    let mut out = String::new();
    for part in rest[..end].split("```") {
        if !code {
            // Formatting marks and emoji are not for reading aloud.
            out.extend(part.chars().filter(|&c| {
                !matches!(c, '*' | '#' | '`' | '|') && (c < '\u{2190}' || c.is_alphanumeric())
            }));
        }
        code = !code;
    }
    (out.trim().to_string(), from + end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speaks_whole_sentences_without_code() {
        let a = "**Hi** there. Run `x`";
        assert_eq!(speakable(a, 0, false), ("Hi there.".into(), 14));
        assert_eq!(speakable(a, 14, false), (String::new(), 14));
        assert_eq!(speakable(a, 14, true), ("Run x".into(), a.len()));
        let a = "See:\n```rust\nlet a = 1;\nlet b = 2;\n```\nDone. ";
        let (first, at) = speakable(&a[..25], 0, false);
        assert_eq!(first, "See:");
        assert_eq!(speakable(a, at, false).0, "Done.");
        assert_eq!(speakable("It’s fun 🎉", 0, true).0, "It’s fun");
        assert_eq!(speakable("Look. <tool_call>{\"a. b\"}", 0, true).0, "Look.");
    }

    #[test]
    fn ignores_sound_notes() {
        assert_eq!(clean(" [BLANK_AUDIO]\n"), "");
        assert_eq!(clean("(coughs) ..."), "");
        assert_eq!(clean("\n Hello (laughs)\n there. "), "Hello there.");
    }

    #[test]
    fn detects_speech_and_ignores_its_own_echo() {
        let mut v = Vad::default();
        let mut feed = |level, n, speaking| -> Vec<Edge> {
            (0..n)
                .map(|_| v.push(level, speaking))
                .filter(|e| *e != Edge::None)
                .collect()
        };
        assert!(feed(80., 100, false).is_empty(), "room noise");
        assert!(feed(3000., 3, false).is_empty(), "a click");
        assert_eq!(feed(2000., 50, false), [Edge::Start]);
        assert!(feed(80., 30, false).is_empty(), "a short pause");
        assert_eq!(feed(80., 40, false), [Edge::End]);
        assert!(feed(900., 200, true).is_empty(), "our own voice");
        assert_eq!(feed(2500., 30, true), [Edge::Start], "talking over it");
    }

    #[test]
    fn skips_silent_clips() {
        assert!(!audible(&[20; 16000]));
        assert!(!audible(&[2000; 100]));
        assert!(audible(&[2000; 16000]));
    }

    #[test]
    #[ignore = "Uses the speakers and the installed speech models"]
    fn speak_and_transcribe() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let models = root.join("models");
        let now = std::time::Instant::now();
        let mut speech = Speech::open(
            &root.join("runtime/voice"),
            &models.join(crate::catalog::VOICE_DIR),
            false,
        )
        .unwrap();
        println!("voice model loaded in {:?}", now.elapsed());
        for v in &VOICES {
            if v.british != speech.british {
                speech = Speech::open(
                    &root.join("runtime/voice"),
                    &models.join(crate::catalog::VOICE_DIR),
                    v.british,
                )
                .unwrap();
            }
            let now = std::time::Instant::now();
            let pcm = speech
                .make(
                    "What is the capital of France, and how many people live there?",
                    v.id,
                )
                .unwrap();
            let made = now.elapsed();
            // Every voice must be intelligible: play it to the recognizer at 16 kHz.
            let pcm: Vec<i16> = (0..pcm.len() * 2 / 3).map(|i| pcm[i * 3 / 2]).collect();
            let now = std::time::Instant::now();
            let text = transcribe(
                &root.join("runtime/whisper/whisper-cli.exe"),
                &models.join(crate::catalog::SPEECH_FILE),
                &pcm,
            )
            .unwrap();
            println!(
                "{:9} {:.1}s of audio in {made:?}, heard in {:?}: {text}",
                v.name,
                pcm.len() as f32 / RATE as f32,
                now.elapsed()
            );
            assert!(text.to_lowercase().contains("capital of france"));
        }
        let long = "words without any pause ".repeat(120);
        for odd in [
            "",
            "—",
            "你好",
            "Emancipated runs llama.cpp, kubectl & Qwen3!",
            &long,
        ] {
            let now = std::time::Instant::now();
            let n = speech.make(odd, 3).unwrap().len();
            println!("odd text, {n} samples in {:?}", now.elapsed());
        }
        drop(speech);

        let voice = Voice::start(root, &models, Mode::SpeakOnly, || {});
        let wait = |state, what: &str| {
            let now = std::time::Instant::now();
            while voice.state() != state {
                if let Ok(Event::Error(e)) = voice.events.try_recv() {
                    panic!("{e}");
                }
                assert!(now.elapsed() < Duration::from_secs(8), "{what}");
                std::thread::sleep(Duration::from_millis(2));
            }
            println!("{what} after {:?}", now.elapsed());
        };
        voice.say("Hey, what's on your mind? This part is cut off.", 0);
        wait(State::Speaking, "speaking");
        std::thread::sleep(Duration::from_millis(900));
        voice.hush();
        wait(State::Ready, "silent");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(voice.state(), State::Ready);
    }
}
