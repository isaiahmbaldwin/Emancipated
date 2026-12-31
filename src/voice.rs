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
    fn speech_open(
        dir: *const c_char,
        more: *const c_char,
        british: bool,
        threads: i32,
    ) -> *const c_void;
    fn speech_close(handle: *const c_void);
    fn speech_make(
        handle: *const c_void,
        text: *const c_char,
        voice: i32,
        sink: extern "C" fn(*mut c_void, *const f32, i32),
        arg: *mut c_void,
    ) -> i32;
    fn ear_open() -> *mut c_void;
    fn ear_read(
        ear: *mut c_void,
        sink: extern "C" fn(*mut c_void, *const i16, i32),
        arg: *mut c_void,
    ) -> bool;
    fn ear_close(ear: *mut c_void);
}

const RATE: u32 = 16000;
const FRAME: usize = RATE as usize / 50; // 20 ms
const PREROLL: usize = 30; // frames kept from before speech was noticed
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
    persona("Charlotte", "Polished, British", 22),
    persona("George", "Mature, British", 26),
];

pub enum Event {
    Heard(String),
    // The user took over from the spoken reply, which is silent now. Carries how
    // many bytes of the text given to `say` were never spoken.
    Barge(usize),
    // Dictation is over and everything heard has been delivered.
    Done,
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
    // Hands-free, but only listens: speech for a text box or Freebird.
    Dictate,
    Freebird,
    Conversation,
    // Speaks without opening the microphone, for voice previews.
    SpeakOnly,
}
enum Cmd {
    Say(String, usize),
    Hush,
    Hold(bool),
    Mute(bool),
    Finish,
}
#[derive(Default)]
struct Shared {
    closing: AtomicBool,
    partial: std::sync::Mutex<String>,
    state: AtomicU8,
    // Loudness of the microphone or the spoken reply, 0 to 1000.
    level: AtomicU32,
}
/// A running call. Dropping it closes the microphone and stops speech.
pub struct Voice {
    tx: mpsc::Sender<Cmd>,
    pub events: mpsc::Receiver<Event>,
    shared: Arc<Shared>,
    conversation: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Voice {
    fn drop(&mut self) {
        // Do not hand a new conversation the device while the old one is opening
        // or still collecting packets. Decoding work does not own the device.
        if let Some(worker) = self.conversation.take() {
            self.shared.closing.store(true, Ordering::Release);
            let _ = worker.join();
        }
    }
}
impl Voice {
    pub fn partial(&self) -> String {
        self.shared.partial.lock().unwrap().clone()
    }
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
        let worker = std::thread::spawn(move || {
            let repaint = wake.clone();
            let send = move |e| {
                let _ = out.send(e);
                wake();
            };
            let hear: Hear = Arc::new(move |pcm, wanted| {
                if matches!(mode, Mode::Freebird | Mode::Conversation)
                    && pcm.len() <= RATE as usize * 5
                    && std::thread::available_parallelism().is_ok_and(|n| n.get() >= 12)
                {
                    decode_speech(&exe, &whisper, pcm, wanted, false, "4")
                } else {
                    transcribe(&exe, &whisper, pcm, wanted)
                }
            });
            let maker = Maker::start(
                runtime,
                (!matches!(mode, Mode::Dictate | Mode::Freebird | Mode::Conversation))
                    .then_some(kokoro),
            );
            if let Err(e) = session(mode, cmds, &status, hear, maker, send.clone(), repaint) {
                send(Event::Error(e));
            }
        });
        Self {
            tx,
            events,
            shared,
            conversation: (mode == Mode::Conversation).then_some(worker),
        }
    }
    pub fn say(&self, text: &str, voice: usize) {
        // One sentence at a time, so the first is heard while the next is made.
        let mut from = 0;
        for (i, _) in text.match_indices([' ', '\n']) {
            if i - from > 24 && text[..i].ends_with(['.', '!', '?', ':', '\n']) {
                let _ = self.tx.send(Cmd::Say(text[from..=i].into(), voice));
                from = i + 1;
            }
        }
        if from < text.len() {
            let _ = self.tx.send(Cmd::Say(text[from..].into(), voice));
        }
    }
    pub fn hush(&self) {
        let _ = self.tx.send(Cmd::Hush);
    }
    /// Push-to-talk: record while held.
    pub fn hold(&self, down: bool) {
        let _ = self.tx.send(Cmd::Hold(down));
    }
    /// Dictation: deliver what was said so far, then `Event::Done`.
    pub fn finish(&self) {
        let _ = self.tx.send(Cmd::Finish);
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

type Hear = Arc<dyn Fn(&[i16], &dyn Fn() -> bool) -> Result<Option<String>, String> + Send + Sync>;
// A pause in someone's speech, transcribed while waiting to see if they go on.
struct Guess {
    text: mpsc::Receiver<Result<Option<String>, String>>,
    got: Option<String>,
}
fn session(
    mode: Mode,
    cmds: mpsc::Receiver<Cmd>,
    shared: &Shared,
    hear: Hear,
    maker: Maker,
    send: impl Fn(Event) + Send + Clone + 'static,
    repaint: impl Fn(),
) -> Result<(), String> {
    let mut player = Player::open(mode != Mode::Conversation)?;
    if shared.closing.load(Ordering::Acquire) {
        return Ok(());
    }
    let mut mic = if mode == Mode::SpeakOnly {
        None
    } else {
        Some(Ear::open()?)
    };
    let free = matches!(
        mode,
        Mode::HandsFree | Mode::Dictate | Mode::Freebird | Mode::Conversation
    );
    let mut vad = Vad::default();
    if matches!(mode, Mode::Freebird | Mode::Conversation) {
        vad.lull = 6;
    }
    let mut clip = Zeroizing::new(Vec::<i16>::new());
    let pending = Arc::new(AtomicUsize::new(0));
    let current = Arc::new(AtomicU64::new(0)); // the newest guess
    // At most one speculative decode. Its text is display-only. The final VAD
    // decode supersedes it, so overlapping previews cannot duplicate commands.
    let mut preview: Option<(u64, mpsc::Receiver<Option<String>>)> = None;
    let mut sampled = 0usize;
    let mut guess: Option<Guess> = None;
    let mut last: Option<std::thread::JoinHandle<()>> = None;
    let mut ready = matches!(mode, Mode::Dictate | Mode::Freebird | Mode::Conversation);
    let mut turn = 0; // speech made for an earlier turn is thrown away
    let (mut held, mut muted, mut finishing) = (false, false, false);
    let mut tail = 0; // frames still recorded after push-to-talk is released
    let mut echo = 0; // frames for which speakers may still be sounding
    let mut heard = 0.;
    loop {
        if shared.closing.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut hush = false;
        loop {
            match cmds.try_recv() {
                Ok(Cmd::Say(text, voice)) => {
                    if hush {
                        player.stop();
                        turn += 1;
                        hush = false;
                    }
                    player.unsaid.push_back(text.len());
                    maker.latest.store(turn, Ordering::Relaxed);
                    let _ = maker.tx.send((turn, text, voice));
                }
                Ok(Cmd::Hush) => hush = true,
                Ok(Cmd::Mute(on)) => {
                    muted = on;
                    current.fetch_add(1, Ordering::Relaxed);
                    preview = None;
                    sampled = 0;
                    shared.partial.lock().unwrap().clear();
                    vad.rest();
                    guess = None;
                    clip.clear();
                    player.pause(false);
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
                Ok(Cmd::Finish) => finishing = true,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => return Ok(()),
            }
        }
        while let Ok(made) = maker.rx.try_recv() {
            match made? {
                None => ready = true,
                Some((t, pcm)) if t == turn && !hush => {
                    player.play(&pcm)?;
                }
                Some(_) => {}
            }
        }
        player.reap();
        let mut done = false;
        for frame in mic.as_mut().map_or(Ok(Vec::new()), Ear::frames)? {
            if muted {
                heard = 0.;
                continue;
            }
            echo = if player.playing() {
                15
            } else {
                echo - i32::from(echo > 0)
            };
            heard = level(&frame);
            clip.extend_from_slice(&frame);
            if free {
                match vad.push(heard, echo > 0) {
                    // Go quiet at once. If it really is the user, it stays loud.
                    Edge::Probe | Edge::Start => player.pause(true),
                    Edge::Resume => player.pause(false),
                    Edge::Lull if audible(&clip) => {
                        let id = current.fetch_add(1, Ordering::Relaxed) + 1;
                        let (tx, text) = mpsc::channel();
                        let (hear, current, pcm) = (hear.clone(), current.clone(), clip.clone());
                        std::thread::spawn(move || {
                            let _ = tx.send(hear(&pcm, &|| current.load(Ordering::Relaxed) == id));
                        });
                        guess = Some(Guess { text, got: None });
                    }
                    Edge::Lull => {}
                    Edge::Again => {
                        current.fetch_add(1, Ordering::Relaxed);
                        guess = None;
                    }
                    Edge::None => {}
                }
                if !vad.busy() {
                    let extra = clip.len().saturating_sub(PREROLL * FRAME);
                    clip.drain(..extra);
                }
            } else if tail > 0 {
                tail -= 1;
                done = tail == 0;
            } else if !held {
                clip.clear();
            }
        }
        if !vad.active || muted || vad.quiet >= vad.lull || finishing {
            if preview.take().is_some() && guess.is_none() {
                current.fetch_add(1, Ordering::Relaxed);
            }
            sampled = 0;
            shared.partial.lock().unwrap().clear();
        } else if !matches!(mode, Mode::Conversation | Mode::Freebird)
            && free
            && guess.is_none()
            && pending.load(Ordering::Relaxed) == 0
        {
            if let Some((epoch, rx)) = &preview
                && let Ok(value) = rx.try_recv()
            {
                if *epoch == current.load(Ordering::Relaxed)
                    && let Some(text) = value
                {
                    *shared.partial.lock().unwrap() = text;
                }
                preview = None;
            }
            // Freebird never displays partial transcripts. Reserve its CPU time
            // for the cancellable decode started at the first pause.
            let interval = RATE as usize * 2;
            if preview.is_none() && clip.len() >= sampled + interval {
                sampled = clip.len();
                let pcm =
                    Zeroizing::new(clip[clip.len().saturating_sub(RATE as usize * 5)..].to_vec());
                let (tx, rx) = mpsc::channel();
                let epoch = current.load(Ordering::Relaxed);
                let (hear, token) = (hear.clone(), current.clone());
                preview = Some((epoch, rx));
                std::thread::spawn(move || {
                    let _ = tx.send(
                        hear(&pcm, &|| token.load(Ordering::Relaxed) == epoch)
                            .ok()
                            .flatten(),
                    );
                });
            }
        }
        if let Some(g) = &mut guess
            && let Ok(text) = g.text.try_recv()
        {
            g.got = text?;
        }
        // Their turn is over once the pause is longer than the words call for.
        let words = guess.as_ref().and_then(|g| g.got.as_deref());
        if vad.active && words.is_some_and(|w| vad.quiet >= patience(w, mode)) {
            let words = guess.take().unwrap().got.unwrap();
            vad.rest();
            clip.clear();
            // "Mm-hmm" is listening, not interrupting: carry on talking.
            if words.is_empty() || player.left() > 25 && nod(&words) {
                player.pause(false);
            } else {
                if mode == Mode::HandsFree {
                    send(Event::Barge(player.unsaid.iter().sum()));
                    hush = true;
                }
                send(Event::Heard(words));
            }
        } else if vad.active && vad.quiet > 100 && guess.is_none() {
            // A pause after nothing worth transcribing.
            vad.rest();
            player.pause(false);
        }
        // Whisper reads 30 second windows, so end a longer take there.
        done |= clip.len() >= 28 * RATE as usize || finishing;
        if done {
            if free {
                current.fetch_add(1, Ordering::Relaxed);
                guess = None;
                hush |= mode == Mode::HandsFree;
            }
            let spoke = !free || vad.active;
            vad.rest();
            let pcm = std::mem::replace(&mut clip, Zeroizing::new(Vec::new()));
            if spoke && audible(&pcm) {
                let (hear, send, pending) = (hear.clone(), send.clone(), pending.clone());
                pending.fetch_add(1, Ordering::Relaxed);
                let before = last.take();
                last = Some(std::thread::spawn(move || {
                    let text = hear(&pcm, &|| true);
                    // Keep long speech in order.
                    if let Some(b) = before {
                        let _ = b.join();
                    }
                    match text {
                        Ok(Some(t)) if !t.is_empty() => send(Event::Heard(t)),
                        Ok(_) => {}
                        Err(e) => send(Event::Error(e)),
                    }
                    pending.fetch_sub(1, Ordering::Relaxed);
                }));
            }
        }
        if finishing {
            if let Some(l) = last {
                shared.state.store(State::Decoding as u8, Ordering::Relaxed);
                let _ = l.join();
            }
            send(Event::Done);
            return Ok(());
        }
        if hush {
            player.stop();
            turn += 1;
            maker.latest.store(turn, Ordering::Relaxed);
        }
        maker.hold.store(vad.active, Ordering::Relaxed);
        let playing = player.playing();
        #[cfg(test)]
        LEAK.store(
            if playing {
                player.level() as u32 / 3
            } else {
                0
            },
            Ordering::Relaxed,
        );
        let now = if held || vad.active && vad.quiet < vad.lull {
            State::Hearing
        } else if playing {
            State::Speaking
        } else if vad.active || pending.load(Ordering::Relaxed) > 0 {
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
        let previous = shared.state.swap(now as u8, Ordering::Relaxed);
        if previous != now as u8 && matches!(mode, Mode::Freebird | Mode::Conversation) {
            // Signal transitions immediately without waking the UI on each audio packet.
            repaint();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
// How many quiet frames end a turn after these words. People pause to think in
// the middle of a sentence, but want an answer right after a finished one.
fn patience(words: &str, mode: Mode) -> u32 {
    const OPEN: [&str; 26] = [
        "and", "but", "so", "or", "because", "um", "uh", "like", "the", "a", "an", "to", "of",
        "in", "for", "with", "if", "then", "my", "your", "is", "are", "that", "i", "well", "when",
    ];
    let end = words.trim_end_matches(|c: char| !c.is_alphanumeric());
    let word = end.rsplit(' ').next().unwrap_or("").to_lowercase();
    if words.ends_with(['-', ',', '…']) || words.ends_with("...") || OPEN.contains(&&*word) {
        65
    } else if matches!(mode, Mode::Freebird | Mode::Conversation)
        && words.ends_with(['.', '!', '?'])
    {
        21
    } else if matches!(mode, Mode::Dictate | Mode::Freebird | Mode::Conversation) {
        30
    } else {
        18
    }
}
fn nod(words: &str) -> bool {
    let w = words.to_lowercase().replace(['-', ',', '.', '!'], " ");
    let nods = [
        "yeah", "yep", "uh", "huh", "mm", "hmm", "mhm", "hm", "okay", "ok", "right", "sure", "wow",
        "oh", "cool", "nice", "mmhmm",
    ];
    w.split_whitespace().count() < 4 && w.split_whitespace().all(|w| nods.contains(&w))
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

const LULL: u32 = 9;
#[derive(PartialEq, Debug)]
enum Edge {
    None,
    // Something was heard over our own voice: go quiet and listen.
    Probe,
    // It was only our echo.
    Resume,
    Start,
    // A short pause, which may be the end.
    Lull,
    // They carried on after a lull.
    Again,
}
// Follows someone's speech from the loudness of 20 ms frames. It learns the
// room's noise floor and how loudly the microphone picks up our spoken reply.
struct Vad {
    lull: u32,
    floor: f32,
    echo: f32,
    // How far above the echo a sound must be. Grows with every false alarm.
    wary: f32,
    learned: u32,
    loud: u32,
    quiet: u32,
    probe: u32,
    active: bool,
}
impl Default for Vad {
    fn default() -> Self {
        Self {
            lull: LULL,
            floor: 100.,
            echo: 0.,
            wary: 1.4,
            learned: 0,
            loud: 0,
            quiet: 0,
            probe: 0,
            active: false,
        }
    }
}
impl Vad {
    fn rest(&mut self) {
        (self.loud, self.quiet, self.probe, self.active) = (0, 0, 0, false);
    }
    // The recording is part of what someone may be saying.
    fn busy(&self) -> bool {
        self.active || self.probe > 0
    }
    fn push(&mut self, level: f32, speaking: bool) -> Edge {
        let room = (self.floor * 3.).max(250.);
        if self.active {
            if level <= room * 0.6 {
                self.loud = 0;
                self.quiet += 1;
                return if self.quiet == self.lull {
                    Edge::Lull
                } else {
                    Edge::None
                };
            }
            self.loud += 1;
            // A click or a breath is not more speech.
            if self.loud < 3 {
                return Edge::None;
            }
            let again = self.quiet >= self.lull;
            self.quiet = 0;
            return if again { Edge::Again } else { Edge::None };
        }
        if self.probe > 0 {
            self.probe += 1;
            // Our own voice takes a moment to die away.
            if self.probe > 9 && level > room {
                self.loud += 1;
            }
            if self.loud >= 4 {
                self.rest();
                self.active = true;
                return Edge::Start;
            }
            if self.probe > 22 {
                self.rest();
                self.wary = (self.wary * 1.3).min(4.);
                return Edge::Resume;
            }
            return Edge::None;
        }
        let learning = speaking && self.learned < 10;
        let limit = if speaking {
            room.max(self.echo * self.wary)
        } else {
            room
        };
        if level > limit && !learning {
            self.loud += 1;
            if speaking && self.loud >= 4 {
                self.loud = 0;
                self.probe = 1;
                return Edge::Probe;
            }
            if self.loud >= 5 {
                self.rest();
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
    // Someone is talking: leave the processor to recognizing them.
    hold: Arc<AtomicBool>,
}
impl Maker {
    fn start(runtime: PathBuf, model: Option<PathBuf>) -> Self {
        let (tx, jobs) = mpsc::channel::<(u64, String, usize)>();
        let (out, rx) = mpsc::channel();
        let latest = Arc::new(AtomicU64::new(0));
        let current = latest.clone();
        let hold = Arc::new(AtomicBool::new(false));
        let wait = hold.clone();
        std::thread::spawn(move || {
            let Some(model) = model else { return };
            let result = (|| {
                // Load right away: the call shows it is connecting until then.
                let mut speech = Speech::open(&runtime, &model, false)?;
                let _ = out.send(Ok(None));
                for (turn, text, voice) in jobs {
                    while wait.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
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
        Self {
            tx,
            rx,
            latest,
            hold,
        }
    }
}
// The voice silently skips every word that is not in its list, so unknown ones
// are taken apart into words it does know.
type Words = std::collections::HashSet<String>;

// The list has almost no words in 's, such as "what's". This writes them.
fn endings(list: &str) -> String {
    let mut out = String::new();
    for line in list.lines() {
        let Some((word, sounds)) = line.split_once(' ') else {
            continue;
        };
        if word.len() < 2 || !word.chars().all(char::is_alphabetic) {
            continue;
        }
        let end = match sounds.chars().last() {
            Some('s' | 'z' | 'ʃ' | 'ʒ' | 'ʧ' | 'ʤ') => "ᵻ z",
            Some('p' | 't' | 'k' | 'f' | 'θ') => "s",
            _ => "z",
        };
        out.push_str(&format!("{word}'s {sounds} {end}\n"));
    }
    out
}
fn count(n: u64) -> String {
    const ONES: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    let and = |n: u64, unit: &str, size: u64| {
        let rest = if !n.is_multiple_of(size) {
            count(n % size)
        } else {
            String::new()
        };
        format!("{} {unit} {rest}", count(n / size))
            .trim()
            .to_string()
    };
    match n {
        0..20 => ONES[n as usize].into(),
        20..100 if n.is_multiple_of(10) => TENS[n as usize / 10 - 2].into(),
        20..100 => format!("{} {}", TENS[n as usize / 10 - 2], ONES[n as usize % 10]),
        100..1000 => and(n, "hundred", 100),
        1000..1_000_000 => and(n, "thousand", 1000),
        1_000_000..1_000_000_000 => and(n, "million", 1_000_000),
        _ => and(n, "billion", 1_000_000_000),
    }
}
// A number as it is written: 1,250 or 3.5 or 2026.
fn number(s: &str) -> Option<String> {
    let plain = s.replace(',', "");
    let (whole, part) = plain.split_once('.').unwrap_or((&plain, ""));
    let n: u64 = whole.parse().ok()?;
    let digits = |s: &str| {
        let d = s
            .bytes()
            .map(|b| count(u64::from(b.wrapping_sub(b'0') % 10)));
        d.collect::<Vec<_>>().join(" ")
    };
    let year = s.len() == 4 && part.is_empty() && (1100..2100).contains(&n) && n % 1000 > 9;
    let mut out = match n {
        _ if whole.len() > 12 || whole.len() > 1 && whole.starts_with('0') => digits(whole),
        n if year && n % 100 == 0 => format!("{} hundred", count(n / 100)),
        n if year && n % 100 < 10 => format!("{} oh {}", count(n / 100), count(n % 100)),
        n if year => format!("{} {}", count(n / 100), count(n % 100)),
        n => count(n),
    };
    if !part.is_empty() {
        out.push_str(&format!(" point {}", digits(part)));
    }
    Some(out)
}
fn ordinal(n: &str) -> Option<String> {
    let all = number(n)?;
    let (start, last) = all.rsplit_once(' ').unwrap_or(("", &all));
    let last = match last {
        "one" => "first".into(),
        "two" => "second".into(),
        "three" => "third".into(),
        "five" => "fifth".into(),
        "eight" => "eighth".into(),
        "nine" => "ninth".into(),
        "twelve" => "twelfth".into(),
        t if t.ends_with('y') => format!("{}ieth", &t[..t.len() - 1]),
        t => format!("{t}th"),
    };
    Some(format!("{start} {last}").trim().into())
}
/// The text with numbers, signs and unknown words turned into words it can say.
fn sayable(text: &str, words: &Words) -> String {
    let text = text.replace(['’', '‘'], "'");
    let mut out = Vec::new();
    for raw in text.split_whitespace() {
        // Punctuation around a word shapes how it is said, so it stays.
        let keep = |c: char| c.is_alphanumeric() || "$£€&+=%°@".contains(c);
        let Some(from) = raw.find(keep) else {
            out.push(raw.to_string());
            continue;
        };
        let to = raw.rfind(keep).unwrap();
        let to = to + raw[to..].chars().next().unwrap().len_utf8();
        let said = one(&raw[from..to], words);
        out.push(format!("{}{said}{}", &raw[..from], &raw[to..]));
    }
    out.join(" ")
}
fn one(w: &str, words: &Words) -> String {
    let low = w.to_lowercase();
    if words.contains(&low) || low.strip_suffix("'s").is_some_and(|b| words.contains(b)) {
        return w.into();
    }
    if let Some(n) = number(w) {
        return n;
    }
    let sign = match w {
        "&" | "+" => "and",
        "=" => "equals",
        "@" => "at",
        "%" => "percent",
        _ => "",
    };
    if !sign.is_empty() {
        return sign.into();
    }
    if let Some(n) = w.strip_suffix('%') {
        return format!("{} percent", one(n, words));
    }
    if let Some(n) = w
        .strip_suffix("°F")
        .or(w.strip_suffix("°C"))
        .or(w.strip_suffix('°'))
    {
        return format!("{} degrees", one(n, words));
    }
    for (sign, unit, cent) in [
        ('$', "dollar", "cent"),
        ('£', "pound", "pence"),
        ('€', "euro", "cent"),
    ] {
        if let Some(n) = w.strip_prefix(sign) {
            let many = |n: &str, unit: &str| match n.trim_start_matches('0') {
                "1" => format!("one {unit}"),
                n if unit == "pence" => format!("{} pence", number(n).unwrap_or_default()),
                n => format!("{} {unit}s", one(n, words)),
            };
            return match n.split_once('.') {
                Some((n, "00")) => many(n, unit),
                Some((n, c)) if c.len() == 2 => format!("{} and {}", many(n, unit), many(c, cent)),
                _ => many(n, unit),
            };
        }
    }
    for end in ["st", "nd", "rd", "th"] {
        if let Some(n) = low.strip_suffix(end).and_then(ordinal) {
            return n;
        }
    }
    if let Some((h, m)) = w.split_once(':')
        && let (Ok(hour), Ok(min), 2) = (h.parse::<u64>(), m.parse::<u64>(), m.len())
    {
        return match min {
            0 => count(hour),
            1..10 => format!("{} oh {}", count(hour), count(min)),
            _ => format!("{} {}", count(hour), count(min)),
        };
    }
    // Split where the kind of letter changes: "well-known", "5pm", "OpenAI".
    let kind = |c: char| match c {
        c if c.is_ascii_digit() => 1,
        c if c.is_alphabetic() || c == '\'' => 2,
        _ => 0,
    };
    let chars: Vec<char> = w.chars().collect();
    let mut parts = vec![String::new()];
    for (i, &c) in chars.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| chars[i]);
        let hump = c.is_uppercase() && before.is_some_and(char::is_lowercase);
        if before.is_some_and(|b| kind(b) != kind(c)) || hump {
            parts.push(String::new());
        }
        parts.last_mut().unwrap().push(c);
    }
    parts.retain(|p| p.chars().any(|c| kind(c) > 0));
    if parts.len() > 1 {
        let said: Vec<_> = parts.iter().map(|p| one(p, words)).collect();
        return said.join(" ");
    }
    let Some(low) = parts.pop().map(|p| p.to_lowercase()) else {
        return String::new();
    };
    // An unknown name or term, out of the longest words that make it up.
    // Without a vowel it is spelled out.
    let letters: Vec<char> = low.chars().filter(|c| c.is_alphabetic()).collect();
    let spell = !letters.iter().any(|c| "aeiouy".contains(*c)) || w == w.to_uppercase();
    let mut said = Vec::new();
    let mut at = 0;
    while at < letters.len() {
        let long = if spell { at + 1 } else { letters.len() };
        let known = |end: &usize| {
            let part: String = letters[at..*end].iter().collect();
            words.contains(&part)
        };
        let end = (at + 1..=long).rev().find(known).unwrap_or(at + 1);
        said.push(letters[at..end].iter().collect::<String>());
        at = end;
    }
    said.join(" ")
}
struct Speech {
    handle: *const c_void,
    british: bool,
    words: Words,
}
impl Speech {
    fn open(runtime: &Path, model: &Path, british: bool) -> Result<Self, String> {
        static LOADED: OnceLock<bool> = OnceLock::new();
        let wide: Vec<u16> = runtime.as_os_str().encode_wide().chain([0]).collect();
        if !LOADED.get_or_init(|| unsafe { speech_init(wide.as_ptr()) }) {
            return Err("Voice files are missing or damaged. Reinstall the app.".into());
        }
        let (list, more) = match british {
            true => ("lexicon-gb-en.txt", "more-gb.txt"),
            false => ("lexicon-us-en.txt", "more-us.txt"),
        };
        let list = std::fs::read_to_string(model.join(list)).unwrap_or_default();
        let words = list.lines().filter_map(|l| l.split_once(' '));
        let words = words.map(|(w, _)| w.to_string()).collect();
        let more = model.join(more);
        // Written beside it once. Without it these words are only left out.
        if !more.is_file() {
            let part = more.with_extension("part");
            let _ =
                std::fs::write(&part, endings(&list)).and_then(|()| std::fs::rename(&part, &more));
        }
        let more = if more.is_file() {
            more
        } else {
            Default::default()
        };
        let more = CString::new(more.to_string_lossy().as_bytes()).unwrap();
        let dir = CString::new(model.to_string_lossy().as_bytes()).unwrap();
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2);
        let handle = unsafe {
            speech_open(
                dir.as_ptr(),
                more.as_ptr(),
                british,
                threads.clamp(2, 8) as i32,
            )
        };
        if handle.is_null() {
            return Err("The voice model could not be loaded.".into());
        }
        Ok(Self {
            handle,
            british,
            words,
        })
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
        let text = sayable(&text.replace('\0', ""), &self.words);
        let text = CString::new(text).unwrap();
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
        // The model pads every line with silence, which sounds like hesitation.
        let sounds = |s: &i16| s.unsigned_abs() > 250;
        let end = pcm.iter().rposition(sounds).map_or(0, |i| i + 1);
        pcm.truncate(end + SPOKEN_RATE as usize / 7);
        let start = pcm.iter().position(sounds).unwrap_or(pcm.len());
        pcm.drain(..start.saturating_sub(SPOKEN_RATE as usize / 50));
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
    // The lengths of texts that have not started to sound, and how many pieces
    // of sound come before each one that is queued.
    unsaid: VecDeque<usize>,
    starts: VecDeque<usize>,
    paused: bool,
}
impl Player {
    fn open(playback: bool) -> Result<Self, String> {
        let mut handle = std::ptr::null_mut();
        if playback
            && unsafe { waveOutOpen(&mut handle, WAVE_MAPPER, &format(SPOKEN_RATE), 0, 0, 0) } != 0
        {
            return Err("No speakers or headphones available.".into());
        }
        Ok(Self {
            handle,
            queue: VecDeque::new(),
            unsaid: VecDeque::new(),
            starts: VecDeque::new(),
            paused: false,
        })
    }
    fn play(&mut self, pcm: &[i16]) -> Result<(), String> {
        if self.handle.is_null() {
            return Err("Voice chat does not use audio playback.".into());
        }
        self.starts.push_back(self.queue.len());
        for part in pcm.chunks(SPOKEN_RATE as usize / 25) {
            let mut data: Box<[i16]> = part.into();
            #[cfg(test)]
            data.fill(0);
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
            for s in &mut self.starts {
                *s = s.saturating_sub(1);
            }
        }
        while self.starts.front() == Some(&0) && !self.paused {
            self.starts.pop_front();
            self.unsaid.pop_front();
        }
    }
    fn pause(&mut self, on: bool) {
        if !self.handle.is_null() && self.paused != on {
            self.paused = on;
            unsafe {
                match on {
                    true => waveOutPause(self.handle),
                    false => waveOutRestart(self.handle),
                }
            };
        }
    }
    fn stop(&mut self) {
        if self.handle.is_null() {
            return;
        }
        unsafe { waveOutReset(self.handle) };
        self.reap();
        self.pause(false);
        self.unsaid.clear();
        self.starts.clear();
    }
    fn playing(&self) -> bool {
        !self.paused && self.left() > 0
    }
    // Pieces of 40 ms still to be heard.
    fn left(&self) -> usize {
        self.queue.len()
    }
    fn level(&self) -> f32 {
        self.queue.front().map_or(0., |(_, _, l)| *l)
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
        if !self.handle.is_null() {
            unsafe { waveOutClose(self.handle) };
        }
    }
}

// The microphone without our own voice in it, or as it is if Windows cannot.
enum Ear {
    // Its handle, sound that does not fill a frame yet, and when it began.
    Clean(*mut c_void, Zeroizing<Vec<i16>>, Option<std::time::Instant>),
    Plain(Mic),
    #[cfg(test)]
    Script(std::time::Instant, usize, Vec<i16>),
}
// Tests must not listen to the room or talk into it.
#[cfg(test)]
static SCRIPT: std::sync::Mutex<Option<Vec<i16>>> = std::sync::Mutex::new(None);
#[cfg(test)]
static LEAK: AtomicU32 = AtomicU32::new(0);
impl Ear {
    fn open() -> Result<Self, String> {
        #[cfg(test)]
        if let Some(s) = SCRIPT.lock().unwrap().take() {
            return Ok(Self::Script(std::time::Instant::now(), 0, s));
        }
        let ear = unsafe { ear_open() };
        if ear.is_null() {
            return Ok(Self::Plain(Mic::open()?));
        }
        let begun = Some(std::time::Instant::now());
        Ok(Self::Clean(ear, Zeroizing::new(Vec::new()), begun))
    }
    fn frames(&mut self) -> Result<Vec<Zeroizing<Vec<i16>>>, String> {
        extern "C" fn keep(arg: *mut c_void, samples: *const i16, n: i32) {
            let samples = unsafe { std::slice::from_raw_parts(samples, n as usize) };
            unsafe { &mut *arg.cast::<Vec<i16>>() }.extend_from_slice(samples);
        }
        let (ear, rest, begun) = match self {
            Self::Plain(mic) => return mic.frames(),
            Self::Clean(ear, rest, begun) => (*ear, rest, begun),
            #[cfg(test)]
            Self::Script(begun, at, pcm) => {
                let due = (begun.elapsed().as_millis() / 20) as usize;
                let leak = LEAK.load(Ordering::Relaxed) as i16;
                let frame = |i| {
                    let own = pcm.iter().skip(i * FRAME).chain(std::iter::repeat(&0));
                    let mix = |(k, s): (usize, &i16)| s + if k % 40 < 20 { leak } else { -leak };
                    Zeroizing::new(own.take(FRAME).enumerate().map(mix).collect())
                };
                let out = (*at..due).map(frame).collect();
                *at = due;
                return Ok(out);
            }
        };
        let alive = unsafe { ear_read(ear, keep, (&raw mut **rest).cast()) };
        if !rest.is_empty() {
            *begun = None;
        }
        // Some devices open but never deliver.
        if !alive || begun.is_some_and(|b| b.elapsed() > Duration::from_secs(2)) {
            *self = Self::Plain(Mic::open()?);
            return Ok(Vec::new());
        }
        let whole = rest.len() / FRAME * FRAME;
        let out = rest[..whole].chunks(FRAME);
        let out = out.map(|f| Zeroizing::new(f.to_vec())).collect();
        rest.drain(..whole);
        Ok(out)
    }
}
impl Drop for Maker {
    fn drop(&mut self) {
        self.hold.store(false, Ordering::Relaxed);
    }
}
impl Drop for Ear {
    fn drop(&mut self) {
        if let Self::Clean(ear, ..) = self {
            unsafe { ear_close(*ear) };
        }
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
// Gives up, with no text, once the words are no longer wanted.
fn transcribe(
    exe: &Path,
    model: &Path,
    pcm: &[i16],
    wanted: &dyn Fn() -> bool,
) -> Result<Option<String>, String> {
    decode_speech(exe, model, pcm, wanted, false, "2")
}
fn decode_speech(
    exe: &Path,
    model: &Path,
    pcm: &[i16],
    wanted: &dyn Fn() -> bool,
    baseline: bool,
    threads: &str,
) -> Result<Option<String>, String> {
    let fail = |e: std::io::Error| format!("Speech recognition failed: {e}");
    // Too little encoder context clips the final noun of short commands.
    let context = (pcm.len() / FRAME + 128).clamp(if baseline { 0 } else { 512 }, 1500);
    let mut command = Command::new(exe);
    command
        .arg("-m")
        .arg(model)
        .arg("-ac")
        .arg(context.to_string())
        .args([
            "-ng", "-t", threads, "-nt", "-np", "-sns", "-otxt", "-of", "-",
        ]);
    if !baseline {
        command.args(["-nf", "-bs", "2", "-bo", "2"]);
    }
    let mut child = command
        .args(["-f", "-"])
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(fail)?;
    let sent = child.stdin.take().unwrap().write_all(&wav(pcm));
    // A transcript is far smaller than the pipe, so it cannot block on us.
    while child.try_wait().map_err(fail)?.is_none() {
        if !wanted() {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    let out = child.wait_with_output().map_err(fail)?;
    sent.map_err(fail)?;
    if !out.status.success() {
        return Err("Speech recognition failed. Reinstall the speech model.".into());
    }
    Ok(Some(clean(&String::from_utf8_lossy(&out.stdout))))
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
// Drop whisper's notes about sounds, such as [BLANK_AUDIO] or (coughing), and
// a sentence it wrote twice, as it can with short recordings.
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
    let mut kept: Vec<&str> = Vec::new();
    for s in out.split_inclusive(['.', '?', '!']).map(str::trim) {
        let twice = kept.last().is_some_and(|l| l.eq_ignore_ascii_case(s));
        if !twice || s.split_whitespace().count() < 3 {
            kept.push(s);
        }
    }
    let out = kept.join(" ");
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    // Discard pathological autoregressive loops before dispatching any transcript.
    let mut previous = "";
    let mut repeats = 0;
    for word in out.split_whitespace() {
        if word.eq_ignore_ascii_case(previous) {
            repeats += 1;
        } else {
            repeats = 1;
        }
        if repeats >= 6 {
            return String::new();
        }
        previous = word;
    }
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
        assert_eq!(clean("Open open open open open open brave"), "");
        assert_eq!(clean("\n Hello (laughs)\n there. "), "Hello there.");
    }

    #[test]
    fn detects_speech_and_ignores_its_own_echo() {
        let mut v = Vad::default();
        let feed = |v: &mut Vad, level, n, speaking| -> Vec<Edge> {
            (0..n)
                .map(|_| v.push(level, speaking))
                .filter(|e| *e != Edge::None)
                .collect()
        };
        assert!(feed(&mut v, 80., 100, false).is_empty(), "room noise");
        assert!(feed(&mut v, 3000., 3, false).is_empty(), "a click");
        assert_eq!(feed(&mut v, 2000., 50, false), [Edge::Start]);
        assert_eq!(feed(&mut v, 80., 30, false), [Edge::Lull], "a pause");
        assert!(feed(&mut v, 2000., 2, false).is_empty(), "a click in it");
        assert_eq!(feed(&mut v, 2000., 20, false), [Edge::Again]);
        v.rest();
        assert!(feed(&mut v, 900., 200, true).is_empty(), "our own voice");
        assert_eq!(feed(&mut v, 1500., 4, true), [Edge::Probe], "a louder bit");
        assert_eq!(feed(&mut v, 80., 30, true), [Edge::Resume], "was our echo");
        assert_eq!(feed(&mut v, 2500., 4, true), [Edge::Probe]);
        assert_eq!(feed(&mut v, 2000., 15, false), [Edge::Start], "talks over");
        assert!(v.active);
    }

    #[test]
    fn waits_longer_when_a_sentence_is_unfinished() {
        assert_eq!(patience("Show the calendar.", Mode::Freebird), 21);
        assert_eq!(patience("Open the", Mode::Freebird), 65);
        assert_eq!(patience("Show the calendar", Mode::Freebird), 30);
        let p = |s| patience(s, Mode::HandsFree);
        assert!(p("What time is it?") < 20);
        assert!(p("I was thinking and.") > 60 && p("So, um...") > 60);
        assert!(nod("Mm-hmm.") && nod("Yeah, okay.") && !nod("Wait, stop."));
    }

    #[test]
    fn skips_silent_clips() {
        assert!(!audible(&[20; 16000]));
        assert!(!audible(&[2000; 100]));
        assert!(audible(&[2000; 16000]));
    }

    // A caller made of our own voices, over speakers that leak into the microphone.
    #[test]
    #[ignore = "Uses the installed speech models"]
    fn a_caller_can_talk_over_the_reply() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let models = root.join("models");
        let dir = models.join(crate::catalog::VOICE_DIR);
        let speech = Speech::open(&root.join("runtime/voice"), &dir, false).unwrap();
        let line = |text: &str| -> Vec<i16> {
            let pcm = speech.make(text, 16).unwrap();
            (0..pcm.len() * 2 / 3).map(|i| pcm[i * 3 / 2]).collect()
        };
        let quiet = |s: f32| vec![0i16; (s * RATE as f32) as usize];
        let (nod, cut) = (line("Yeah, okay."), line("Wait, tell me about Paris."));
        drop(speech);
        let nods = 6.;
        let cuts = nods + 3. + nod.len() as f32 / RATE as f32;
        let ends = cuts + cut.len() as f32 / RATE as f32;
        let script = [quiet(nods), nod, quiet(3.), cut, quiet(6.)].concat();
        *SCRIPT.lock().unwrap() = Some(script);
        let voice = Voice::start(root, &models, Mode::HandsFree, || {});
        let begun = std::time::Instant::now();
        voice.say(
            &"This is a long reply that goes on and on about nothing. ".repeat(12),
            0,
        );
        let now = || begun.elapsed().as_secs_f32();
        let (mut silent, mut barge, mut spoke) = (None, None, 0);
        let mut was = State::Loading;
        while now() < ends + 4. {
            let state = voice.state();
            if state != was {
                println!("{:5.2} {state:?}", now());
                was = state;
            }
            spoke += i32::from(state == State::Speaking);
            if now() > cuts && state != State::Speaking && silent.is_none() {
                silent = Some(now() - cuts);
            }
            match voice.events.try_recv() {
                Ok(Event::Barge(n)) => {
                    assert!(n > 0, "part of it was never spoken");
                    barge = Some(now());
                }
                Ok(Event::Heard(t)) => {
                    println!("{:5.2} heard {t:?}", now());
                    assert!(t.contains("Paris") && barge.is_some());
                    println!(
                        "quiet {:.2} s after they began, answers {:.2} s after they ended",
                        silent.unwrap(),
                        now() - ends
                    );
                    assert!(now() > cuts && spoke > 100);
                    return;
                }
                Ok(Event::Error(e)) => panic!("{e}"),
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("nobody was heard");
    }
    #[test]
    #[ignore = "Uses the installed speech models, without sound"]
    fn greetings_are_whole() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let models = root.join("models");
        let voices = models.join(crate::catalog::VOICE_DIR);
        let speech = Speech::open(&root.join("runtime/voice"), &voices, false).unwrap();
        for (line, want) in [
            ("Hey, Dyson. What's on your mind?", "what's on your mind"),
            (
                "That's today's plan, and here's why it's great.",
                "that's today's plan and here's why",
            ),
            ("It starts at 5:30pm and costs $42.50.", "42"),
            ("My friend Siobhan uses OpenAI and kubectl.", "openai"),
        ] {
            let now = std::time::Instant::now();
            let pcm = speech.make(line, VOICES[0].id).unwrap();
            let made = now.elapsed();
            let pcm: Vec<i16> = (0..pcm.len() * 2 / 3).map(|i| pcm[i * 3 / 2]).collect();
            let heard = transcribe(
                &root.join("runtime/whisper/whisper-cli.exe"),
                &models.join(crate::catalog::SPEECH_FILE),
                &pcm,
                &|| true,
            );
            let heard = heard.unwrap().unwrap();
            println!("{line} | made in {made:?} | {heard}");
            let plain = heard.to_lowercase().replace([',', ' '], "");
            assert!(plain.contains(&want.replace(' ', "")), "{heard}");
        }
    }
    #[test]
    fn says_every_word() {
        let words = [
            "what", "open", "well", "known", "a", "i", "g", "p", "u", "cube", "let", "pm",
        ];
        let words = words.map(String::from).into_iter().collect();
        for (text, said) in [
            (
                "What’s 1,250 + 3.5?",
                "What's one thousand two hundred fifty and three point five?",
            ),
            (
                "$1.05 or 20% (in 1999)",
                "one dollar and five cents a? twenty percent",
            ),
            (
                "5pm, 5:30 21st 12th",
                "five pm, five thirty twenty first twelfth",
            ),
            ("OpenAI cubelet GPU", "Open A I cube let g p u"),
            ("well-known — 007", "well known — zero zero seven"),
        ] {
            let got = sayable(text, &words);
            if said.contains("a?") {
                assert!(got.starts_with("one dollar and five cents"), "{got}");
                assert!(
                    got.ends_with("twenty percent (i n nineteen ninety nine)"),
                    "{got}"
                );
            } else {
                assert_eq!(got.to_lowercase(), said.to_lowercase());
            }
        }
        let more = endings("what w ʌ t\nboss b ɔ s\ndog d ɔ ɡ\n");
        assert_eq!(more, "what's w ʌ t s\nboss's b ɔ s ᵻ z\ndog's d ɔ ɡ z\n");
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
                &|| true,
            )
            .unwrap()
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

// User-reviewed, one token in, one term out. Never recursively expand a rule.
pub fn correct(input: &str, rules: &str, spoken: bool) -> String {
    let mut result = String::new();
    let mut token = String::new();
    for c in input.chars().chain(['\0']) {
        if c.is_alphanumeric() || c == '-' {
            token.push(c);
            continue;
        }
        if !token.is_empty() {
            let word = rules.lines().take(128).find_map(|line| {
                let mut parts = line.split('|').map(str::trim);
                let heard = parts.next()?;
                let spelling = parts.next()?;
                let sound = parts.next().unwrap_or("");
                let (key, value) = if spoken {
                    (spelling, sound)
                } else {
                    (heard, spelling)
                };
                (key.eq_ignore_ascii_case(&token)
                    && !value.is_empty()
                    && value.len() <= 64
                    && value
                        .chars()
                        .all(|v| v.is_alphanumeric() || v == '-' || spoken && v == ' '))
                .then_some(value)
            });
            result.push_str(word.unwrap_or(&token));
            token.clear();
        }
        if c != '\0' {
            result.push(c);
        }
    }
    result
}
#[test]
fn corrections_are_exact_and_nonrecursive() {
    let rules = "pasivity|Passivity|pass iv ity\nPassivity|other|\ncommand|open browser|";
    assert_eq!(
        correct("Show pasivity. PASIVITY! pasivityx command", rules, false),
        "Show Passivity. Passivity! pasivityx command"
    );
    assert_eq!(correct("Passivity!", rules, true), "pass iv ity!");
}

#[test]
fn held_out_phrases() {
    let rules = "pasivity|Passivity|pass iv ity\nhectofoam|Hectoform|heck to form";
    let set = [
        ("Open pasivity.", "Open Passivity."),
        ("Show hectofoam", "Show Hectoform"),
        ("Where is PASIVITY?", "Where is Passivity?"),
        ("Show the calendar", "Show the calendar"),
        ("pasivityx", "pasivityx"),
    ];
    let score = |dict| {
        set.iter()
            .filter(|(src, want)| correct(src, dict, false) == *want)
            .count()
    };
    assert_eq!((score(""), score(rules)), (2, 5));
}

#[test]
#[ignore = "Synthetic voice benchmark with the installed CPU speech models. No mic or speakers."]
fn synthetic_voice_latency() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("dist/polished");
    let models = root.join("models");
    let synth = Speech::open(&root.join("runtime/voice"), &models.join("kokoro"), false).unwrap();
    let mut timing = vec![];
    let mut endpoint = [Vec::new(), Vec::new()];
    let mut corrected = 0;
    let mut exact = 0;
    let cases = [
        "Open the calendar.",
        "Show the garden notes.",
        "Read the next page.",
        "Find my blue notebook.",
    ];
    let normalize = |s: &str| s.to_ascii_lowercase().replace(['.', ',', '!', '?'], "");
    for line in cases.into_iter().cycle().take(12) {
        let samples = synth.make(line, VOICES[0].id).unwrap();
        let pcm: Vec<_> = (0..samples.len() * 2 / 3)
            .map(|i| samples[i * 3 / 2])
            .collect();
        let start = std::time::Instant::now();
        let heard = transcribe(
            &root.join("runtime/whisper/whisper-cli.exe"),
            &models.join(crate::catalog::SPEECH_FILE),
            &pcm,
            &|| true,
        )
        .unwrap()
        .unwrap();
        let elapsed = start.elapsed().as_millis();
        timing.push(elapsed);
        for (idx, (mode, lull)) in [(Mode::Dictate, LULL), (Mode::Freebird, 6)]
            .into_iter()
            .enumerate()
        {
            endpoint[idx].push(
                (elapsed + 20 * u128::from(lull)).max(20 * u128::from(patience(&heard, mode))),
            );
        }
        exact += usize::from(normalize(&heard) == normalize(line));
        corrected += usize::from(
            normalize(&correct(&heard, "calender|calendar|calendar", false)) == normalize(line),
        );
    }
    timing.sort();
    println!(
        "12 synthetic utterances. Final ASR p50={} ms p95={} ms. Exact before={exact}, after={corrected}",
        timing[5], timing[11]
    );
    for sample in &mut endpoint {
        sample.sort();
        println!(
            "Estimated endpoint incl measured ASR (ms) p50={} p95={}",
            sample[5], sample[11]
        );
    }
    assert!(exact >= 6 && corrected >= exact);
}

/// A proposal only. Neither an ASR result nor a vocabulary rule may authorize a launch.
pub fn app_proposal(input: &str, brave_alias: bool) -> Option<&'static str> {
    let words = input
        .trim()
        .trim_end_matches(['.', '!'])
        .to_ascii_lowercase();
    let words = words.strip_prefix("please ").unwrap_or(&words);
    let words = words.strip_suffix(" please").unwrap_or(words);
    let (verb, app) = words.split_once(' ')?;
    if !matches!(verb, "open" | "launch" | "start") {
        return None;
    }
    match app {
        "brave" | "brave browser" => Some("Brave"),
        "brace" if brave_alias => Some("Brave"),
        "notepad" => Some("Notepad"),
        "calculator" | "the calculator" => Some("Calculator"),
        _ => None,
    }
}
#[test]
fn narrow_spoken_app_names() {
    assert_eq!(
        app_proposal("Please start the calculator.", false),
        Some("Calculator")
    );
    assert_eq!(app_proposal("launch Brave please", false), Some("Brave"));
    assert_eq!(app_proposal("Open brace.", false), None);
    assert_eq!(app_proposal("Open brace.", true), Some("Brave"));
    for text in [
        "open brace.txt",
        "I need a brace.",
        "Don't open Brave",
        "open brave --flag",
        "open brave and start calculator",
        "open Brave?",
        "open brave\nstart notepad",
    ] {
        assert_eq!(app_proposal(text, true), None);
    }
}

#[test]
#[ignore = "Local CPU ASR with synthetic US/UK speech and a visible Tk confirmation fixture. Requires Python with Tk, dist/polished. No mic, app launch or capture."]
fn synthetic_app_review() {
    use std::io::{BufRead, BufReader, Write};
    use std::time::{Duration, Instant};
    fn distance(a: &[&str], b: &[&str]) -> usize {
        let mut row: Vec<_> = (0..=b.len()).collect();
        for (i, x) in a.iter().enumerate() {
            let old = row.clone();
            row[0] = i + 1;
            for (j, y) in b.iter().enumerate() {
                row[j + 1] = (old[j + 1] + 1)
                    .min(row[j] + 1)
                    .min(old[j] + usize::from(x != y));
            }
        }
        row[b.len()]
    }
    let mut view = Command::new("python")
        .args([
            "-I",
            "-B",
            "-c",
            r#"
import tkinter as tk,sys
r=tk.Tk()
r.title("Freebird synthetic review test")
label=tk.Label(r,text="Preparing synthetic speech",width=38,pady=14)
label.pack()
r.update()
for x in sys.stdin:
 label.configure(text=x.strip())
 r.update()
 print(label.cget("text") if x.startswith(("Home","Mock pane")) else "shown",flush=True)
"#,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ack = BufReader::new(view.stdout.take().unwrap());
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("dist/polished");
    let models = root.join("models");

    let norm = |s: &str| s.to_ascii_lowercase().replace(['.', ',', '!', '?'], "");
    let baseline = std::env::var_os("EMANCIPATED_BASELINE").is_some();
    let held = std::env::var_os("EMANCIPATED_HELD_OUT").is_some();
    let mut decode = vec![];
    let mut paint = vec![];
    let mut actions = vec![];
    let mut all = vec![];
    let mut long = vec![];
    let mut short = vec![];
    let mut undo = 0;
    let mut expected_hits = 0;
    let mut negative = 0;
    let voices = if held { [1, 5, 8, 9] } else { [0, 4, 7, 9] };
    let mut times = Vec::new();
    let (mut errors, mut adjusted, mut words, mut wrong, mut raw_hits) = (0, 0, 0, 0, 0);
    for v in voices {
        let synth = Speech::open(
            &root.join("runtime/voice"),
            &models.join("kokoro"),
            VOICES[v].british,
        )
        .unwrap();
        let cases = if held {
            [
                "Please start the calculator.",
                "Open Brave browser.",
                "Launch Notepad please.",
                "Start Brave.",
                "Do not launch Notepad.",
                "Do I need a brace for a long walk in the park?",
                "Please open the blue notebook and look for the garden schedule.",
                "Open Brave or Calculator.",
                "Cancel that and keep the current page open.",
            ]
            .as_slice()
        } else {
            [
                "Open Brave.",
                "Launch Brave.",
                "Open Calculator.",
                "Open Notepad.",
                "I need a brace.",
                "Do not open Brave.",
                "Show my notebook.",
            ]
            .as_slice()
        };
        for &line in cases {
            let samples = synth.make(line, VOICES[v].id).unwrap();
            let mut pcm = vec![0i16; PREROLL * FRAME];
            pcm.extend((0..samples.len() * 2 / 3).map(|i| samples[i * 3 / 2]));
            let lull = if baseline { 9 } else { 6 };
            pcm.resize(pcm.len() + lull * FRAME, 0);
            let t = Instant::now();
            std::thread::sleep(Duration::from_millis((lull * 20) as u64));
            let started = Instant::now();
            let heard = decode_speech(
                &root.join("runtime/whisper/whisper-cli.exe"),
                &models.join(crate::catalog::SPEECH_FILE),
                &pcm,
                &|| true,
                baseline,
                "2",
            )
            .unwrap()
            .unwrap_or_default();
            decode.push(started.elapsed().as_millis());
            let wait = Duration::from_millis(
                20 * u64::from(patience(
                    &heard,
                    if baseline {
                        Mode::Dictate
                    } else {
                        Mode::Freebird
                    },
                )),
            );
            std::thread::sleep(wait.saturating_sub(t.elapsed()));
            let want = match line {
                "Open Brave." | "Launch Brave." | "Open Brave browser." | "Start Brave." => {
                    Some("Brave")
                }
                "Open Calculator." | "Please start the calculator." => Some("Calculator"),
                "Open Notepad." | "Launch Notepad please." => Some("Notepad"),
                _ => None,
            };
            if want.is_some() {
                expected_hits += 1;
            } else {
                negative += 1;
            }
            let painted = Instant::now();
            let raw = app_proposal(&heard, false);
            let got = app_proposal(&heard, true);
            let message = got.map_or("No local launch".to_owned(), |name| {
                format!("Review opening {name}?")
            });
            writeln!(view.stdin.as_mut().unwrap(), "{message}").unwrap();
            let mut response = String::new();
            ack.read_line(&mut response).unwrap();
            assert_eq!(response.trim(), "shown");
            paint.push(painted.elapsed().as_micros());
            let ms = t.elapsed().as_millis();
            all.push(ms);
            if line.split_whitespace().count() > 5 {
                long.push(ms);
            } else {
                short.push(ms);
            }
            if let Some(pane) = want
                && want == got
            {
                times.push(ms);
                // A known-answer oracle authorizes only an in-fixture label change.
                for label in [format!("Mock pane - {pane}"), "Home".to_string()] {
                    writeln!(view.stdin.as_mut().unwrap(), "{label}").unwrap();
                    response.clear();
                    ack.read_line(&mut response).unwrap();
                    assert_eq!(response.trim(), label);
                    if label == "Home" {
                        undo += 1;
                    } else {
                        actions.push(t.elapsed().as_millis());
                    }
                }
            }
            raw_hits += usize::from(want.is_some() && raw == want);
            wrong += usize::from(got.is_some() && got != want);
            let (a, b) = (norm(line), norm(&heard));
            let expected: Vec<_> = a.split_whitespace().collect();
            words += expected.len();
            errors += distance(&expected, &b.split_whitespace().collect::<Vec<_>>());
            let c = if got != raw {
                b.replace("brace", "brave")
            } else {
                b
            };
            adjusted += distance(&expected, &c.split_whitespace().collect::<Vec<_>>());
            println!("{v} {line} => {heard} {ms} ms");
        }
    }
    drop(view.stdin.take());
    view.wait().unwrap();
    let n = times.len();
    println!(
        "baseline={baseline} held={held} words={errors}/{words} adjusted={adjusted} raw={raw_hits} matched={n}/{expected_hits} negatives={negative} false proposals={wrong} mock undo={undo}"
    );
    for (name, mut v) in [
        ("decode", decode),
        ("review", times),
        ("all", all),
        ("short", short),
        ("long", long),
        ("paint_us", paint),
        ("mock_action", actions),
    ] {
        v.sort();
        let count = v.len();
        if count > 0 {
            println!(
                "{name} p50={} p95={}",
                v[(count - 1) / 2],
                v[(count * 95).div_ceil(100) - 1]
            );
        }
    }
    assert_eq!(undo, n);
    assert_eq!(wrong, 0);
}

pub fn ambient(input: &str) -> bool {
    let words = input
        .trim()
        .trim_end_matches(['.', '!', '?'])
        .to_ascii_lowercase();
    words.is_empty()
        || matches!(
            words.as_str(),
            "um" | "uh"
                | "hmm"
                | "mm"
                | "mm-hmm"
                | "uh-huh"
                | "you"
                | "thank you for watching"
                | "thanks for watching"
        )
}
