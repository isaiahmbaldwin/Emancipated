#![windows_subsystem = "windows"]
use eframe::egui::{self, *};
use emancipated::about::{self, GUIDE};
use emancipated::agent::Approval;
use emancipated::catalog::{self, Catalog, CustomModel, MODELS, Source, Template};
use emancipated::cloud::{PLAN, plan};
use emancipated::desktop;
use emancipated::engine::{self, Event as Reply, Job, Spec, Step, Tools, Turn, cap};
use emancipated::freebird::{self, Brain, CLOUD, LOCAL};
use emancipated::learned::Learned;
use emancipated::project::{self, Project};
use emancipated::style::{self, *};
use emancipated::vault::{Chat, Library, Vault};
use emancipated::voice::{self, Mode, State, VOICES, Voice};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SetWindowDisplayAffinity, SystemParametersInfoW,
    WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};
use zeroize::Zeroize;

const EFFORT: [&str; 3] = ["Quick", "Balanced", "Deep"];
#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    Reader,
    Memory,
    Delete,
    Rename,
    Models,
    Install(usize),
    Remove(usize),
    Custom,
    Settings,
    Connect,
    Voice,
    Voices,
    Freebird,
    // A learned skill to edit.
    Skill(usize),
    Erase,
    // A project to edit, or 0 for a new one.
    Project(u64),
    DropProject(u64),
}
// What the user picked in the sidebar's list.
enum Pick {
    Chat(usize),
    Project(u64),
    Show(Dialog, usize),
    Move(usize, u64),
}
// Freebird turns the window into a small bar above the other apps.
struct Free {
    talk: Option<talk::Talk>,
    proposal: Option<&'static str>,
    session: freebird::Session,
    status: String,
    asking: bool,
    busy: bool,
    // The window to go back to: its place, and whether it was maximized.
    old: Option<(Rect, bool)>,
    previous_size: Vec2,
    region: Option<[i32; 2]>,
    original_big: Option<isize>,
    original_small: isize,
    draft: String,
}
const BAR: Vec2 = vec2(354., 88.);
const SMALLEST: Vec2 = vec2(810., 600.);
fn hints(ctx: &Context) -> bool {
    ctx.input(|i| i.focused && i.modifiers.alt && !i.modifiers.ctrl)
}
fn free_shortcut(ctx: &Context) -> bool {
    ctx.input_mut(|i| {
        if !i.focused {
            return false;
        }
        let mut pressed = false;
        i.events.retain(|event| {
            if let egui::Event::Key {
                key: Key::B,
                pressed: true,
                repeat,
                modifiers,
                ..
            } = event
                && *modifiers == Modifiers::ALT
            {
                pressed |= !*repeat;
                false
            } else {
                true
            }
        });
        pressed
    })
}
mod agent_notes;
mod bird;
mod reader;
#[cfg(test)]
mod shots;
mod streams;
mod studio;
mod talk;
struct App {
    notebook_editor: agent_notes::Editor,
    settings_tab: usize,
    reader: reader::Reader,
    desktop_mic_once: bool,
    waiting_profile: Option<PathBuf>,
    dict_edit: String,
    example_edit: String,
    studio: Option<studio::Studio>,
    preparing: Option<mpsc::Receiver<Reply>>,

    routed: bool,
    streams: std::collections::HashMap<u64, streams::Stream>,
    next_id: u64,

    free: Option<Free>,
    // Whether Claude Code and Codex were found when last looked for.
    clouds: [bool; 2],
    // How connecting another AI tool went, written by its thread.
    linked: Arc<std::sync::Mutex<String>>,
    catalog: Catalog,
    owner: isize,
    caption_light: Option<bool>,
    collapsed: bool,
    vault: Option<Vault>,
    data: Library,
    active: Option<usize>,
    private: Option<Chat>,
    tx: mpsc::Sender<Job>,
    rx: mpsc::Receiver<Reply>,
    stop: Arc<AtomicBool>,
    busy: bool,
    status: String,
    notice: String,
    unsaved: bool,
    input: String,
    filter: String,
    focus: bool,
    generation: u64,
    // Where a new chat goes, and the instructions being edited.
    project: u64,
    brief: String,
    capture_excluded: bool,
    dialog: Option<Dialog>,
    // The open window was reached from Settings, so it leads back there.
    inner: bool,
    // Whether Claude Code and Codex are signed in, once looked up.
    signed: Arc<std::sync::Mutex<[Option<bool>; 2]>>,
    // What is being learned from a chat: the answer to come, the facts it was
    // shown, whether it is local, and the project.
    learning: Option<(mpsc::Receiver<String>, Vec<String>, bool, u64)>,
    learn_stop: Arc<AtomicBool>,
    // The chat's generation, and how many of its turns that covers.
    pending_noted: (u64, usize),
    // When the plans were last looked at.
    checked: Option<std::time::Instant>,
    // The facts the open chat started with. They stay the same during it, so
    // that no model has to read it all again.
    facts: Option<(bool, String)>,
    edit: String,
    model: usize,
    effort: usize,
    cm_name: String,
    cm_url: String,
    cm_template: usize,
    // Mode for a chat that has no turns yet. Saved chats carry their own.
    agent: bool,
    // The user chose "always this session" for the open chat.
    always: bool,
    asking: bool,
    approve: Option<mpsc::Sender<Approval>>,
    root: PathBuf,
    voice: Option<Voice>,
    // Speech waiting for the current reply to finish.
    heard: String,
    // The current reply is being read aloud, up to this offset in its text.
    reading: bool,
    spoken: usize,
    // Where the user talked over the last answer. The rest was never heard.
    cut: Option<usize>,
    held: bool,
    muted: bool,
    since: std::time::Instant,
    // Speaks samples in the voice picker when no call is on.
    preview: Option<Voice>,
    // Turns speech into text for the message box, or into Freebird tasks.
    mic: Option<Voice>,
    // Send the message once the last words have been written down.
    send_heard: bool,
    // The chat a right click was for.
    pick: usize,
    // The coming name of a chat that still has this one.
    naming: Option<(mpsc::Receiver<String>, String)>,
}
impl App {
    fn new(ctx: &Context, root: PathBuf, dir: PathBuf) -> Self {
        setup(ctx);
        let folder = root.join("models");
        let (tx, rx) = engine::worker(root.clone(), ctx.clone());
        let mut app = Self::with_channels(dir.clone(), tx, rx);
        if app.vault.is_none() && Vault::in_use(&dir) {
            app.root = root;
            app.waiting_profile = Some(dir);
            return app;
        }
        app.routed = true;
        app.root = root;
        apply_theme(ctx, app.data.light, app.pal().accent);
        app.catalog.folder = folder;
        app.catalog.refresh();

        app.pin_voice_model();
        if !std::mem::replace(&mut app.data.welcomed, true) {
            // On the very first start there is nothing to talk to yet.
            if app.data.chats.is_empty() {
                app.dialog = Some(Dialog::Connect);
            }
            app.store();
        }
        if !app.model_ready(app.model) {
            app.model = (0..app.model_count())
                .find(|&i| app.model_ready(i))
                .unwrap_or(1);
        }
        app
    }
    fn with_channels(dir: PathBuf, tx: mpsc::Sender<Job>, rx: mpsc::Receiver<Reply>) -> Self {
        let (vault, data) = match Vault::open(&dir) {
            Ok((v, d)) => (Some(v), d),
            Err(_) => (
                None,
                Library {
                    model: 1,
                    ..Default::default()
                },
            ),
        };
        let limited = vault.is_none();
        let mut data = data;
        let mut next_id = data.chats.iter().map(|c| c.id).max().unwrap_or(0) + 1;
        for c in &mut data.chats {
            if c.id == 0 {
                c.id = next_id;
                next_id += 1;
            }
        }
        let last = MODELS.len() + data.custom.len() - 1;
        Self {
            routed: false,
            streams: Default::default(),
            next_id,
            studio: None,
            notebook_editor: Default::default(),
            settings_tab: 0,
            reader: Default::default(),
            desktop_mic_once: false,
            waiting_profile: None,
            dict_edit: data.vocabulary.clone(),
            example_edit: data.examples.clone(),
            preparing: None,
            catalog: Catalog::default(),
            owner: 0,
            caption_light: None,
            collapsed: false,
            vault,
            active: None,
            private: limited.then(Chat::default),
            model: known(data.model, last),
            effort: data.effort.min(2),
            data,
            tx,
            rx,
            stop: Default::default(),
            busy: false,
            status: String::new(),
            notice: String::new(),
            unsaved: false,
            input: String::new(),
            filter: String::new(),
            focus: true,
            generation: 0,
            project: 0,
            brief: String::new(),
            capture_excluded: false,
            inner: false,
            signed: Default::default(),
            learning: None,
            learn_stop: Default::default(),
            pending_noted: (0, 0),
            checked: None,
            facts: None,
            dialog: None,
            edit: String::new(),
            cm_name: String::new(),
            cm_url: String::new(),
            cm_template: 0,
            agent: false,
            always: false,
            asking: false,
            approve: None,
            root: PathBuf::new(),
            voice: None,
            muted: false,
            since: std::time::Instant::now(),
            preview: None,
            mic: None,
            send_heard: false,
            pick: 0,
            naming: None,
            free: None,
            clouds: [false; 2],
            linked: Default::default(),
            heard: String::new(),
            reading: false,
            spoken: 0,
            cut: None,
            held: false,
        }
    }
    // Palette for the active mode: orange normally, purple (iris) in incognito.
    fn pal(&self) -> Palette {
        let mut c = palette(self.data.light);
        if self.private.is_some() || self.studio.as_ref().is_some_and(|st| st.private) {
            c.accent = c.iris;
            c.pick = c.iris_pick;
        }
        c
    }
    fn model_count(&self) -> usize {
        MODELS.len() + self.data.custom.len()
    }
    fn find_clouds(&mut self) {
        self.clouds = [
            freebird::claude_exe().is_some(),
            freebird::codex_exe().is_some(),
        ];
    }
    fn custom(&self, i: usize) -> Option<&CustomModel> {
        i.checked_sub(MODELS.len())
            .and_then(|k| self.data.custom.get(k))
    }
    fn model_name(&self, i: usize) -> String {
        if let Some(i) = plan(i) {
            return CLOUD[i].name.into();
        }
        let i = known(i, self.model_count() - 1);
        self.custom(i)
            .map(|m| m.name.clone())
            .unwrap_or_else(|| MODELS[i].name.into())
    }
    fn model_detail(&self, i: usize) -> String {
        if let Some(p) = plan(i) {
            let b = &CLOUD[p];
            let ready = self.model_ready(i);
            return if ready { b.detail } else { missing(b.claude) }.into();
        }
        self.custom(i)
            .map(|m| m.detail.clone())
            .unwrap_or_else(|| MODELS[i].detail.into())
    }
    fn model_size(&self, i: usize) -> String {
        match self.custom(i) {
            Some(m) if m.bytes > 0 => format!("{:.2} GB", m.bytes as f64 / 1e9),
            Some(_) => "custom".into(),
            None => MODELS[i].size(),
        }
    }
    fn model_ready(&self, i: usize) -> bool {
        if let Some(i) = plan(i) {
            return self.clouds[usize::from(!CLOUD[i].claude)];
        }
        match self.custom(i) {
            Some(m) => self.catalog.has(&m.file, m.bytes),
            None => self.catalog.ready[i],
        }
    }
    // Whether a model manages Agent mode. One the user added is their call.
    fn model_acts(&self, i: usize) -> bool {
        plan(i).is_some() || MODELS.get(i).is_none_or(|m| m.acts)
    }
    // For a model on this PC. One from a plan has no file here.
    fn spec(&self, i: usize) -> Spec {
        let i = if plan(i).is_some() { 0 } else { i };
        match self.custom(i) {
            Some(m) => Spec {
                name: m.name.clone(),
                file: m.file.clone(),
                template: m.template,
                budget: m.template.budget(),
            },
            None => MODELS[i].into(),
        }
    }
    // A models/ filename for a custom model that collides with nothing installed.
    fn unique_file(&self, name: &str) -> String {
        let slug: String = name
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() {
                    ch.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let base = format!("custom-{}", slug.trim_matches('-'));
        let taken = |f: &str| {
            self.data.custom.iter().any(|m| m.file == f) || MODELS.iter().any(|m| m.file == f)
        };
        let mut file = format!("{base}.gguf");
        let mut n = 1;
        while taken(&file) {
            file = format!("{base}-{n}.gguf");
            n += 1;
        }
        file
    }
    fn add_custom(&mut self, source: Source, bytes: u64) {
        let name = match self.cm_name.trim() {
            "" => "Custom model".to_string(),
            s => s.to_string(),
        };
        let file = self.unique_file(&name);
        let template = Template::ALL[self.cm_template].0;
        let detail = format!(
            "Unverified {} model",
            match template {
                Template::Phi => "Phi",
                Template::LlamaThink => "Llama",
                _ => "ChatML",
            }
        );
        self.catalog.start_custom(
            CustomModel {
                name,
                file,
                bytes,
                detail,
                template,
            },
            source,
        );
        self.dialog = Some(Dialog::Models);
    }
    fn chat(&self) -> Option<&Chat> {
        self.private
            .as_ref()
            .or_else(|| self.active.and_then(|i| self.data.chats.get(i)))
    }
    fn project(&self) -> Option<&Project> {
        let id = self.chat().map_or(self.project, |c| c.project);
        self.data.projects.iter().find(|p| p.id == id)
    }
    fn agent_mode(&self) -> bool {
        self.chat().map_or(self.agent, |c| c.agent)
    }
    fn set_agent(&mut self, on: bool) {
        self.notice.clear();
        if on && !self.model_acts(self.model) {
            // The best one that is there: on this PC first, then a plan.
            let clouds = if self.private.is_some() {
                0
            } else {
                CLOUD.len()
            };
            let mut all = [7, 1, 3, 8, 6]
                .into_iter()
                .chain(MODELS.len()..self.model_count())
                .chain(PLAN..PLAN + clouds);
            let old = self.model_name(self.model);
            let Some(i) = all.find(|&i| self.model_ready(i)) else {
                self.notice = format!("{old} cannot work in Agent mode. Install Qwen3 8B.");
                return;
            };
            self.model = i;
            let new = self.model_name(i);
            self.notice = format!("{old} cannot work in Agent mode, so this uses {new}.");
        }
        self.agent = on;
        if self.chat().is_some() {
            self.chat_mut().agent = on;
            self.save();
        }
    }
    fn chat_mut(&mut self) -> &mut Chat {
        if let Some(c) = &mut self.private {
            return c;
        }
        &mut self.data.chats[self.active.unwrap()]
    }
    fn save(&mut self) {
        if self.private.is_none() {
            self.store();
        }
    }
    fn store(&mut self) {
        self.data.model = self.model;
        self.data.effort = self.effort;
        self.unsaved = self
            .vault
            .as_ref()
            .is_none_or(|v| v.save(&self.data).is_err());
    }
    fn reset_input(&mut self, ctx: &Context) {
        self.input.zeroize();
        ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(Id::new("draft")));
        self.focus = true;
    }
    fn switch(&mut self, ctx: &Context, private: bool, index: Option<usize>) {
        if let Some(st) = self.studio.as_mut() {
            if st.busy() {
                return;
            }
            st.clear(ctx);
            self.studio = None;
        }
        if self.busy && (!self.streaming() || private) {
            return;
        }
        self.busy = false;
        if let Some(mut c) = self.private.take() {
            for t in &mut c.turns {
                t.user.zeroize();
                t.answer.zeroize();
                for s in &mut t.steps {
                    s.detail.zeroize();
                    s.reply.zeroize();
                    s.result.zeroize();
                }
            }
            self.model = known(self.data.model, self.model_count() - 1);
            self.effort = self.data.effort.min(2);
        }
        self.notebook_editor = Default::default();
        self.cut = None;
        self.facts = None;
        self.reset_input(ctx);
        // Speech recorded in this chat must not land in the next one.
        self.stop_voice();
        self.agent = false;
        self.always = false;
        self.private = private.then(Chat::default);
        self.active = index;
        self.sync_stream();
        self.project = 0;
        self.notice.clear();
        if !self.busy && self.chat().is_some_and(|c| !c.pending.is_empty()) {
            self.input = self
                .chat_mut()
                .pending
                .drain(..)
                .collect::<Vec<_>>()
                .join("\n\n");
            self.notice = "Recovered queued messages as a draft. Review before sending.".into();
        }
        self.filter.clear();
        self.generation += 1;
        if let Some(t) = self.chat().and_then(|c| c.turns.last()) {
            let model = known(t.model, self.model_count() - 1);
            (self.model, self.effort) = (model, t.effort.min(2));
        } else if private {
            // Nothing said in incognito goes to a company.
            if plan(self.model).is_some() {
                self.model = (0..self.model_count())
                    .find(|&i| self.model_ready(i))
                    .unwrap_or(1);
            }
            // Fresh incognito chats default to an uncensored model when installed.
            if let Some(u) = [7usize, 9, 8].into_iter().find(|&i| self.catalog.ready[i]) {
                self.model = u;
            }
        }
        // Retheme egui-native widgets to the mode accent (orange / purple).
        apply_theme(ctx, self.data.light, self.pal().accent);
    }
    fn submit(&mut self, ctx: &Context, retry: bool) {
        if self.busy {
            return;
        }
        if self.streams.len() >= 4 {
            self.notice = "Four chats are in progress. Wait for a reply.".into();
            return;
        }
        if retry {
            let t = self.chat_mut().turns.pop().unwrap();
            self.input = t.user;
        }
        let q = self.input.trim().to_string();
        if q.is_empty() {
            return;
        }
        let cloud = plan(self.model);
        if cloud.is_some() && self.private.is_some() {
            self.notice = "Incognito only uses models on this PC.".into();
            return;
        }
        if self.agent_mode() && !self.model_acts(self.model) {
            self.set_agent(true);
            if !self.model_acts(self.model) {
                return;
            }
        }
        // The user comes first. It learns from this chat after the next answer.
        self.learn_stop.store(true, Ordering::Relaxed);
        self.learning = None;
        self.reset_input(ctx);
        self.notice.clear();
        if self.private.is_none() {
            let c = match self.active {
                Some(i) => self.data.chats.remove(i),
                None => Chat {
                    id: {
                        let id = self.next_id;
                        self.next_id += 1;
                        id
                    },
                    title: first_title(&q),
                    agent: self.agent,
                    project: self.project,
                    ..Default::default()
                },
            };
            self.data.chats.insert(0, c);
            self.active = Some(0);
        }
        let t = Turn {
            user: q,
            model: self.model,
            // Nobody waits on the phone for a long think.
            effort: if self.voice.is_some() { 0 } else { self.effort },
            ..Default::default()
        };
        self.chat_mut().turns.push(t);
        self.save();
        self.stop = Default::default();
        self.hush();
        self.reading = self.voice.is_some();
        self.spoken = 0;
        let spec = self.spec(self.model);
        let mut memory = if self.agent_mode() {
            String::new()
        } else {
            self.known(cloud.is_some())
        };
        let chat = self.chat().unwrap();
        let turns = &chat.turns;
        let (approve, approvals) = mpsc::channel();
        let tools = chat.agent.then(|| Tools {
            auto: self.data.auto || self.always,
            cwd: if chat.cwd.is_empty() {
                std::env::home_dir().unwrap_or_default()
            } else {
                PathBuf::from(&chat.cwd)
            },
            approvals,
        });
        let q = &turns.last().unwrap().user;
        let mut aside = about::help(q);
        if chat.agent {
            if self.private.is_none() && cloud.is_none() && !self.data.auto && !self.always {
                aside += &self
                    .data
                    .notebook
                    .context(chat.project, q, emancipated::notebook::now());
            }
            if self.private.is_none()
                && let Some(p) = self.project()
            {
                memory = p.instructions.clone();
            }
        } else if self.private.is_none() {
            let id = self.project().map_or(0, |p| p.id);
            let chats = self.data.chats.iter().enumerate();
            let others: Vec<_> = chats
                .filter(|(i, c)| c.project == id && self.active != Some(*i))
                .map(|(_, c)| c)
                .collect();
            match self.project() {
                Some(p) => {
                    let shared = project::context(p, &others, q, cloud.is_some());
                    memory = format!("{memory}\n{shared}");
                }
                None if !self.data.no_learning => {
                    aside += &project::recall(&others, q, cloud.is_some());
                }
                None => {}
            }
        }
        let job = Job {
            route: None,
            turns: turns[turns.len().saturating_sub(25)..].to_vec(),
            memory,
            aside,
            spec,
            stop: self.stop.clone(),
            tools,
            call: self.voice.is_some(),
            keep: self.voice.is_some() && self.private.is_none(),
            direct: None,
            cloud,
        };
        if self.routed && !job.call && job.tools.is_none() && self.private.is_none() {
            self.start_stream(job);
            return;
        }
        self.approve = Some(approve);
        self.busy = self.tx.send(job).is_ok();
        self.status = "Starting…".into();
        if !self.busy {
            self.notice = "Worker unavailable. Restart the app.".into();
        }
    }
    // What the model is told about the user: name, their own note and what was
    // learned. A plan's model gets only what may leave this PC.
    fn known(&mut self, cloud: bool) -> String {
        if self.private.is_some() {
            return String::new();
        }
        if let Some((c, facts)) = &self.facts
            && *c == cloud
        {
            return facts.clone();
        }
        let d = &self.data;
        let mut out = String::new();
        if !d.memory.is_empty() && (!cloud || d.share_memory) {
            out = d.memory.clone();
        }
        if !d.nickname.is_empty() {
            out += &format!("\nCall the user {}, but not in every reply.", d.nickname);
        }
        let facts = d.learned.facts(!cloud, self.project().map_or(0, |p| p.id));
        if !facts.is_empty() {
            out += "\nFrom earlier chats. Use it only where it helps, and trust what the user says now over it:";
            for f in facts {
                out += &format!("\n- {f}");
            }
        }
        let out = out.trim().to_string();
        self.facts = Some((cloud, out.clone()));
        out
    }
    // Look for something to remember in what is new in this chat.
    fn learn(&mut self, ctx: &Context) {
        let busy = self.busy || self.voice.is_some() || self.learning.is_some();
        if busy || self.agent_mode() || self.private.is_some() || self.data.no_learning {
            return;
        }
        let Some(chat) = self.active.and_then(|i| self.data.chats.get(i)) else {
            return;
        };
        // Only turns of the same kind go together: a company never gets to see
        // what was said to a local model.
        let all = chat.turns.len();
        let from = chat.noted.max(all.saturating_sub(24)).min(all);
        let new = &chat.turns[from..];
        let Some(cloud) = new.first().map(|t| plan(t.model).is_some()) else {
            return;
        };
        let alike = |t: &&Turn| plan(t.model).is_some() == cloud;
        let new: Vec<_> = new.iter().take_while(alike).take(8).cloned().collect();
        let (id, project) = self
            .project()
            .map_or((0, String::new()), |p| (p.id, p.name.clone()));
        let noted = from + new.len();
        // Most messages say nothing about the user, so no model needs to look.
        if id == 0 && !new.iter().any(|t| personal(&t.user)) {
            self.chat_mut().noted = noted;
            self.store();
            return self.learn(ctx);
        }
        let facts = self.data.learned.facts(!cloud, id);
        let known: Vec<_> = facts.into_iter().map(String::from).collect();
        let last = new.last().unwrap().model;
        let (name, file, template, budget) = {
            let s = self.spec(self::known(last, self.model_count() - 1));
            (s.name, s.file, s.template, s.budget)
        };
        let spec = move || Spec {
            name: name.clone(),
            file: file.clone(),
            template,
            budget,
        };
        let (wake, stop) = (ctx.clone(), Arc::new(AtomicBool::new(false)));
        self.learn_stop = stop.clone();
        let tx = self.tx.clone();
        let wake = move || wake.request_repaint();
        let rx = engine::learn_from(tx, &new, &known, &project, stop, spec, wake);
        self.learning = Some((rx, known, !cloud, id));
        // If it is interrupted, the next look at this chat starts here again.
        self.pending_noted = (self.generation, noted);
    }
    fn take_learned(&mut self, ctx: &Context) {
        let Some((rx, known, local, id)) = &self.learning else {
            return;
        };
        let reply = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            r => r.unwrap_or_default(),
        };
        self.data.learned.absorb(&reply, known, *local, *id);
        self.learning = None;
        let (chat, noted) = self.pending_noted;
        // It may have been left or deleted since.
        if chat == self.generation && self.active.is_some() {
            self.chat_mut().noted = noted;
        }
        self.store();
        self.learn(ctx);
    }
    fn speech(&self, ctx: &Context, mode: Mode) -> Voice {
        let ctx = ctx.clone();
        Voice::start(&self.root, &self.catalog.folder, mode, move || {
            ctx.request_repaint()
        })
    }
    fn start_voice(&mut self, ctx: &Context) {
        self.mic = None;
        let mode = if self.data.push_to_talk {
            Mode::PushToTalk
        } else {
            Mode::HandsFree
        };
        let voice = self.speech(ctx, mode);
        let fresh = self.chat().is_none_or(|c| c.turns.is_empty());
        let name = match self.private {
            Some(_) => "",
            None => &self.data.nickname,
        };
        let when = std::time::SystemTime::UNIX_EPOCH.elapsed();
        let hello = greeting(fresh, name, when.map_or(0, |t| t.as_secs() as usize));
        voice.say(&hello, self.data.voice);
        self.voice = Some(voice);
        self.muted = false;
        self.since = std::time::Instant::now();
        // Load the model while the greeting plays.
        self.warm_up();
    }
    // Get the model ready before it is asked something.
    fn warm_up(&mut self) {
        if !self.busy && self.model_ready(self.model) {
            let mut memory = self.known(plan(self.model).is_some());
            if self.project().is_some() {
                memory.clear();
            }
            let _ = self.tx.send(Job {
                route: None,
                turns: Vec::new(),
                call: true,
                keep: false,
                memory,
                aside: String::new(),
                spec: self.spec(self.model),
                stop: Default::default(),
                tools: None,
                direct: None,
                cloud: plan(self.model),
            });
        }
    }
    // Write down what the user says, until the button is pressed again.
    fn toggle_mic(&mut self, ctx: &Context) {
        if let Some(m) = &self.mic {
            m.finish();
        } else if self.free.as_ref().is_some_and(|f| f.talk.is_some()) {
            self.start_chat_microphone(ctx);
        } else if !Voice::installed(&self.root) {
            self.notice = "Voice files are missing. Reinstall the app.".into();
        } else if self.catalog.speech_ready() {
            self.notice.clear();
            self.mic = Some(self.speech(
                ctx,
                if self.free.is_some() {
                    Mode::Freebird
                } else {
                    Mode::Dictate
                },
            ));
        } else if self.private.is_some() || self.free.is_some() {
            self.notice = "Set up calls from a regular chat first.".into();
        } else {
            self.dialog = Some(Dialog::Voice);
        }
    }
    fn spoken_task(&mut self, t: String) {
        let words = t.trim().trim_end_matches(['.', '!']).to_ascii_lowercase();
        if matches!(words.as_str(), "stop" | "cancel" | "stop it") {
            self.stop_voice();
            self.tell_freebird("stop");
            return;
        }
        let corrected = voice::correct(&t, &self.data.vocabulary, false);
        if self.free.as_ref().is_some_and(|f| f.talk.is_some()) {
            if !voice::ambient(&t) {
                self.send_talk(&corrected);
            }
            return;
        }
        if let Some(name) = voice::app_proposal(&t, self.data.brave_alias)
            && let Some(f) = self.free.as_mut().filter(|f| !f.busy && !f.asking)
        {
            self.mic = None;
            f.proposal = Some(name);
            f.status = "Review".into();
        } else if corrected != t
            || words
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| matches!(w, "open" | "launch" | "start" | "brace" | "brave"))
        {
            self.mic = None;
            // Never insert unconfirmed speech into a draft or dispatch it as an action.
            self.notice = "Mic off · Please rephrase or type your request.".into();
            #[cfg(not(test))]
            desktop::note(&self.notice);
        } else {
            self.tell_freebird(&t);
        }
    }
    // Speech for the message box, or for Freebird, which works on it in order.
    fn take_dictation(&mut self, ctx: &Context) {
        while let Some(e) = self.mic.as_ref().and_then(|v| v.events.try_recv().ok()) {
            match e {
                voice::Event::Heard(t) if self.free.is_some() => {
                    self.spoken_task(t);
                }
                voice::Event::Heard(t) => {
                    if !self.input.is_empty() && !self.input.ends_with(char::is_whitespace) {
                        self.input.push(' ');
                    }
                    self.input.push_str(&voice::correct(
                        &t,
                        if self.private.is_none() {
                            &self.data.vocabulary
                        } else {
                            ""
                        },
                        false,
                    ));
                    // Typing goes on after the new words.
                    ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(Id::new("draft")));
                    self.focus = true;
                }
                voice::Event::Error(e) => {
                    self.mic = None;
                    #[cfg(not(test))]
                    if self.free.is_some() {
                        desktop::note(&e);
                    }
                    self.notice = e;
                }
                voice::Event::Done => {
                    self.mic = None;
                    if std::mem::take(&mut self.send_heard) {
                        self.submit(ctx, false);
                    }
                }
                voice::Event::Barge(_) => {}
            }
        }
        if self.mic.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
    }
    // Ask for a short name once a new chat has its first answer.
    fn name_chat(&mut self, ctx: &Context) {
        if self.private.is_some() || self.voice.is_some() || self.naming.is_some() {
            return;
        }
        let Some(chat) = self.chat() else { return };
        let Some(t) = chat.turns.first().filter(|t| !t.answer.is_empty()) else {
            return;
        };
        if chat.turns.len() > 3 || chat.title != first_title(&t.user) {
            return;
        }
        let model = known(t.model, self.model_count() - 1);
        // It has just been used, so it is still in memory.
        let (tx, wake, local) = (self.tx.clone(), ctx.clone(), self.spec(model));
        let (name, file) = (local.name, local.file);
        let (template, budget) = (local.template, local.budget);
        let spec = move || Spec {
            name: name.clone(),
            file: file.clone(),
            template,
            budget,
        };
        let name = engine::name_chat(tx, t, spec, move || wake.request_repaint());
        self.naming = Some((name, chat.title.clone()));
    }
    fn take_name(&mut self) {
        let Some((rx, old)) = &self.naming else {
            return;
        };
        match rx.try_recv() {
            Ok(name) => {
                // It may have been renamed, moved or deleted since.
                if let Some(c) = self.data.chats.iter_mut().find(|c| c.title == *old) {
                    c.title = name;
                    self.store();
                }
                self.naming = None;
            }
            Err(mpsc::TryRecvError::Disconnected) => self.naming = None,
            Err(_) => {}
        }
    }
    // Keep the project being edited. A new one opens with an empty chat.
    fn save_project(&mut self, ctx: &Context, id: u64) {
        let (name, instructions) = (self.edit.trim().into(), self.brief.trim().into());
        let new = Project {
            id: match id {
                0 => 1 + self.data.projects.iter().map(|p| p.id).max().unwrap_or(0),
                id => id,
            },
            name,
            instructions,
        };
        match self.data.projects.iter_mut().find(|p| p.id == new.id) {
            Some(p) => *p = new,
            None => {
                if !self.busy {
                    self.switch(ctx, false, None);
                    self.project = new.id;
                }
                self.data.projects.push(new);
            }
        }
        self.store();
    }
    fn delete_chat(&mut self, ctx: &Context, i: usize) {
        if i >= self.data.chats.len()
            || self.streams.contains_key(&self.data.chats[i].id)
            || self.busy && self.active == Some(i)
        {
            return;
        }
        self.data.chats.remove(i);
        match self.active {
            Some(a) if a == i => self.switch(ctx, false, None),
            Some(a) if a > i => self.active = Some(a - 1),
            _ => {}
        }
        self.store();
    }
    // Take a model off this PC. The app can download its own again.
    fn remove_model(&mut self, i: usize) {
        let file = self.spec(i).file;
        // Its file is in use while it is loaded.
        let mut empty = self.spec(i);
        empty.file.clear();
        let _ = self.tx.send(Job {
            route: None,
            turns: Vec::new(),
            call: false,
            keep: false,
            memory: String::new(),
            aside: String::new(),
            spec: empty,
            stop: Default::default(),
            tools: None,
            direct: None,
            cloud: None,
        });
        if self.model == i {
            let other = (0..self.model_count()).find(|&m| m != i && self.model_ready(m));
            self.model = other.unwrap_or(1);
        }
        if let Some(k) = i.checked_sub(MODELS.len()) {
            self.data.custom.remove(k);
            let shift = |m: &mut usize| *m -= usize::from(*m > i && *m < PLAN);
            for t in self.data.chats.iter_mut().flat_map(|c| &mut c.turns) {
                shift(&mut t.model);
            }
            shift(&mut self.model);
            if self.data.brain > LOCAL + i {
                self.data.brain -= 1;
            }
        }
        if self.data.brain == LOCAL + i {
            self.data.brain = 0;
        }
        self.catalog.remove(file);
        self.store();
    }
    fn stop_voice(&mut self) {
        self.mic = None;
        self.send_heard = false;
        self.voice = None;
        self.heard.zeroize();
        self.reading = false;
        self.held = false;
    }
    fn toggle_voice(&mut self, ctx: &Context) {
        if self.voice.is_some() {
            self.interrupt();
            self.stop_voice();
            if !self.busy {
                self.name_chat(ctx);
                self.learn(ctx);
            }
        } else if !Voice::installed(&self.root) {
            self.notice = "Voice files are missing. Reinstall the app.".into();
        } else if self.catalog.speech_ready() {
            self.notice.clear();
            self.start_voice(ctx);
        } else if self.private.is_some() {
            self.notice = "Set up calls from a regular chat first.".into();
        } else {
            self.dialog = Some(Dialog::Voice);
        }
    }
    // Say a line in the chosen voice, on the call or through a temporary player.
    fn sample(&mut self, ctx: &Context) {
        if !self.catalog.speech_ready() || !Voice::installed(&self.root) {
            return;
        }
        if self.voice.is_none() && self.preview.is_none() {
            self.preview = Some(self.speech(ctx, Mode::SpeakOnly));
        }
        let voice = self.data.voice.min(VOICES.len() - 1);
        let line = format!("Hi, I'm {}. It's nice to meet you.", VOICES[voice].name);
        let v = self.voice.as_ref().or(self.preview.as_ref()).unwrap();
        v.hush();
        v.say(&line, voice);
    }
    fn hush(&mut self) {
        self.reading = false;
        if let Some(v) = &self.voice {
            v.hush();
        }
    }
    // Read out what is new in the current reply. `done` includes a last fragment.
    fn read_aloud(&mut self, done: bool) {
        if !self.reading {
            return;
        }
        let answer = self
            .chat()
            .and_then(|c| c.turns.last())
            .map_or("", |t| &t.answer);
        let (part, next) = voice::speakable(answer, self.spoken, done);
        if let Some(v) = &self.voice
            && !part.is_empty()
        {
            v.say(
                &voice::correct(
                    &part,
                    if self.private.is_none() {
                        &self.data.vocabulary
                    } else {
                        ""
                    },
                    true,
                ),
                self.data.voice,
            );
        }
        self.spoken = next;
    }
    fn hold(&mut self, down: bool) {
        if self.held == down {
            return;
        }
        self.held = down;
        if let Some(v) = &self.voice {
            v.hold(down);
        }
        if down {
            self.interrupt();
        }
    }
    // The user started talking: stop reading, and stop writing what they cut off.
    fn interrupt(&mut self) {
        if self.busy && self.reading && !self.asking {
            self.stop.store(true, Ordering::Relaxed);
        }
        self.hush();
    }
    fn listen(&mut self, ctx: &Context) {
        while let Some(e) = self.voice.as_ref().and_then(|v| v.events.try_recv().ok()) {
            match e {
                voice::Event::Barge(unsaid) => {
                    self.interrupt();
                    // The model should know which words were never heard.
                    if self.spoken > 0
                        && let Some(t) = self.chat().and_then(|c| c.turns.last())
                        && t.steps.is_empty()
                    {
                        let to = self.spoken.saturating_sub(unsaid).min(t.answer.len());
                        let to = t.answer.floor_char_boundary(to);
                        if unsaid > 0 || to < t.answer.len() {
                            self.cut = Some(to);
                        }
                    }
                }
                voice::Event::Done => self.stop_voice(),
                voice::Event::Heard(t) => {
                    if !self.heard.is_empty() {
                        self.heard.push(' ');
                    }
                    self.heard.push_str(&t);
                    // They kept talking before the answer began: answer it all together.
                    if self.reading && self.spoken == 0 && !self.asking {
                        self.stop.store(true, Ordering::Relaxed);
                    }
                }
                voice::Event::Error(e) => {
                    self.stop_voice();
                    self.notice = e;
                }
            }
        }
        if let Some(voice::Event::Error(e)) =
            self.preview.as_ref().and_then(|v| v.events.try_recv().ok())
        {
            self.notice = e;
        }
        self.read_aloud(!self.busy);
        self.reading &= self.busy;
        self.take_dictation(ctx);
        if !self.busy
            && let Some(to) = self.cut.take()
            && let Some(t) = self.chat().and_then(|c| c.turns.last())
            && to < t.answer.len()
        {
            let t = self.chat_mut().turns.last_mut().unwrap();
            t.answer.truncate(to);
            t.answer = format!("{}…", t.answer.trim_end());
        }
        // Never treat speech as an answer to an approval: leave it as a draft.
        if !self.heard.is_empty() && self.dialog.is_none() && (!self.busy || self.asking) {
            if !self.input.is_empty() {
                self.input.push(' ');
            }
            self.input.push_str(&self.heard);
            self.heard.zeroize();
            if !self.busy {
                if let Some(c) = self.chat()
                    && let Some(t) = c.turns.last()
                    && t.answer.is_empty()
                    && t.steps.is_empty()
                    && self.stop.load(Ordering::Relaxed)
                {
                    let t = self.chat_mut().turns.pop().unwrap();
                    self.input = format!("{} {}", t.user, self.input);
                }
                self.submit(ctx, false);
            }
        }
        if self.voice.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
    }
    // Where Freebird's brain comes from, by its number in the library.
    fn brain_name(&self, i: usize) -> String {
        match i.checked_sub(LOCAL) {
            Some(m) => self.model_name(m.min(self.model_count() - 1)),
            None => CLOUD[i.min(CLOUD.len() - 1)].name.into(),
        }
    }
    fn open_freebird(&mut self, ctx: &Context) {
        if self.studio.is_some() || self.free.is_some() {
            return;
        }
        if self.busy || self.mic.is_some() || self.voice.is_some() || !self.streams.is_empty() {
            self.notice = "Finish active chats before launching Freebird.".into();
            return;
        }
        if self.private.is_some() {
            self.notice = "Freebird is off in Incognito. Leave it first.".into();
            return;
        }
        self.desktop_mic_once = false;
        if self.data.free_voice && self.chat_blocker().is_none() {
            self.begin_freebird(ctx);
            return;
        }
        self.find_clouds();
        self.inner = false;
        self.dialog = Some(Dialog::Freebird);
    }
    // Never use a saved desktop provider as a fallback for a missing voice model.
    fn freebird_target(&self) -> Option<usize> {
        if self.data.free_voice {
            return self.voice_model().map(|i| LOCAL + i);
        }
        let i = self.data.brain;
        match i.checked_sub(LOCAL) {
            Some(m) => (m < self.model_count() && self.model_ready(m)).then_some(i),
            None => CLOUD
                .get(i)
                .filter(|_| self.model_ready(PLAN + i))
                .map(|_| i),
        }
    }
    fn begin_freebird(&mut self, ctx: &Context) {
        if self.private.is_some() || self.studio.is_some() || self.free.is_some() {
            return;
        }
        let Some(which) = self.freebird_target() else {
            self.notice = "Choose an available model for this mode.".into();
            return;
        };
        self.stop_voice();
        self.dialog = None;
        self.notice.clear();
        let draft = std::mem::take(&mut self.input);
        let make: Box<dyn Fn() -> Result<Brain, String> + Send> = match which.checked_sub(LOCAL) {
            None => Box::new(move || Brain::freebird(&CLOUD[which])),
            Some(i) => {
                let tx = self.tx.clone();
                let (name, file) = (self.spec(i).name, self.spec(i).file);
                let (template, budget) = (self.spec(i).template, self.spec(i).budget);
                Box::new(move || {
                    let (name, file) = (name.clone(), file.clone());
                    Ok(Brain::local(engine::direct(tx.clone(), move || Spec {
                        name: name.clone(),
                        file: file.clone(),
                        template,
                        budget,
                    })))
                })
            }
        };
        let wake = ctx.clone();
        let mut reviewed = Learned::default();
        if which >= LOCAL && self.data.free_personal {
            for line in self.data.examples.lines() {
                reviewed.note(line, true, 0);
            }
        }
        let learned = Arc::new(std::sync::Mutex::new(reviewed));
        let session = freebird::Session::reviewed(make, learned, which >= LOCAL, move || {
            wake.request_repaint()
        });
        let (old, screen) = ctx.input(|i| {
            let v = i.viewport();
            (
                v.outer_rect.map(|r| (r, v.maximized.unwrap_or(false))),
                v.monitor_size.unwrap_or(vec2(1920., 1080.)),
            )
        });
        desktop::light_cards(self.data.light);
        let chat = self.data.free_voice;
        if chat {
            let _ = self.tx.send(Job {
                route: None,
                turns: vec![],
                call: false,
                keep: false,
                memory: String::new(),
                aside: String::new(),
                spec: self.spec(which - LOCAL),
                stop: Default::default(),
                tools: None,
                direct: None,
                cloud: None,
            });
        }
        self.free = Some(Free {
            talk: chat.then(talk::Talk::default),
            proposal: None,
            session,
            status: String::new(),
            asking: false,
            busy: false,
            old,
            draft,
            previous_size: ctx.content_rect().size(),
            region: None,
            original_big: None,
            original_small: bird::small(self.owner),
        });
        let desktop_mic = std::mem::take(&mut self.desktop_mic_once);
        if chat {
            self.start_chat_microphone(ctx);
        } else if desktop_mic {
            self.toggle_mic(ctx);
        }
        self.focus = !chat;
        for c in [
            ViewportCommand::Maximized(false),
            ViewportCommand::Title("Freebird · Emancipated".into()),
            ViewportCommand::Icon(Some(Arc::new(bird::icon()))),
            ViewportCommand::MinInnerSize(BAR),
            ViewportCommand::Decorations(false),
            ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop),
            ViewportCommand::InnerSize(BAR),
            ViewportCommand::OuterPosition(pos2((screen.x - BAR.x) / 2., 8.)),
            ViewportCommand::Focus,
        ] {
            ctx.send_viewport_cmd(c);
        }
    }
    fn end_freebird(&mut self, ctx: &Context) {
        let Some(free) = self.free.take() else {
            return;
        };
        self.stop_voice();
        desktop::clear();
        self.input.zeroize();
        ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(Id::new("free-input")));
        self.notice.clear();
        if free.region.is_some() {
            bird::unclip(self.owner);
        }
        if let Some(original) = free.original_big {
            bird::set_large(self.owner, original);
        }
        self.input = free.draft;
        self.focus = true;
        for c in [
            ViewportCommand::Title(" ".into()),
            ViewportCommand::Icon(Some(Arc::new(app_icon()))),
            ViewportCommand::WindowLevel(WindowLevel::Normal),
            ViewportCommand::Decorations(true),
            ViewportCommand::MinInnerSize(SMALLEST),
        ] {
            ctx.send_viewport_cmd(c);
        }
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(free.previous_size.max(SMALLEST)));
        if let Some((place, maximized)) = free.old {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(place.min));
            ctx.send_viewport_cmd(ViewportCommand::Maximized(maximized));
        }
    }
    fn tell_freebird(&mut self, task: &str) {
        let task = task.trim();
        let Some(free) = self.free.as_mut().filter(|_| !task.is_empty()) else {
            return;
        };
        let word = task.trim_end_matches(['.', '!']).to_lowercase();
        if ["stop", "cancel", "stop it"].contains(&word.as_str()) {
            free.proposal = None;
            if let Some(talk) = free.talk.as_mut() {
                talk.cancel();
                free.busy = false;
                free.status.clear();
                desktop::clear();
                if let Some(m) = &self.mic {
                    m.mute(false);
                }
            } else if free.busy {
                free.session.stop();
            }
            return;
        }
        if free.talk.is_some() {
            self.send_talk(task);
            return;
        }
        free.session.tell(task, free.busy);
        free.busy = true;
        free.status = "Looking".into();
    }
    fn tick_freebird(&mut self) {
        let Some(free) = &mut self.free else { return };

        while let Ok(e) = free.session.events.try_recv() {
            match e {
                // What it says and asks is drawn on the screen by the session.
                Reply::Text(_) | Reply::Step(_) => free.status = "Working".into(),
                Reply::Ask => {
                    free.asking = true;
                    free.status = "Needs your approval".into();
                    continue;
                }
                Reply::Status(s) => free.status = s,
                Reply::Error(_) => {
                    free.busy = false;
                    free.status = "Task failed".into();
                }
                Reply::End { .. } => {
                    free.busy = false;
                    free.status.clear();
                }
                _ => {}
            }
            free.asking = false;
        }
    }
    // The existing app window becomes the session bar. No separate overlay process.
    fn freebird_bar(&mut self, ui: &mut Ui) {
        // The viewport applied the session icon in the preceding frame.
        if let Some(free) = self.free.as_mut()
            && free.original_big.is_none()
        {
            free.original_big = bird::use_window_icon(self.owner, free.original_small);
        }
        let c = self.pal();
        let ctx = ui.ctx().clone();
        let r = ui.max_rect();
        let p = ui.painter().clone();
        let voice_index = self
            .free
            .as_ref()
            .filter(|f| f.talk.is_some())
            .and_then(|_| self.voice_model());
        let name = self.brain_name(voice_index.map_or(self.data.brain, |i| LOCAL + i));
        let free = self.free.as_mut().unwrap();
        let scale = ctx.pixels_per_point();
        let pixels = [
            (r.width() * scale).round() as i32,
            (r.height() * scale).round() as i32,
        ];
        if free.region != Some(pixels) && r.height() < 150. && bird::clip(self.owner, pixels, scale)
        {
            free.region = Some(pixels);
        }

        let (busy, asking) = (free.busy, free.asking);
        let proposal = free.proposal;
        let chat = free.talk.is_some();
        let local = chat || self.data.brain >= LOCAL;
        let tint = c.accent;
        let mic = self.mic.is_some();
        let status = if asking {
            "Approval"
        } else if mic && busy && chat {
            "Muted during reply"
        } else if mic && busy {
            "Mic on · Busy"
        } else if mic {
            "Listening"
        } else if !free.status.is_empty() {
            &free.status
        } else if busy {
            "Working"
        } else {
            "Ready"
        };
        let y = r.bottom() - 22.;
        let bar = rect(r.left(), y - 22., r.width(), 44.);
        p.rect_filled(bar, 22, c.card);
        p.rect_stroke(bar, 22, Stroke::new(1.0_f32, c.edge), StrokeKind::Inside);
        let close = mouse(ui, "free-exit", rect(r.right() - 36., y - 16., 32., 32.))
            .on_hover_text("Close Freebird and return to chat");
        close.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "End Freebird session"));
        if close.hovered() || close.has_focus() {
            p.circle_filled(close.rect.center(), 14., c.fill);
        }
        glyph(
            &p,
            close.rect.center(),
            Glyph::Close,
            if close.has_focus() { tint } else { c.dim },
        );
        let center = pos2(r.center().x, r.top() + 19.);
        let provider = if local { "Local" } else { "Cloud" };
        let brain = ui
            .interact(
                Rect::from_center_size(center, vec2(38., 38.)),
                ui.id().with("free-brain"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::Grab)
            .on_hover_text(format!(
                "Freebird · {provider} · {name} · Drag to move or click to end and change model"
            ));
        brain.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                true,
                "Freebird · End session and change model",
            )
        });
        if brain.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        p.circle_filled(center, 19., c.card);
        p.circle_filled(
            center,
            18.,
            tint.gamma_multiply(if brain.hovered() || mic { 0.18 } else { 0.07 }),
        );
        p.circle_stroke(
            center,
            18.,
            Stroke::new(
                1.0_f32,
                if mic || brain.has_focus() {
                    tint
                } else {
                    c.edge
                },
            ),
        );
        bird::mark(&p, center, 24., tint);
        if !asking && proposal.is_none() {
            let area = rect(r.left() + 7., y - 16., 72., 32.);
            let state = if mic && busy && chat {
                "Muted"
            } else if mic
                && self
                    .mic
                    .as_ref()
                    .is_some_and(|m| m.state() == State::Loading)
            {
                "Starting"
            } else if mic {
                "Mic on"
            } else if chat {
                "Mic off"
            } else if busy {
                "Busy"
            } else if free.status.is_empty() && !local {
                "Cloud"
            } else {
                status
            };
            p.circle_filled(
                area.left_center() + vec2(8., 0.),
                3.,
                if mic && !(chat && busy) { c.down } else { tint },
            );
            ink_text(
                &p.with_clip_rect(area),
                area.left_center() + vec2(16., 0.),
                Align2::LEFT_CENTER,
                brief(state, 8),
                ui_font(12.),
                c.ink,
            );
            ui.interact(area, ui.id().with("state"), Sense::hover())
                .on_hover_text(format!("{provider} · {name} · {status}"));
        }
        let escape = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if close.clicked() || brain.clicked() || escape && !busy && !mic && proposal.is_none() {
            self.end_freebird(&ctx);
            if brain.clicked() {
                self.find_clouds();
                self.inner = false;
                self.desktop_mic_once = false;
                self.dialog = Some(Dialog::Freebird);
            }
            return;
        }
        let button = |id: &str, area: Rect, label: &str, bg: Color32, fg: Color32, tip: &str| {
            let hit = mouse(ui, id, area).on_hover_text(tip);
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
            p.rect_filled(area, 17, bg);
            if hit.has_focus() || hit.hovered() {
                p.rect_stroke(
                    area.expand(1.),
                    18,
                    Stroke::new(1.5_f32, tint),
                    StrokeKind::Outside,
                );
            }
            p.text(
                area.center() - vec2(0., 1.),
                Align2::CENTER_CENTER,
                label,
                ui_font(13.),
                fg,
            );
            hit.clicked()
        };
        let stop = busy
            && button(
                "free-stop",
                rect(r.right() - 98., y - 16., 59., 32.),
                "Stop",
                c.down,
                if self.data.light {
                    Color32::WHITE
                } else {
                    Color32::BLACK
                },
                if hints(&ctx) {
                    "Stop task and microphone · Esc"
                } else {
                    "Stop task and microphone"
                },
            );
        if stop || escape {
            self.stop_voice();
            let f = self.free.as_mut().unwrap();
            if f.proposal.take().is_some() {
                f.status.clear();
            }
            if let Some(talk) = f.talk.as_mut() {
                talk.cancel();
                f.busy = false;
                f.status.clear();
                desktop::clear();
            } else if busy {
                f.session.stop();
                if asking {
                    f.session.answer(Approval::No);
                }
                f.asking = false;
                f.status = "Stopping".into();
            }
            return;
        }
        if asking {
            self.stop_voice();
            p.text(
                pos2(r.left() + 18., y),
                Align2::LEFT_CENTER,
                "Review",
                ui_font(14.),
                c.ink,
            );
            for (x, label, value) in [(171., "Deny", Approval::No), (244., "Allow", Approval::Yes)]
            {
                if button(
                    label,
                    rect(r.right() - x, y - 17., 68., 34.),
                    label,
                    c.fill,
                    c.ink,
                    label,
                ) {
                    let f = self.free.as_mut().unwrap();
                    f.session.answer(value);
                    f.asking = false;
                    f.status = "Working".into();
                }
            }
            return;
        }
        if let Some(app) = proposal {
            p.text(
                pos2(r.left() + 18., y),
                Align2::LEFT_CENTER,
                format!("Open {app} locally?"),
                ui_font(14.),
                c.ink,
            );
            let cancel = button(
                "dismiss",
                rect(r.right() - 181., y - 16., 70., 32.),
                "Cancel",
                c.fill,
                c.ink,
                "Cancel launch",
            );
            let launch = button(
                "launch",
                rect(r.right() - 107., y - 16., 66., 32.),
                "Open",
                c.fill,
                c.ink,
                "Confirm local launch",
            );
            if cancel || launch {
                let f = self.free.as_mut().unwrap();
                f.proposal = None;
                f.status = if cancel {
                    "Cancelled"
                } else {
                    let executable = match app {
                        "Brave" => {
                            r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe"
                        }
                        "Calculator" => r"C:\Windows\System32\calc.exe",
                        "Notepad" => r"C:\Windows\System32\notepad.exe",
                        _ => return,
                    };
                    if std::process::Command::new(executable).spawn().is_ok() {
                        "Started"
                    } else {
                        "Launch failed"
                    }
                }
                .into();
            }
            return;
        }
        let go = Rect::from_center_size(
            pos2(r.right() - 56. - if busy { 63. } else { 0. }, y),
            vec2(34., 34.),
        );
        let mic_rect = go.translate(vec2(-38., 0.));
        let field = Rect::from_min_max(
            pos2(r.left() + 79., y - 16.),
            pos2(mic_rect.left() - 5., y + 16.),
        );
        let id = Id::new("free-input");
        let enter = ctx.memory(|m| m.has_focus(id))
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        let hint = if !self.notice.is_empty() {
            self.notice.as_str()
        } else if chat {
            "Type a message"
        } else if busy {
            "Add a follow-up…"
        } else {
            "What should I do?"
        };
        p.rect_filled(field, 18, c.fill.gamma_multiply(0.65));
        p.rect_stroke(
            field,
            18,
            Stroke::new(
                1.0_f32,
                if ctx.memory(|m| m.has_focus(id)) {
                    tint.gamma_multiply(0.65)
                } else {
                    c.edge
                },
            ),
            StrokeKind::Inside,
        );
        let edit = ui.put(
            field.shrink2(vec2(13., 4.)),
            TextEdit::singleline(&mut self.input)
                .id(id)
                .frame(false)
                .char_limit(24000)
                .vertical_align(Align::Center)
                .font(FontId::proportional(14.))
                .hint_text(text(hint, 14., c.dim)),
        );
        if self.focus {
            edit.request_focus();
            self.focus = false;
        }
        self.mic_button(ui, mic_rect);
        let hit = mouse(ui, "free-go", go).on_hover_text(if hints(&ctx) {
            "Send task · Enter"
        } else {
            "Send task"
        });
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Send Freebird task"));
        let can_send = !(chat && busy) && !self.input.trim().is_empty();
        round_action(&p, &hit, Glyph::Send, can_send, c);
        if can_send && (hit.clicked() || enter) {
            let task = std::mem::take(&mut self.input);
            self.tell_freebird(&task);
            edit.request_focus();
        }
    }
    // External tool setup is separate from the Freebird session.
    fn connections(&mut self, ui: &mut Ui, c: Palette) {
        ui.label(text("Other AI tools", 12., c.accent).font(ui_font(12.)));
        ui.label(text("Let Claude Code, ChatGPT and other tools on this PC use your local models, see your screen and run Freebird tasks through MCP. Risky actions still ask you first.",13.,c.dim));
        let server = self.root.join("emancipated-cli.exe");
        ui.horizontal(|ui| {
            for (label, chatgpt) in [("ADD TO CLAUDE CODE", false), ("ADD TO CHATGPT", true)] {
                if ui.button(label).clicked() {
                    let (linked, server, ctx) =
                        (self.linked.clone(), server.clone(), ui.ctx().clone());
                    *linked.lock().unwrap() = "Connecting…".into();
                    std::thread::spawn(move || {
                        let note = freebird::connect(chatgpt, &server);
                        *linked.lock().unwrap() = note;
                        ctx.request_repaint();
                    });
                }
            }
            if ui
                .button("COPY SETUP")
                .on_hover_text("For any other MCP tool")
                .clicked()
            {
                ui.ctx().copy_text(freebird::setup(&server));
                *self.linked.lock().unwrap() =
                    "Copied. Paste it into the tool's MCP settings.".into();
            }
        });
        let note = self.linked.lock().unwrap().clone();
        if !note.is_empty() {
            ui.label(text(note, 13., c.accent));
        }
    }
    fn freebird_setup(&mut self, ui: &mut Ui, c: Palette) {
        if ui
            .add(Button::new("Window reader  ·  Local only").corner_radius(16))
            .clicked()
        {
            self.dialog = Some(Dialog::Reader);
        }
        self.hands_free_setting(ui, c);
        if self.data.free_voice {
            ui.label(text(
                "Desktop mode is paused. Turn hands-free chat off to use Claude, GPT or another desktop model.",
                14.,
                c.dim,
            ));
            return;
        }
        ui.add_space(5.);
        let selected = self.freebird_target().map_or_else(
            || "Choose an available model".to_owned(),
            |i| self.brain_name(i),
        );
        ui.label(text(format!("Desktop mode · {selected}"), 15., c.accent));
        preference(
            ui,
            &mut self.desktop_mic_once,
            "Desktop microphone this time only (not hands-free chat)",
            c,
        );
        ui.label(text("Freebird can see your screen, use apps, edit files and run commands. Stop cancels the task and microphone.", 14., c.dim));
        ui.label(text("Claude and GPT receive screen images and requests through your account. Close private windows first. Sign-in, access and plan limits are checked by the provider.", 13., c.dim));
        for (i, b) in CLOUD.iter().enumerate() {
            let ready = self.model_ready(PLAN + i);
            let detail = if ready { b.detail } else { missing(b.claude) };
            if option(ui, self.data.brain == i, b.name, detail, c) && ready {
                self.data.brain = i;
                self.save();
            }
        }
        for i in 0..self.model_count() {
            // Models that always think first are too slow for this.
            if self.model_ready(i) && self.model_acts(i) && self.spec(i).budget[0] == 0 {
                let name = self.model_name(i);
                let detail = "On this PC · private · simple tasks only, makes more mistakes";
                if option(ui, self.data.brain == LOCAL + i, &name, detail, c) {
                    self.data.brain = LOCAL + i;
                    self.save();
                }
            }
        }
        ui.add_space(4.);
        let skills = self.data.learned.skills.len();
        let detail = format!("{skills} skills so far. See, change or delete them here.");
        if option(ui, false, "Memory and skills", &detail, c) {
            self.dialog = Some(Dialog::Memory);
        }
    }
    fn decide(&mut self, choice: Approval) {
        self.always |= choice == Approval::Always;
        self.asking = false;
        self.status = "Working…".into();
        if let Some(tx) = &self.approve {
            let _ = tx.send(choice);
        }
    }
    fn tick(&mut self, ctx: &Context) {
        self.poll_streams(ctx);
        while self.busy && !self.streaming() {
            match self.rx.try_recv() {
                Ok(Reply::Status(s)) => self.status = s,
                Ok(Reply::Text(t)) => {
                    let a = &mut self.chat_mut().turns.last_mut().unwrap().answer;
                    if a.is_empty() {
                        a.push_str(t.trim_start());
                    } else {
                        a.push_str(&t);
                    }
                }
                Ok(Reply::Step(s)) => {
                    self.read_aloud(true);
                    self.spoken = 0;
                    let t = self.chat_mut().turns.last_mut().unwrap();
                    t.answer.clear();
                    t.steps.push(s);
                    self.status = "Working…".into();
                }
                Ok(Reply::Ask) => {
                    self.asking = true;
                    if self.reading
                        && let Some(v) = &self.voice
                    {
                        v.say(
                            "I need your okay for this one. Check the screen.",
                            self.data.voice,
                        );
                    }
                }
                Ok(Reply::Result(r)) => {
                    let t = self.chat_mut().turns.last_mut().unwrap();
                    t.steps.last_mut().unwrap().result = r;
                }
                Ok(Reply::Cwd(dir)) => self.chat_mut().cwd = dir.to_string_lossy().into(),
                Ok(Reply::End {
                    speed,
                    limited,
                    trimmed,
                }) => {
                    let t = self.chat_mut().turns.last_mut().unwrap();
                    t.speed = speed;
                    t.limited = limited;
                    t.trimmed = trimmed;
                    self.busy = false;
                    if self.stop.load(Ordering::Relaxed) && self.voice.is_none() {
                        self.notice = "Stopped.".into();
                    }
                    self.save();
                    self.name_chat(ctx);
                    self.learn(ctx);
                }
                Ok(Reply::Error(e)) => {
                    self.busy = false;
                    self.notice = e;
                    self.save();
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    self.busy = false;
                    self.notice = "Inference stopped unexpectedly. Restart the app.".into();
                }
            }
        }
        self.asking &= self.busy;
        self.take_learned(ctx);
    }

    fn sidebar(&mut self, ui: &mut Ui, r: Rect) {
        let c = self.pal();
        let p = ui.painter().clone();
        let ctx = ui.ctx().clone();
        let (x, y, w) = (r.left(), r.top(), r.width());
        let private = self.private.is_some();
        p.rect_filled(r, 0, c.card.gamma_multiply(0.88));
        let edge = Stroke::new(1.0_f32, c.edge.gamma_multiply(0.54));
        let grid = Stroke::new(1.0_f32, c.grid);
        p.vline(r.right(), r.y_range(), edge);
        let home = mouse(ui, "home", rect(x, y, w - 46., 60.)).on_hover_text("New chat");
        if home.clicked() {
            self.switch(&ctx, private, None);
        }
        logo(&p, pos2(x + 28., y + 30.), 20., c.accent);
        let word = p.text(
            pos2(x + 50., y + 30.),
            Align2::LEFT_CENTER,
            "EMANCIPATED",
            title(if w < 230. { 13. } else { 15. }),
            if home.hovered() { c.accent } else { c.ink },
        );
        if w >= 230. && ctx.input(|i| i.time % 1.1) < 0.55 {
            p.rect_filled(
                rect(word.right() + 2., word.center().y + 7., 10., 2.),
                0,
                c.accent,
            );
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(275));
        let close = rect(r.right() - 46., y + 10., 38., 40.);
        let hit = mouse(ui, "hide", close).on_hover_text("Hide sidebar");
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Collapse sidebar"));
        glyph(
            &p,
            close.center(),
            Glyph::Collapse,
            if hit.hovered() || hit.has_focus() {
                c.accent
            } else {
                c.dim
            },
        );
        if hit.clicked() {
            self.collapsed = true;
        }
        for (i, name) in [
            if private {
                "New private chat"
            } else {
                "New chat"
            },
            "Studio",
            "Freebird",
        ]
        .into_iter()
        .enumerate()
        {
            if i == 1 && self.data.hide_studio {
                continue;
            }
            let slot = if i == 2 && self.data.hide_studio {
                1
            } else {
                i
            };
            let row = rect(x + 9., y + 63. + slot as f32 * 40., w - 18., 36.);
            let hit = mouse(ui, ("nav", i), row);
            let disabled = i == 2 && (private || self.studio.is_some())
                || self.studio.as_ref().is_some_and(|s| s.busy());
            let active = if self.studio.is_some() {
                i == 1
            } else {
                i == 0 && self.active.is_none()
            };
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, !disabled, name));
            let highlighted = hit.has_focus() || hit.hovered();
            if active || highlighted && !disabled {
                p.rect_filled(
                    row,
                    7,
                    if active {
                        c.pick.gamma_multiply(0.13)
                    } else {
                        c.fill.gamma_multiply(0.55)
                    },
                );
            }
            if hit.has_focus() {
                p.rect_stroke(row, 7, Stroke::new(1.0_f32, c.accent), StrokeKind::Inside);
            }
            let color = if disabled {
                c.dim
            } else if active || highlighted {
                c.accent
            } else {
                c.ink
            };
            glyph(
                &p,
                row.left_center() + vec2(18., 0.),
                [Glyph::New, Glyph::Studio, Glyph::Bird][i],
                color,
            );
            ink_text(
                &p,
                row.left_center() + vec2(36., 0.),
                Align2::LEFT_CENTER,
                name,
                ui_font(14.),
                color,
            );
            if hints(&ctx) && !(i == 0 && private && w < 230.) {
                p.text(
                    row.right_center() - vec2(10., 1.),
                    Align2::RIGHT_CENTER,
                    ["Ctrl+N", "Ctrl+Shift+S", "Alt+B"][i],
                    FontId::proportional(12.),
                    c.dim,
                );
            }
            if hit.clicked() && !disabled {
                match i {
                    0 => self.switch(&ctx, private, None),
                    1 => self.open_studio(),
                    _ => self.open_freebird(&ctx),
                }
            }
        }
        let y = if self.data.hide_studio { y - 40. } else { y };
        p.hline((x + 18.)..=(x + w - 18.), y + 194., grid);
        let bottom = r.bottom() - 104.;
        p.hline(r.x_range(), bottom, edge);
        let dot = pos2(x + 22., bottom + 25.);
        glow(&p, dot, 15., c.accent);
        p.circle_filled(dot, 3.5, c.accent);
        p.text(
            dot + vec2(14., 0.),
            Align2::LEFT_CENTER,
            if self.catalog.running() {
                "Installing model"
            } else if let Some(i) = plan(self.model) {
                if CLOUD[i].claude {
                    "Using Claude"
                } else {
                    "Using ChatGPT"
                }
            } else {
                "Local inference"
            },
            ui_font(12.),
            c.dim,
        );

        let settings = rect(x + 10., r.bottom() - 52., w - 20., 40.);
        let hit = mouse(ui, "settings", settings);
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Settings"));
        let ink = if hit.hovered()
            || hit.has_focus()
            || hit.is_pointer_button_down_on()
            || self.dialog == Some(Dialog::Settings)
        {
            let tint = if hit.is_pointer_button_down_on() {
                0.18
            } else {
                0.08
            };
            p.rect_filled(settings, 13, c.soft.lerp_to_gamma(c.accent, tint));
            if hit.has_focus() {
                p.rect_stroke(
                    settings,
                    13,
                    Stroke::new(1.0_f32, c.accent),
                    StrokeKind::Inside,
                );
            }
            c.accent
        } else {
            c.ink
        };
        glyph(
            &p,
            settings.left_center() + vec2(20., 0.),
            Glyph::Settings,
            ink,
        );
        ink_text(
            &p,
            settings.left_center() + vec2(41., 0.),
            Align2::LEFT_CENTER,
            "Settings",
            ui_font(14.),
            ink,
        );
        if hit.clicked() {
            self.dialog = Some(Dialog::Settings);
        }
        let label = pos2(x + 18., y + 220.);
        if private {
            p.text(
                label,
                Align2::LEFT_CENTER,
                "Incognito",
                ui_font(12.),
                c.accent,
            );
            let mut pane = box_ui(
                ui,
                "temporary",
                rect(x + 18., y + 244., w - 36., bottom - y - 246.),
            );
            pane.label(text(
                "History, memory and clipboard copying are off.",
                14.,
                c.ink,
            ));
            pane.label(text("Starting another chat, leaving incognito or closing the app discards this session.",13.,c.dim));
            return;
        }
        let search = rect(x + 18., y + 210., w - 36., 35.);
        p.rect_filled(search, 7, c.soft.gamma_multiply(0.72));
        glyph(
            &p,
            search.left_center() + vec2(16., 0.),
            Glyph::Search,
            c.dim,
        );
        let mut edit = box_ui(ui, "search", search.shrink2(vec2(31., 8.)));
        let response = edit.add(
            TextEdit::singleline(&mut self.filter)
                .frame(false)
                .font(FontId::proportional(13.))
                .hint_text(text("Search chats", 13., c.dim)),
        );
        p.rect_stroke(
            search,
            7,
            Stroke::new(
                1.0_f32,
                if response.has_focus() {
                    c.accent
                } else {
                    c.edge.gamma_multiply(0.52)
                },
            ),
            StrokeKind::Inside,
        );
        if !self.filter.is_empty() {
            let clear = rect(search.right() - 28., search.top(), 28., 35.);
            p.text(
                clear.center(),
                Align2::CENTER_CENTER,
                "×",
                ui_font(16.),
                c.dim,
            );
            if mouse(ui, "clear-search", clear).clicked() {
                self.filter.clear();
            }
        }
        let mut area = box_ui(ui, "history", rect(x, y + 253., w, bottom - y - 257.));
        let q = self.filter.to_lowercase();
        let has = |s: &str| s.to_lowercase().contains(&q);
        let open = self.project().map(|p| p.id);
        let projects = &self.data.projects;
        let mut pick = None;
        ScrollArea::vertical().show(&mut area, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let mut chat = |ui: &mut Ui, i: usize, inset: f32| {
                let chat = &self.data.chats[i];
                let row = list_row(
                    ui,
                    w,
                    inset,
                    &chat.title,
                    self.studio.is_none() && self.active == Some(i),
                    c,
                );
                row.context_menu(|ui| {
                    for (label, d) in [("Rename", Dialog::Rename), ("Delete", Dialog::Delete)] {
                        if ui.button(label).clicked() {
                            pick = Some(Pick::Show(d, i));
                        }
                    }
                    for p in projects.iter().filter(|p| p.id != chat.project) {
                        if ui
                            .button(format!("Move to {}", brief(&p.name, 24)))
                            .clicked()
                        {
                            pick = Some(Pick::Move(i, p.id));
                        }
                    }
                    if chat.project != 0 && ui.button("Take out of project").clicked() {
                        pick = Some(Pick::Move(i, 0));
                    }
                });
                if row.on_hover_text(&chat.title).clicked() {
                    pick = Some(Pick::Chat(i));
                }
            };
            let chats = self.data.chats.iter().enumerate();
            if !q.is_empty() {
                let mut found = false;
                for (i, a) in chats {
                    if has(&a.title) || a.turns.iter().any(|t| has(&t.user) || has(&t.answer)) {
                        found = true;
                        chat(ui, i, 18.);
                    }
                }
                if !found {
                    list_head(ui, w, "No matching chats", "", c);
                }
                return;
            }
            let home = |a: &Chat| projects.iter().find(|p| p.id == a.project).map(|p| p.id);
            let mut chosen = None;
            let add = list_head(ui, w, "Projects", "+", c).on_hover_text("New project");
            if add.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                chosen = Some(Pick::Show(Dialog::Project(0), 0));
            }
            for p in projects {
                let on = open == Some(p.id);
                let row = list_row(ui, w, 40., &p.name, on && self.active.is_none(), c);
                let color = if on && self.active.is_none() {
                    Color32::BLACK
                } else {
                    c.accent
                };
                folder(ui.painter(), row.rect.left_center() + vec2(26., 0.), color);
                row.context_menu(|ui| {
                    for (label, d) in [
                        ("Edit", Dialog::Project(p.id)),
                        ("Delete", Dialog::DropProject(p.id)),
                    ] {
                        if ui.button(label).clicked() {
                            chosen = Some(Pick::Show(d, 0));
                        }
                    }
                });
                if row.on_hover_text("New chat in this project").clicked() {
                    chosen = Some(Pick::Project(p.id));
                }
                if on {
                    for (i, _) in chats.clone().filter(|(_, a)| home(a) == open) {
                        chat(ui, i, 40.);
                    }
                }
            }
            let loose: Vec<_> = chats.filter(|(_, a)| home(a).is_none()).collect();
            list_head(ui, w, "Past chats", &format!("{:02}", loose.len()), c);
            for (i, _) in loose {
                chat(ui, i, 18.);
            }
            if chosen.is_some() {
                pick = chosen;
            }
        });
        match pick {
            Some(Pick::Chat(i)) => self.switch(&ctx, false, Some(i)),
            Some(Pick::Project(id)) if !self.busy || self.streaming() => {
                self.switch(&ctx, false, None);
                self.project = id;
            }
            Some(Pick::Move(i, id)) => {
                self.data.chats[i].project = id;
                self.store();
            }
            Some(Pick::Show(d, i)) => {
                let p = match d {
                    Dialog::Project(id) => self.data.projects.iter().find(|p| p.id == id),
                    _ => None,
                };
                self.brief = p.map(|p| p.instructions.clone()).unwrap_or_default();
                self.edit = match (d, p) {
                    (Dialog::Project(_), p) => p.map(|p| p.name.clone()).unwrap_or_default(),
                    (Dialog::DropProject(_), _) => String::new(),
                    _ => self.data.chats[i].title.clone(),
                };
                self.pick = i;
                self.dialog = Some(d);
            }
            _ => {}
        }
    }
    // Collapsed menu: the logo stays pinned top-left and reopens the sidebar.
    fn rail(&mut self, ui: &mut Ui, r: Rect) {
        let c = self.pal();
        let p = ui.painter().clone();
        p.rect_filled(r, 0, c.card.gamma_multiply(0.88));
        p.vline(
            r.right(),
            r.y_range(),
            Stroke::new(1.0_f32, c.edge.gamma_multiply(0.54)),
        );
        let mark = pos2(r.center().x, r.top() + 30.);
        let open =
            mouse(ui, "expand", rect(r.left(), r.top(), r.width(), 60.)).on_hover_text("Show menu");
        logo(&p, mark, 20., if open.hovered() { c.accent } else { c.ink });
        if open.clicked() {
            self.collapsed = false;
        }
        open.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Expand sidebar"));
        let private = self.private.is_some();
        let ctx = ui.ctx().clone();
        for (i, (icon, name, tip)) in [
            (
                Glyph::Plus,
                if private {
                    "New private chat"
                } else {
                    "New chat"
                },
                "New chat · Ctrl+N",
            ),
            (Glyph::Studio, "Studio", "Studio · Ctrl+Shift+S"),
            (Glyph::Bird, "Freebird", "Freebird · Alt+B"),
            (Glyph::Settings, "Settings", "Settings"),
        ]
        .into_iter()
        .enumerate()
        {
            if i == 1 && self.data.hide_studio {
                continue;
            }
            let slot = if i == 2 && self.data.hide_studio {
                1
            } else {
                i
            };
            let center = pos2(
                mark.x,
                if i == 3 {
                    r.bottom() - 26.
                } else {
                    r.top() + 82. + slot as f32 * 44.
                },
            );
            let area = Rect::from_center_size(center, vec2(40., 40.));
            let disabled = i == 2 && (private || self.studio.is_some())
                || i < 3 && self.studio.as_ref().is_some_and(|s| s.busy());
            let active = i == 3 && self.dialog == Some(Dialog::Settings)
                || i == 1 && self.studio.is_some()
                || i == 0 && self.studio.is_none() && self.active.is_none();
            let hit = mouse(ui, ("rail", i), area).on_hover_text(if disabled {
                "Unavailable during this session"
            } else if !hints(&ctx) {
                name
            } else if private && i == 0 {
                "New private chat · Ctrl+N"
            } else {
                tip
            });
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, !disabled, name));
            if !disabled && (active || hit.hovered() || hit.has_focus()) {
                p.rect_filled(
                    area,
                    10,
                    if active {
                        c.pick.gamma_multiply(0.13)
                    } else {
                        c.fill
                    },
                );
            }
            if hit.has_focus() {
                p.rect_stroke(area, 10, Stroke::new(1.0_f32, c.accent), StrokeKind::Inside);
            }
            glyph(
                &p,
                center,
                icon,
                if disabled {
                    c.dim
                } else if active || hit.hovered() || hit.has_focus() {
                    c.accent
                } else {
                    c.ink
                },
            );
            if !disabled && hit.clicked() {
                match i {
                    0 => self.switch(&ctx, private, None),
                    1 => self.open_studio(),
                    2 => self.open_freebird(&ctx),
                    _ => self.dialog = Some(Dialog::Settings),
                }
            }
        }
    }

    fn open_studio(&mut self) {
        if self.data.hide_studio
            || self.preparing.is_some()
            || self.studio.is_some()
            || self.free.is_some()
            || self.dialog.is_some()
        {
            return;
        }
        if self.busy
            || !self.streams.is_empty()
            || self.voice.is_some()
            || self.mic.is_some()
            || self.learning.is_some()
            || self.naming.is_some()
        {
            self.notice = "Wait for active chats or speech to finish before opening Studio.".into();
        } else {
            let (tx, rx) = mpsc::sync_channel(1);
            let mut spec = self.spec(0);
            spec.file.clear();
            if self
                .tx
                .send(Job {
                    route: Some(tx),
                    turns: vec![],
                    call: false,
                    keep: false,
                    memory: String::new(),
                    aside: String::new(),
                    spec,
                    stop: Default::default(),
                    tools: None,
                    direct: None,
                    cloud: None,
                })
                .is_ok()
            {
                self.preparing = Some(rx);
            }
        }
    }
    fn bar(&mut self, ui: &mut Ui, r: Rect) {
        let c = self.pal();
        let y = r.top();
        // CHAT | AGENT, saved per chat.
        let agent = self.agent_mode();
        let p = ui.painter().clone();
        let track = Rect::from_center_size(r.center(), vec2(148., 36.));
        let mut mode = usize::from(agent);
        segments(
            ui,
            "conversation-mode",
            track,
            &["Chat", "Agent"],
            &mut mode,
            !self.busy,
            c,
        );
        if mode != usize::from(agent) {
            self.set_agent(mode == 1);
        }
        let on = self.voice.is_some();
        let call = rect(r.left(), y, 38., 38.);
        let resp = mouse(ui, "voice", call).on_hover_text(if on {
            "Hang up"
        } else {
            "Start a local voice call"
        });
        resp.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                !self.busy,
                if on { "Hang up" } else { "Voice call" },
            )
        });
        round_action(&p, &resp, if on { Glyph::End } else { Glyph::Call }, on, c);
        if resp.clicked() && !self.busy {
            self.toggle_voice(ui.ctx());
        }
        let private = self.private.is_some();
        let toggle = rect(r.right() - 38., y, 38., 38.);
        let tip = if self.busy {
            "Stop generating first"
        } else if self.vault.is_none() {
            "Chat storage unavailable"
        } else if private {
            "Leave incognito and discard this conversation"
        } else {
            "Incognito: a private chat that is never saved"
        };
        if private_action(
            ui,
            toggle,
            private,
            !self.busy && self.vault.is_some(),
            tip,
            c,
        ) {
            self.switch(ui.ctx(), !private, None);
        }
    }

    // Dictation: the words land in the box, and in a chat nothing is sent by itself.
    fn mic_button(&mut self, ui: &mut Ui, seg: Rect) {
        let c = self.pal();
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        let talk = self.free.as_ref().is_some_and(|f| f.talk.is_some());
        let label = if talk {
            if self.mic.is_some() {
                "Stop microphone now"
            } else {
                "Listen and send completed phrases to local chat"
            }
        } else if self.mic.is_some() {
            "Stop dictating"
        } else {
            "Dictate your message. Speech stays on this PC"
        };
        let resp = mouse(ui, "dictate", seg).on_hover_text(label);
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        let hot = self.mic.as_ref().map(|m| (m.state(), m.level()));
        if let Some((_, level)) = hot {
            let level = ctx.animate_value_with_time(Id::new("mic-level"), level, 0.08);
            glow(&p, seg.center(), 24. + 26. * level, c.accent);
        }
        let radius = (seg.height().min(seg.width()) * 0.5 - 2.).min(17.);
        p.circle_filled(
            seg.center(),
            radius,
            if hot.is_some() {
                c.pick
            } else if resp.hovered() {
                c.edge
            } else {
                c.fill
            },
        );
        if resp.has_focus() {
            p.circle_stroke(seg.center(), radius + 1., Stroke::new(1.5_f32, c.accent));
        }
        glyph(
            &p,
            seg.center(),
            Glyph::Mic,
            if hot.is_some() { Color32::BLACK } else { c.ink },
        );
        if resp.clicked() {
            if self.free.is_some() && self.mic.is_some() {
                self.stop_voice();
            } else if !self
                .free
                .as_ref()
                .is_some_and(|f| f.talk.is_some() && f.busy)
            {
                self.toggle_mic(&ctx);
            }
        }
    }
    fn composer(&mut self, ui: &mut Ui, r: Rect, accent: Color32) {
        let c = self.pal();
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        let id = Id::new("draft");
        let focused = ctx.memory(|m| m.has_focus(id));
        let agent = self.agent_mode();
        let interim = self.mic.as_ref().map(Voice::partial).unwrap_or_default();
        let hint = if !interim.is_empty() {
            interim.as_str()
        } else if self.mic.is_some() {
            "Listening. Speak, then press Send…"
        } else if agent {
            "Give the agent a task…"
        } else if self.private.is_none() && self.project().is_some() {
            "Ask anything. Chats in this project share what they know…"
        } else {
            "Ask anything…"
        };
        let enter = self.dialog.is_none()
            && focused
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        p.rect_filled(r.expand(4.), 28, c.soft.gamma_multiply(0.18));
        p.rect_filled(r, 24, c.ink.gamma_multiply(0.045));
        p.rect_filled(
            r,
            24,
            if self.data.light {
                c.card
            } else {
                c.soft.gamma_multiply(0.96)
            },
        );
        if focused {
            p.rect_stroke(
                r.expand(2.),
                26,
                Stroke::new(3.0_f32, accent.gamma_multiply(0.06)),
                StrokeKind::Outside,
            );
        }
        p.rect_stroke(
            r,
            24,
            Stroke::new(
                1.0_f32,
                if focused {
                    accent.gamma_multiply(0.52)
                } else {
                    c.edge
                },
            ),
            StrokeKind::Inside,
        );
        let mut area = box_ui(
            ui,
            "input",
            rect(
                r.left() + 16.,
                r.top() + 15.,
                r.width() - 32.,
                r.height() - 69.,
            ),
        );
        ScrollArea::vertical()
            .max_height(area.available_height())
            .show(&mut area, |ui| {
                let resp = ui.add(
                    TextEdit::multiline(&mut self.input)
                        .id(id)
                        .frame(false)
                        .desired_width(f32::INFINITY)
                        .desired_rows(2)
                        .char_limit(24000)
                        .font(FontId::proportional(15.5))
                        .hint_text(text(hint, 14.5, c.dim))
                        .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)),
                );
                if self.focus {
                    resp.request_focus();
                    self.focus = false;
                }
            });
        let y = r.bottom() - 29.;
        let wide = r.width() > 700.;
        // The model, shortened if its name does not fit beside the rest.
        let name = self.model_name(self.model);
        let size = |s: &str| p.layout_no_wrap(s.into(), ui_font(12.), c.ink).size().x;
        let room = r.width()
            - 20.
            - if self.streaming() { 132. } else { 0. }
            - if wide { 456. } else { 316. };
        let mut shown = name.clone();
        while size(&shown) > room && shown.pop().is_some() {}
        if shown != name {
            shown.push('…');
        }
        let model = rect(r.left() + 14., y - 15., size(&shown) + 58., 30.);
        let resp = mouse(ui, "models", model).on_hover_text("Choose the model");
        let color = if resp.hovered() { accent } else { c.ink };
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Choose model"));
        p.rect_stroke(
            model,
            15,
            Stroke::new(
                1.0_f32,
                if resp.hovered() || resp.has_focus() {
                    accent
                } else {
                    c.edge
                },
            ),
            StrokeKind::Inside,
        );
        glyph(&p, model.left_center() + vec2(15., 0.), Glyph::Model, c.dim);
        p.text(
            model.left_center() + vec2(30., 0.),
            Align2::LEFT_CENTER,
            shown,
            ui_font(12.),
            color,
        );
        let v = model.right_center() - vec2(14., 0.);
        p.add(Shape::line(
            vec![v - vec2(4., 2.), v + vec2(0., 2.), v + vec2(4., -2.)],
            Stroke::new(1.4_f32, accent),
        ));
        if resp.clicked() {
            self.find_clouds();
            self.dialog = Some(Dialog::Models);
        }
        let x = model.right() + 16.;
        if wide {
            p.text(
                pos2(x, y),
                Align2::LEFT_CENTER,
                "Effort",
                ui_font(12.),
                c.dim,
            );
        }
        let line = rect(x + if wide { 58. } else { 0. }, y - 14., 111., 28.);
        let resp = ui
            .interact(line, ui.id().with("effort"), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::PointingHand);
        if let Some(pos) = resp.interact_pointer_pos()
            && (resp.dragged() || resp.clicked())
        {
            self.effort = (((pos.x - line.left() - 6.) / 49.5).round() as usize).min(2);
        }
        if resp.has_focus() {
            p.rect_stroke(
                line.expand(2.),
                14,
                Stroke::new(1.0_f32, accent),
                StrokeKind::Outside,
            );
            ctx.input_mut(|i| {
                if i.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                    self.effort = self.effort.saturating_sub(1);
                } else if i.consume_key(Modifiers::NONE, Key::ArrowRight) {
                    self.effort = (self.effort + 1).min(2);
                }
            });
        }
        resp.widget_info(|| WidgetInfo::slider(true, self.effort as f64, "Response effort"));
        resp.on_hover_text(match self.model {
            0 => "Qwen Thinking   ·   128 / 512 / 1,536 reasoning tokens",
            1 => "Qwen3   ·   Direct answer / 384 / 1,536 reasoning tokens",
            i if plan(i).is_some() => "How long the model may think",
            _ => "Output   ·   1,024 / 2,048 / 3,072 answer tokens",
        });
        let x = line.left() + 6.;
        p.line_segment([pos2(x, y), pos2(x + 99., y)], Stroke::new(2.0_f32, c.edge));
        p.line_segment(
            [pos2(x, y), pos2(x + 49.5 * self.effort as f32, y)],
            Stroke::new(2.0_f32, accent),
        );
        for i in 0..3 {
            let point = pos2(x + i as f32 * 49.5, y);
            p.circle_filled(
                point,
                if i == self.effort { 6. } else { 2.5 },
                if i <= self.effort { accent } else { c.dim },
            );
            if i == self.effort {
                p.circle_stroke(point, 7., Stroke::new(1.5_f32, c.card));
            }
        }
        if wide {
            p.text(
                pos2(line.right() + 10., y),
                Align2::LEFT_CENTER,
                EFFORT[self.effort],
                ui_font(14.),
                accent,
            );
        }
        if self.streaming() {
            let n = self.chat().unwrap().pending.len();
            let queue = rect(r.right() - 220., y - 15., 86., 30.);
            let now = rect(r.right() - 128., y - 15., 73., 30.);
            let follow_up = |id: &str, area: Rect, label: &str| {
                let hit = mouse(ui, id, area);
                hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
                if hit.hovered() {
                    p.rect_filled(area, 15, c.fill);
                }
                p.rect_stroke(
                    area,
                    15,
                    Stroke::new(
                        1.0_f32,
                        if hit.has_focus() || hit.hovered() {
                            accent
                        } else {
                            c.edge
                        },
                    ),
                    StrokeKind::Inside,
                );
                p.text(
                    area.center() - vec2(0., 1.),
                    Align2::CENTER_CENTER,
                    label,
                    ui_font(13.),
                    c.ink,
                );
                hit
            };
            if follow_up("queue", queue, &format!("Queue {n}/8"))
                .on_hover_text(if hints(&ctx) {
                    "Enter · Follow up after this answer"
                } else {
                    "Follow up after this answer"
                })
                .clicked()
                || enter
            {
                self.enqueue(&ctx, false);
            }
            if follow_up("now", now, "Send now")
                .on_hover_text("Keep the partial answer and run this follow-up next")
                .clicked()
            {
                self.enqueue(&ctx, true);
            }
        } else {
            self.mic_button(ui, rect(r.right() - 92., y - 19., 38., 38.));
        }
        let button = rect(r.right() - 48., y - 19., 38., 38.);
        let send = mouse(ui, "send", button).on_hover_text(if self.busy {
            if hints(&ctx) { "Stop · Esc" } else { "Stop" }
        } else {
            if hints(&ctx) { "Send · Enter" } else { "Send" }
        });
        p.circle_filled(
            button.center(),
            17.,
            if self.busy {
                c.down
            } else if send.hovered() {
                c.pick
            } else {
                c.ink
            },
        );
        let label = if self.busy { "Stop" } else { "Send" };
        send.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        if send.has_focus() {
            p.circle_stroke(button.center(), 19., Stroke::new(1.5_f32, accent));
        }
        let color = if self.busy {
            if self.data.light {
                Color32::WHITE
            } else {
                Color32::BLACK
            }
        } else if send.hovered() {
            Color32::BLACK
        } else {
            c.page
        };
        glyph(
            &p,
            button.center(),
            if self.busy { Glyph::Stop } else { Glyph::Send },
            color,
        );
        if self.busy {
            if send.clicked() || ctx.input(|i| i.key_pressed(Key::Escape)) {
                if self.streaming() {
                    self.chat_mut().pending.clear();
                    self.save();
                }
                self.stop.store(true, Ordering::Relaxed);
                self.hush();
            }
        } else if (send.clicked() || enter) && self.mic.is_some() {
            // The last words may still be on their way.
            self.send_heard = true;
            self.toggle_mic(&ctx);
        } else if send.clicked() || enter {
            self.submit(&ctx, false);
        }
    }
    // The whole page while on a call. The conversation is in the chat afterwards.
    fn call(&mut self, ui: &mut Ui, r: Rect) {
        let c = self.pal();
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        let (state, level) = self
            .voice
            .as_ref()
            .map_or((State::Loading, 0.), |v| (v.state(), v.level()));
        let push = self.data.push_to_talk;
        let label = match state {
            State::Loading => "CONNECTING",
            State::Speaking => "TALKING",
            State::Hearing => "LISTENING",
            _ if self.busy || state == State::Decoding => "THINKING",
            _ if self.muted => "MUTED",
            _ if push => "HOLD F2 TO TALK",
            _ => "LISTENING",
        };
        let x = r.center().x;
        let secs = self.since.elapsed().as_secs();
        p.text(
            pos2(x, r.top() + 36.),
            Align2::CENTER_CENTER,
            format!(
                "{}   ·   {:02}:{:02}",
                self.model_name(self.model),
                secs / 60,
                secs % 60
            ),
            ui_font(14.),
            c.dim,
        );
        // One dot: it swells with whoever is talking and breathes while thinking.
        let center = pos2(x, r.top() + r.height() * 0.38);
        let base = (r.height() * 0.13).clamp(56., 104.);
        let time = ctx.input(|i| i.time) as f32;
        let level = ctx.animate_value_with_time(Id::new("call-level"), level, 0.09);
        let thinking = label == "THINKING" || label == "CONNECTING";
        let size = base
            * if thinking {
                0.8 + 0.07 * (time * 4.).sin()
            } else {
                1. + 0.42 * level + 0.015 * (time * 1.6).sin()
            };
        let dot = Rect::from_center_size(center, Vec2::splat(base * 2.));
        let hit = mouse(ui, "dot", dot);
        glow(&p, center, size * 2.1, c.accent);
        if state == State::Speaking || thinking {
            p.circle_filled(center, size, c.accent);
        } else {
            let color = if self.muted { c.edge } else { c.accent };
            p.circle_filled(center, size, c.card);
            p.circle_stroke(center, size, Stroke::new(3.0_f32, color));
            p.circle_filled(center, size * (0.18 + 0.6 * level), color);
        }
        let talking = state == State::Speaking || self.busy;
        if talking {
            hit.clone().on_hover_text(if hints(&ctx) {
                "Interrupt · Esc"
            } else {
                "Interrupt"
            });
        }
        let esc = self.dialog.is_none() && ctx.input(|i| i.key_pressed(Key::Escape));
        if talking && (hit.clicked() || esc) {
            self.interrupt();
        }
        p.text(
            pos2(x, center.y + base * 1.75),
            Align2::CENTER_CENTER,
            label,
            ui_font(13.),
            c.accent,
        );
        // Captions: the end of what was said last.
        let w = (r.width() - 64.).min(620.);
        let row = r.bottom() - 84.;
        let line = |s: &str, color| {
            let from = s.char_indices().rev().nth(219).map_or(0, |(i, _)| i);
            let cut = if from > 0 { "…" } else { "" };
            let mut job = egui::text::LayoutJob::simple(
                format!("{cut}{}", s[from..].trim()),
                FontId::proportional(16.),
                color,
                w,
            );
            job.halign = Align::Center;
            p.layout_job(job)
        };
        if let Some(t) = self.chat().and_then(|a| a.turns.last()) {
            let (you, reply) = (line(&t.user, c.dim), line(&t.answer, c.ink));
            let top = center.y + base * 1.75 + 28.;
            let gap = you.size().y + 12.;
            let view = p.with_clip_rect(Rect::from_x_y_ranges(r.x_range(), top..=row - 34.));
            view.galley(pos2(x, top), you, c.dim);
            view.galley(pos2(x, top + gap), reply, c.ink);
        }
        if !self.notice.is_empty() {
            p.text(
                pos2(x, row - 20.),
                Align2::CENTER_CENTER,
                &self.notice,
                FontId::proportional(13.),
                c.warn,
            );
        }
        let voice = VOICES[self.data.voice.min(VOICES.len() - 1)].name;
        let voice = format!("VOICE: {}", voice.to_uppercase());
        let first = match (push, self.muted) {
            (true, _) => "HOLD TO TALK",
            (_, true) => "UNMUTE",
            _ => "MUTE",
        };
        let left = x - 238.;
        let talk = control(ui, "mute", rect(left, row, 140., 44.), first, c);
        if push {
            let key = self.dialog.is_none() && ctx.input(|i| i.key_down(Key::F2));
            self.hold(key || talk.is_pointer_button_down_on());
        } else if talk.clicked() {
            self.muted = !self.muted;
            if let Some(v) = &self.voice {
                v.mute(self.muted);
            }
        }
        if control(ui, "voices", rect(left + 148., row, 180., 44.), &voice, c).clicked() {
            self.dialog = Some(Dialog::Voices);
        }
        let end = rect(left + 336., row, 140., 44.);
        let resp = mouse(ui, "hangup", end);
        p.rect_filled(end, 0, if resp.hovered() { c.ink } else { c.down });
        p.text(
            end.center(),
            Align2::CENTER_CENTER,
            "END CALL",
            ui_font(14.),
            if resp.hovered() {
                c.page
            } else {
                Color32::BLACK
            },
        );
        if resp.clicked() && !self.busy {
            self.toggle_voice(&ctx);
        }
    }
    fn voices(&mut self, ui: &mut Ui, c: Palette) {
        ui.columns(2, |cols| {
            for (i, v) in VOICES.iter().enumerate() {
                if option(&mut cols[i % 2], i == self.data.voice, v.name, v.detail, c) {
                    self.data.voice = i;
                    self.save();
                    let ctx = cols[0].ctx().clone();
                    self.sample(&ctx);
                }
            }
        });
    }
    fn transcript(&mut self, ui: &mut Ui, r: Rect, accent: Color32) {
        let c = self.pal();
        let mut pane = box_ui(ui, "conversation", r);
        let mut retry = false;
        let mut choice = None;
        let chat = self.chat().unwrap();
        let mut seen = 0;
        ScrollArea::vertical()
            .id_salt(self.generation)
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(&mut pane, |ui| {
                ui.set_width(r.width() - 16.);
                ui.add_space(22.);
                for (i, t) in chat.turns.iter().enumerate() {
                    ui.push_id(i, |ui| {
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            Frame::new()
                                .inner_margin(Margin::symmetric(19, 13))
                                .corner_radius(14)
                                .fill(c.fill.gamma_multiply(0.86))
                                .show(ui, |ui| {
                                    ui.set_max_width(r.width() * 0.74);
                                    ui.add(
                                        Label::new(text(&t.user, 15.5, c.ink))
                                            .wrap()
                                            .selectable(true),
                                    );
                                });
                        });
                        ui.add_space(20.);
                        let last = i + 1 == chat.turns.len();
                        ui.horizontal(|ui| {
                            let (mark, _) = ui.allocate_exact_size(vec2(22., 24.), Sense::hover());
                            logo(ui.painter(), mark.center(), 19., accent);
                            ui.label(
                                text(self.model_name(t.model), 12., accent).font(ui_font(14.)),
                            );
                            ui.label(text(EFFORT[t.effort.min(2)], 13., c.dim));
                            if last && self.busy {
                                ui.add(Spinner::new().size(14.).color(accent));
                                if t.answer.is_empty() {
                                    ui.label(text(&self.status, 13., c.dim));
                                }
                            } else if t.speed > 0. {
                                ui.label(text(format!("{:.0} tok/s", t.speed), 13., c.dim));
                            }
                        });
                        for (k, s) in t.steps.iter().enumerate() {
                            let current = last && self.busy && k + 1 == t.steps.len();
                            ui.push_id(k, |ui| {
                                step(ui, s, current, current && self.asking, &mut choice, c)
                            });
                        }
                        let answer = before_call(&t.answer);
                        if !answer.is_empty() {
                            message(ui, answer, c);
                        }
                        if t.trimmed {
                            ui.label(text(
                                "Earlier turns omitted to fit local context.",
                                13.,
                                c.dim,
                            ));
                        }
                        if t.limited {
                            ui.label(text("Response limit reached. Ask to continue.", 13., c.dim));
                        }
                        ui.add_space(10.);
                        ui.horizontal_wrapped(|ui| {
                            if self.private.is_none() && chip(ui, "Copy prompt").clicked() {
                                ui.ctx().copy_text(t.user.clone());
                            }
                            if !(self.busy && last) {
                                if self.private.is_none()
                                    && !t.answer.is_empty()
                                    && chip(ui, "Copy reply").clicked()
                                {
                                    ui.ctx().copy_text(t.answer.clone());
                                }
                                if last && self.input.is_empty() && chip(ui, "Retry").clicked() {
                                    retry = true;
                                }
                                if t.answer.is_empty() {
                                    ui.label(text("No reply saved.", 13., c.dim));
                                }
                            }
                        });
                        ui.add_space(34.);
                        seen += 1;
                    });
                }
            });
        if let Some(choice) = choice {
            self.decide(choice);
        }
        if retry && seen > 0 {
            self.submit(ui.ctx(), true);
        }
    }

    fn center(&mut self, ui: &mut Ui, r: Rect) {
        // An approval needs its card, so it shows the chat until it is answered.
        if self.voice.is_some() && !self.asking {
            return self.call(ui, r);
        }
        self.hold(false);
        let c = self.pal();
        let p = ui.painter().clone();
        if self.agent_mode() {
            // Fainter behind a conversation, which has to stay easy to read.
            let talk = self.chat().is_some_and(|a| !a.turns.is_empty());
            code_rain(ui, r, if talk { 0.07 } else { 0.17 }, c.accent);
        }
        let w = (r.width() - 64.).min(798.);
        let x = r.center().x;
        let left = x - w / 2.;
        let top = r.top() + if r.height() < 700. { 22. } else { 32. };
        self.bar(ui, rect(left, top, w, 38.));
        let private = self.private.is_some();
        let accent = c.accent;
        let home = self.chat().is_none_or(|a| a.turns.is_empty());
        let h = if self.input.len() > 100 || self.input.lines().count() > 2 {
            172.
        } else {
            112.
        };
        let y = if home {
            (r.top() + r.height() * 0.463).min(r.bottom() - h - 160.)
        } else {
            r.bottom() - h - 50.
        };
        if home {
            let size = (w / 13.).min(35.);
            let name = self.project().map(|p| brief(&p.name, 24));
            let (heading, tail) = match &name {
                _ if private => ("Incognito ", "chat"),
                Some(name) => ("", name.as_str()),
                None if self.agent => ("What should we ", "work on?"),
                None => ("Ask Emancipated ", "AI"),
            };
            let mut job = egui::text::LayoutJob::default();
            for (s, color) in [(heading, c.ink), (tail, accent)] {
                job.append(
                    s,
                    0.,
                    TextFormat {
                        font_id: title(size),
                        extra_letter_spacing: -0.03 * size,
                        color,
                        ..Default::default()
                    },
                );
            }
            let line = p.layout_job(job);
            let title_rect = Rect::from_center_size(pos2(x, y - 56.), line.size());
            if title_rect.top() > top + 119. {
                let center = pos2(x, title_rect.top() - 38.);
                glow(&p, center, 61., accent);
                logo(&p, center, 36., accent);
            }
            p.galley(title_rect.min, line, c.ink);
        } else {
            self.transcript(ui, rect(left, top + 52., w, y - top - 63.), accent);
        }
        self.composer(ui, rect(left, y, w, h), accent);
        let (footer, color) = if self.vault.is_none() {
            (
                "Storage unavailable. Incognito only. Close other windows and reopen.",
                c.warn,
            )
        } else if self.unsaved {
            (
                "Could not save changes. Check disk space and folder access.",
                c.down,
            )
        } else if !self.notice.is_empty() {
            (self.notice.as_str(), c.warn)
        } else if private {
            ("Temporary chat. History and memory are off.", accent)
        } else if let Some(i) = plan(self.model) {
            (
                if CLOUD[i].claude {
                    "Sent to Claude under your own plan. Memory and chats with local models are not."
                } else {
                    "Sent to ChatGPT under your own plan. Memory and chats with local models are not."
                },
                c.dim,
            )
        } else {
            (
                "Answers are generated on this PC. Check important details.",
                c.dim,
            )
        };
        let mode;
        let (footer, color) = if self.agent_mode() && self.notice.is_empty() && !self.unsaved {
            let place = self.chat().map_or("", |a| a.cwd.as_str());
            let place = if place.is_empty() {
                "your home folder"
            } else {
                place
            };
            if self.data.auto || self.always {
                mode = format!("Autonomous: the agent acts without asking. Working in {place}");
                (mode.as_str(), c.warn)
            } else {
                mode = format!("The agent asks before each action. Working in {place}");
                (mode.as_str(), c.dim)
            }
        } else {
            (footer, color)
        };
        let mut msg = box_ui(
            ui,
            "footer",
            rect(
                left,
                if home { y + h + 14. } else { r.bottom() - 38. },
                w,
                36.,
            ),
        );
        msg.vertical_centered(|ui| ui.label(text(footer, 12.5, color)));
    }
    fn models(&mut self, ui: &mut Ui, c: Palette) {
        let private = self.private.is_some();
        ui.label(text(
            if private {
                "Only installed models are available in incognito."
            } else {
                "Pick what answers this chat. You can switch at any time."
            },
            14.,
            c.dim,
        ));
        ui.add_space(4.);
        let mut choose = None;
        let mut install = None;
        let mut remove = None;
        let clouds = if private { 0 } else { CLOUD.len() };
        for i in (PLAN..PLAN + clouds).chain(0..self.model_count()) {
            if i == 0 || i == PLAN {
                let head = ["On this PC · private", "Your Claude and ChatGPT plans"];
                ui.label(text(head[usize::from(i == PLAN)], 12., c.accent).font(ui_font(12.)));
            }
            if i == PLAN {
                ui.label(text("Messages go to that company under your own account and count toward its limits. Memory and everything said to local models stay here.",13.,c.dim));
            }
            let ready = self.model_ready(i);
            if private && !ready {
                continue;
            }
            let active = self.model == i && ready;
            // Too small to control the PC, so it is only for talking.
            let unfit = ready && self.agent_mode() && !self.model_acts(i);
            let bundled = i < MODELS.len();
            let name = self.model_name(i);
            let detail = self.model_detail(i);
            let cloud = plan(i);
            let size = if cloud.is_some() {
                String::new()
            } else {
                self.model_size(i)
            };
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 47.), Sense::click());
            let p = ui.painter();
            if resp.hovered() || active {
                p.rect_filled(r, 0, c.soft);
            }
            p.hline(r.x_range(), r.top(), Stroke::new(1.0_f32, c.grid));
            let pt = r.left_center() + vec2(10., 0.);
            p.text(
                pt - vec2(0., 10.),
                Align2::LEFT_CENTER,
                &name,
                title(15.),
                match active {
                    _ if unfit => c.dim,
                    true => c.accent,
                    false => c.ink,
                },
            );
            p.text(
                pt + vec2(0., 10.),
                Align2::LEFT_CENTER,
                &detail,
                FontId::proportional(12.5),
                c.dim,
            );
            p.text(
                r.right_center() - vec2(108., 0.),
                Align2::RIGHT_CENTER,
                &size,
                ui_font(12.),
                c.dim,
            );
            let label = if unfit {
                "Chat only"
            } else if active {
                "Active"
            } else if ready {
                "Select"
            } else if cloud.is_some() {
                "Set up"
            } else if bundled {
                "Install +"
            } else {
                "Missing"
            };
            p.text(
                r.right_center() - vec2(12., 0.),
                Align2::RIGHT_CENTER,
                label,
                ui_font(12.),
                if active || resp.hovered() || (!ready && bundled) {
                    c.accent
                } else {
                    c.dim
                },
            );
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            if cloud.is_none() && !private && (ready || !bundled) {
                resp.context_menu(|ui| {
                    if ui.button("Remove from this PC").clicked() {
                        remove = Some(i);
                        ui.close();
                    }
                });
            }
            if resp.clicked() && !self.busy {
                if unfit {
                } else if ready {
                    choose = Some(i);
                } else if cloud.is_some() {
                    self.dialog = Some(Dialog::Connect);
                } else if bundled && !self.catalog.running() {
                    install = Some(i);
                }
            }
        }
        if !private {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.), Sense::click());
            let p = ui.painter();
            if resp.hovered() {
                p.rect_filled(r, 0, c.soft);
            }
            p.hline(r.x_range(), r.top(), Stroke::new(1.0_f32, c.grid));
            p.text(
                r.left_center() + vec2(10., 0.),
                Align2::LEFT_CENTER,
                "Add a model  (GGUF file or URL)",
                FontId::proportional(13.5),
                if resp.hovered() { c.accent } else { c.ink },
            );
            p.text(
                r.right_center() - vec2(12., 0.),
                Align2::RIGHT_CENTER,
                "ADD +",
                ui_font(12.),
                c.accent,
            );
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
                && !self.busy
                && !self.catalog.running()
            {
                self.cm_name.clear();
                self.cm_url.clear();
                self.cm_template = 0;
                self.dialog = Some(Dialog::Custom);
            }
        }
        if !private {
            let missing = (0..MODELS.len()).filter(|&i| !self.catalog.ready[i]);
            let size: u64 = missing.clone().map(|i| MODELS[i].bytes).sum();
            ui.horizontal(|ui| {
                let label = format!("INSTALL ALL  ({:.0} GB)", size as f64 / 1e9);
                if size > 0 && !self.catalog.running() && ui.button(label).clicked() {
                    self.catalog.start_all();
                }
                ui.label(text("Right-click a model to remove it.", 13., c.dim));
            });
        }
        if let Some(i) = remove.filter(|_| !self.busy && self.streams.is_empty()) {
            self.dialog = Some(Dialog::Remove(i));
        }
        if let Some(i) = choose {
            self.model = i;
            self.dialog = None;
            self.save();
            if plan(i).is_some() {
                self.warm_up();
            }
        }
        if let Some(i) = install {
            self.dialog = Some(Dialog::Install(i));
        }
        if self.busy {
            ui.label(text(
                "Stop generation before switching models.",
                13.,
                c.warn,
            ));
        }
        if !private && !self.catalog.note.is_empty() {
            ui.label(text(&self.catalog.note, 13., c.accent));
        }
    }
    fn memories(&mut self, ui: &mut Ui, c: Palette) {
        ui.label(text("Chat memory and previously saved skills are encrypted on this PC. Incognito skips them. Manage reviewed Freebird examples under Voice in Settings.",14.,c.dim));
        ui.label(text("Learning", 12., c.accent).font(ui_font(12.)));
        for (off, name, detail) in [
            (
                false,
                "On",
                "After a reply, the model that answered saves new facts about you. A local chat is only ever read by a local model.",
            ),
            (
                true,
                "Off",
                "Chats add no new facts. What is saved below is kept and still used. Freebird still learns tasks.",
            ),
        ] {
            if option(ui, self.data.no_learning == off, name, detail, c) {
                self.data.no_learning = off;
                self.save();
            }
        }
        ui.add_space(4.);
        ui.label(text("Facts about you", 12., c.accent).font(ui_font(12.)));
        let projects = &self.data.projects;
        let notes = &mut self.data.learned.notes;
        ui.label(text(
            match notes.is_empty() {
                true => "Nothing yet. Tell a model something about yourself in a chat and it shows up here.",
                false => "Click into a fact to rewrite it. The button under it decides who gets to know it.",
            },
            13.,
            c.dim,
        ));
        let (mut gone, mut save) = (None, false);
        for (i, n) in notes.iter_mut().enumerate().rev() {
            let edit = TextEdit::multiline(&mut n.text)
                .id_salt(("fact", i))
                .desired_rows(1)
                .desired_width(f32::INFINITY)
                .char_limit(300)
                .margin(Margin::symmetric(10, 7))
                .font(FontId::proportional(13.5));
            save |= ui.add(edit).lost_focus();
            ui.horizontal(|ui| {
                let (who, tip) = match n.local {
                    true => (
                        "Only local models know this",
                        "Click to let Claude and ChatGPT know it too",
                    ),
                    false => (
                        "All models know this",
                        "Click to keep it from Claude and ChatGPT from now on",
                    ),
                };
                if chip(ui, who).on_hover_text(tip).clicked() {
                    n.local = !n.local;
                    save = true;
                }
                if chip(ui, "Delete").clicked() {
                    gone = Some(i);
                }
                if let Some(p) = projects.iter().find(|p| p.id == n.project) {
                    ui.label(text(format!("Only in project {}", p.name), 12., c.dim));
                }
            });
            ui.add_space(4.);
        }
        if let Some(i) = gone {
            notes.remove(i);
        }
        if save || gone.is_some() {
            notes.retain(|n| !n.text.trim().is_empty());
            self.save();
        }
        self.skills(ui, c);
        ui.add_space(4.);
        ui.label(text("Your own note", 12., c.accent).font(ui_font(12.)));
        ui.label(text(
            "Anything you want every chat to know from the start. Only you change this.",
            13.,
            c.dim,
        ));
        let note = field(
            &mut self.data.memory,
            "Preferences, background or goals…",
            4,
            c,
        );
        if ui.add(note.char_limit(1200)).lost_focus() {
            self.save();
        }
        for (on, name, detail) in [
            (
                false,
                "Give my note to local models only",
                "It never leaves this PC.",
            ),
            (
                true,
                "Give my note to all models",
                "It is sent to Claude or ChatGPT when you chat with them.",
            ),
        ] {
            if option(ui, self.data.share_memory == on, name, detail, c) {
                self.data.share_memory = on;
                self.save();
            }
        }
        self.erase_button(ui, c);
    }
    fn erase_button(&mut self, ui: &mut Ui, c: Palette) {
        ui.add_space(4.);
        ui.label(text("Your data", 12., c.accent).font(ui_font(12.)));
        let label = text("Clear all my data", 13., c.down).font(ui_font(13.));
        if ui
            .add_enabled(!self.busy && self.streams.is_empty(), Button::new(label))
            .clicked()
        {
            self.dialog = Some(Dialog::Erase);
        }
    }
    // Everything the app keeps about the user. Models are not part of that.
    fn erase(&mut self, ctx: &Context) {
        self.learn_stop.store(true, Ordering::Relaxed);
        (self.learning, self.naming) = (None, None);
        self.switch(ctx, false, None);
        self.dict_edit.clear();
        self.example_edit.clear();
        let old = std::mem::take(&mut self.data);
        self.data = Library {
            light: old.light,
            follow_system: old.follow_system,
            custom: old.custom,
            welcomed: true,
            ..Default::default()
        };
        if let Some(vault) = &self.vault {
            let _ = vault.set_voice_startup(false);
        }
        self.store();
        // The model may still have the last conversation in its memory.
        let _ = self.tx.send(Job {
            route: None,
            turns: Vec::new(),
            call: false,
            keep: false,
            memory: String::new(),
            aside: String::new(),
            spec: Spec {
                name: String::new(),
                file: String::new(),
                template: Template::Chatml,
                budget: [0; 3],
            },
            stop: Default::default(),
            tools: None,
            direct: None,
            cloud: None,
        });
        self.notice = match self.unsaved {
            true => "Your data could not be deleted. Close other copies of the app and try again.",
            false => "All your data was deleted.",
        }
        .into();
    }
    // Every skill, each to open and change or to delete.
    fn skills(&mut self, ui: &mut Ui, c: Palette) {
        ui.label(text("Saved Freebird skills", 12., c.accent).font(ui_font(12.)));
        let skills = &mut self.data.learned.skills;
        ui.label(text(
            match skills.is_empty() {
                true => "No saved skills. Add local Freebird examples in Voice settings.",
                false => "Previously saved skills. Freebird no longer replays these automatically.",
            },
            13.,
            c.dim,
        ));
        let (mut gone, mut open) = (None, None);
        for (i, s) in skills.iter().enumerate().rev() {
            let task = brief(&s.task.replace('\n', " "), 66);
            ui.label(text(format!("“{task}”"), 13.5, c.ink));
            ui.horizontal(|ui| {
                if chip(ui, "Edit steps").clicked() {
                    open = Some(i);
                }
                if chip(ui, "Delete").clicked() {
                    gone = Some(i);
                }
                let secs = |n: u64| n as f64 / 1000.;
                let mut line = match s.uses {
                    0 | 1 => format!("Done once in {:.1} s", secs(s.last_ms)),
                    n => format!(
                        "Done {n} times, first {:.1} s, now {:.1} s",
                        secs(s.first_ms),
                        secs(s.last_ms)
                    ),
                };
                if s.instant {
                    line.push_str("  ·  Instant");
                }
                ui.label(text(line, 12.5, c.dim));
            });
            ui.add_space(4.);
        }
        if let Some(i) = gone {
            skills.remove(i);
            self.save();
        } else if let Some(i) = open {
            self.dialog = Some(Dialog::Skill(i));
        }
    }
    // One skill: the request it answers to and what it does, step by step.
    fn skill(&mut self, ui: &mut Ui, i: usize, c: Palette) {
        let Some(s) = self.data.learned.skills.get_mut(i) else {
            return;
        };
        ui.label(text("When you say", 12., c.accent).font(ui_font(12.)));
        ui.add(field(&mut s.task, "The request", 1, c).char_limit(300));
        ui.add_space(4.);
        ui.label(text("It does this", 12., c.accent).font(ui_font(12.)));
        let mut gone = None;
        for (k, step) in s.steps.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let what = step["do"].as_str().unwrap_or("").to_uppercase();
                let label = text(what, 12., c.dim).font(ui_font(12.));
                ui.add_sized([64., 30.], egui::Label::new(label));
                let part = [
                    "target", "text", "keys", "title", "on", "command", "path", "url", "query",
                ]
                .into_iter()
                .find(|p| step[*p].is_string());
                if let Some(part) = part {
                    let mut value = step[part].as_str().unwrap_or("").replace('\n', "⏎");
                    let edit = TextEdit::singleline(&mut value)
                        .id_salt(("step", k))
                        .desired_width(ui.available_width() - 36.)
                        .margin(Margin::symmetric(10, 6))
                        .font(FontId::proportional(13.));
                    if ui.add(edit).changed() {
                        step[part] = value.replace('⏎', "\n").into();
                    }
                }
                if cross(ui, "Delete this step", c) {
                    gone = Some(k);
                }
            });
        }
        if let Some(k) = gone {
            s.steps.remove(k);
        }
        ui.label(text(
            "⏎ stands for the Enter key. Risky steps still ask you first.",
            13.,
            c.dim,
        ));
    }
    // Set up the plans and local models, on the first start and from Settings.
    fn connect(&mut self, ui: &mut Ui, c: Palette) {
        self.check_plans(ui.ctx());
        ui.label(text("Use the plans you already pay for, models on this PC, or both. You can come back to this in Settings.",14.,c.dim));
        let signed = *self.signed.lock().unwrap();
        for (i, (name, plan)) in [("CLAUDE", "Claude"), ("CHATGPT", "ChatGPT")]
            .into_iter()
            .enumerate()
        {
            ui.add_space(6.);
            ui.label(text(name, 15., c.ink).font(ui_font(15.)));
            let claude = i == 0;
            let (line, button) = match (self.clouds[i], signed[i]) {
                (false, _) if claude => (
                    "Not installed. This gets Claude Code from Anthropic, which your plan includes.",
                    "INSTALL",
                ),
                (false, _) => (
                    "Not installed. This gets Codex from OpenAI, which your plan includes.",
                    "INSTALL",
                ),
                (true, None) => ("Checking…", ""),
                (true, Some(false)) => (
                    "Installed. Sign in once in the browser page that opens.",
                    "SIGN IN",
                ),
                (true, Some(true)) => ("Connected. Its models are in the model menu.", ""),
            };
            let done = signed[i] == Some(true) && self.clouds[i];
            ui.label(text(line, 14., if done { c.ink } else { c.dim }));
            if !button.is_empty()
                && ui
                    .button(format!("{button} {}", plan.to_uppercase()))
                    .clicked()
            {
                self.notice.clear();
                if let Err(e) = freebird::set_up(claude) {
                    self.notice = e;
                }
            }
        }
        ui.add_space(6.);
        ui.label(text("ON THIS PC", 12., c.accent).font(ui_font(12.)));
        let ready = (0..self.model_count())
            .filter(|&i| self.model_ready(i))
            .count();
        ui.label(text(format!("{ready} local models installed. They work offline and nothing you say to them leaves this PC."),14.,c.dim));
        ui.horizontal(|ui| {
            if ui.button("CHOOSE MODELS").clicked() {
                self.dialog = Some(Dialog::Models);
            }
            if !self.catalog.speech_ready() && ui.button("SET UP CALLS").clicked() {
                self.dialog = Some(Dialog::Voice);
            }
        });
        if !self.notice.is_empty() {
            ui.label(text(&self.notice, 13., c.warn));
        }
    }
    // See every few seconds how far setting up the plans is.
    fn check_plans(&mut self, ctx: &Context) {
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        if self.checked.is_some_and(|t| t.elapsed().as_secs() < 4) {
            return;
        }
        self.checked = Some(std::time::Instant::now());
        self.find_clouds();
        let (signed, ctx) = (self.signed.clone(), ctx.clone());
        std::thread::spawn(move || {
            let now = [true, false].map(freebird::signed_in);
            *signed.lock().unwrap() = now;
            ctx.request_repaint();
        });
    }
    fn settings_page(&mut self, ui: &mut Ui, ctx: &Context, c: Palette, tall: f32) {
        let height = tall.min(550.);
        // Reserve the whole page independently of each section's scrollable content.
        let (bounds, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let mut pane = ui.new_child(
            UiBuilder::new()
                .max_rect(bounds)
                .layout(Layout::top_down(Align::Min)),
        );
        pane.shrink_clip_rect(bounds);
        let split = bounds.left() + 157.;
        pane.painter()
            .vline(split, bounds.y_range(), Stroke::new(1.0_f32, c.grid));
        let ui = &mut pane;
        ui.horizontal_top(|ui|{
            ui.allocate_ui_with_layout(vec2(145.,height),Layout::top_down(Align::Min),|ui|{
               ui.spacing_mut().item_spacing.y=4.;
               for (tab,(label,icon)) in [("General",Glyph::Settings),("Models",Glyph::Model),("Agent",Glyph::Agent),("Voice",Glyph::Mic),("Privacy",Glyph::Shield),("Help",Glyph::Help)].into_iter().enumerate(){
                let (r,hit)=ui.allocate_exact_size(vec2(142.,38.),Sense::click());
                hit.widget_info(||WidgetInfo::labeled(WidgetType::Button,true,label));
                let selected=self.settings_tab==tab;
                if selected||hit.hovered()||hit.has_focus(){ui.painter().rect_filled(r,11,if selected{c.pick.gamma_multiply(0.14)}else{c.soft});if hit.has_focus(){ui.painter().rect_stroke(r,11,Stroke::new(1.0_f32,c.accent),StrokeKind::Inside);}}
                let color=if selected||hit.has_focus()||hit.hovered()||hit.is_pointer_button_down_on(){c.accent}else{c.ink};
                glyph(ui.painter(),r.left_center()+vec2(19.,0.),icon,color);
                ink_text(ui.painter(),r.left_center()+vec2(38.,0.),Align2::LEFT_CENTER,label,ui_font(14.),color);
                if hit.on_hover_cursor(CursorIcon::PointingHand).clicked(){self.settings_tab=tab;}
               }
            });
            ui.add_space(24.);
            ui.vertical(|ui|{
             ui.set_width(ui.available_width());
             ScrollArea::vertical().id_salt(("section",self.settings_tab)).auto_shrink([false,false]).max_height(height).show(ui,|ui|match self.settings_tab{
              0=>{
                ui.label(text("Appearance",18.,c.ink).font(title(18.)));ui.add_space(4.);
                let mut mode=if self.data.follow_system{2}else{usize::from(self.data.light)};
                let before=mode;
                let (track,_)=ui.allocate_exact_size(vec2(246.,36.),Sense::hover());
                segments(ui,"appearance",track,&["Dark","Light","System"],&mut mode,true,c);
                if before!=mode{
                    self.data.follow_system=mode==2;
                    self.data.light=mode==1||mode==2&&ctx.input(|i|i.raw.system_theme==Some(Theme::Light));
                    apply_theme(ctx,self.data.light,self.pal().accent);
                    if mode==2{ctx.send_viewport_cmd(ViewportCommand::SetTheme(SystemTheme::SystemDefault));}
                    self.save();
                }
                ui.add_space(10.);
                    if self.private.is_none(){
                        let mut show = !self.data.hide_studio;
                        ui.add_enabled_ui(self.studio.is_none() && self.preparing.is_none(), |ui| {
                            if preference(ui, &mut show, "Show Studio", c) {
                                self.data.hide_studio = !show;
                                self.save();
                            }
                        });
                        ui.label(text(if self.studio.is_some() || self.preparing.is_some() {
                            "Leave Studio to change this setting."
                        } else {
                            "Hiding Studio keeps your models and settings on this PC."
                        }, 13., c.dim));
                        ui.add_space(5.);ui.label(text("Your name",15.,c.ink).font(ui_font(15.)));
                        if ui.add(field(&mut self.data.nickname,"What should the AI call you?",1,c).char_limit(40)).changed(){self.save();}
                        ui.label(text("Models you use can see this name, including Claude and GPT. Leave blank to omit it.",13.,c.dim));
                        ui.add_space(4.);
                        ui.add_space(5.);ui.label(text("Memory",15.,c.ink).font(ui_font(15.)));
                        if option(ui,false,"Memory and skills","Review, edit or forget saved details and reusable skills.",c){self.dialog=Some(Dialog::Memory);}
                        ui.add_space(4.);
                    }

                if self.private.is_some(){ui.label("Leave incognito to edit saved preferences.");}
              }
              1=>{                    ui.add_space(5.);ui.label(text("Models",15.,c.ink).font(ui_font(15.)));
                    if option(ui,false,"Manage models","Install, add or remove local models, or pick a Claude or ChatGPT model.",c){self.find_clouds();self.dialog=Some(Dialog::Models);}
                    if option(ui,false,"Connect Claude and ChatGPT","Use the plans you already have. Install and sign in from here.",c){self.dialog=Some(Dialog::Connect);}
                    ui.add_space(4.);
self.connections(ui,c);}
              2=>{                    ui.add_space(5.);ui.label(text("Agent actions",15.,c.ink).font(ui_font(15.)));
                    if option(ui,!self.data.auto,"Confirm each action","Commands, file writes, web searches and page fetches wait for your approval. Recommended.",c){self.data.auto=false;self.always=false;self.save();}
                    if option(ui,self.data.auto,"Autonomous","Agent mode acts without asking. A model can delete or overwrite files by mistake, and a web page it reads could mislead it. There is no undo.",c){self.data.auto=true;self.save();}
                    self.review_notes(ui,c);
                    ui.label(text("Applies to your next Agent message. Freebird keeps confirmation on. Chat mode never uses tools.",13.,c.dim));
                    ui.add_space(4.);
}
              3=>{
                    if self.private.is_none() && self.studio.is_none(){
                        ui.label(text("Freebird",18.,c.ink).font(title(18.)));
                        ui.add_space(4.);
                        self.hands_free_setting(ui,c);
                        ui.add_space(9.);
                        ui.separator();
                        ui.label(text("Speech corrections",15.,c.ink).font(ui_font(15.)));
                        if preference(ui,&mut self.data.brave_alias,"Suggest Brave for open, start or launch brace",c){self.store();}
                        ui.label(text("Desktop mode asks you to confirm each suggested app.",13.,c.dim));
                        ui.add_space(6.);ui.label(text("Vocabulary on this PC",14.,c.ink).font(ui_font(14.)));
                        ui.label(text("One per line, using Heard | Spelling | Pronunciation. Delete a line and save to forget it.",13.,c.dim));
                        ui.add(field(&mut self.dict_edit,"pasivity | Passivity | pass iv ity",2,c).char_limit(4096));
                        for line in self.dict_edit.lines().take(3){
                            if let Some((heard,_))=line.split_once('|'){
                                let shown=voice::correct(heard.trim(),&self.dict_edit,false);
                                let spoken=voice::correct(&shown,&self.dict_edit,true);
                                ui.label(text(format!("{} → {shown} → {spoken}",heard.trim()),13.,c.accent));
                            }
                        }
                        ui.add_space(4.);ui.label(text("Local examples · topic => preference or successful steps",14.,c.ink).font(ui_font(14.)));
                        ui.add(field(&mut self.example_edit,"One reviewed example per line. Avoid secrets.",2,c).char_limit(2000));
                        ui.horizontal(|ui|{
                            if ui.button("Save changes").clicked(){self.data.vocabulary=self.dict_edit.clone();self.data.examples=self.example_edit.clone();self.store();}
                            if ui.button("Clear vocabulary and examples").clicked(){self.dict_edit.clear();self.example_edit.clear();self.data.vocabulary.clear();self.data.brave_alias=false;self.data.examples.clear();self.store();}
                        });
                        let enabled=&mut self.data.free_personal;
                        if preference(ui,enabled,"Use reviewed examples in local Freebird",c){self.store();}
                    }
                    ui.add_space(4.);
                    ui.add_space(5.);ui.label(text("Calls",15.,c.ink).font(ui_font(15.)));
                    let push=self.data.push_to_talk;
                    if option(ui,!push,"Hands-free","Just talk. Pause when you are done, and talk over a reply to interrupt it.",c){self.data.push_to_talk=false;}
                    if option(ui,push,"Push to talk","The microphone records only while you hold F2 or the button.",c){self.data.push_to_talk=true;}
                    if push!=self.data.push_to_talk{self.save();if self.voice.is_some(){self.start_voice(ctx);}}
                    ui.add_space(10.);
                    ui.label(text("Playback voice",15.,c.ink).font(ui_font(15.)));
                    self.voices(ui,c);
                    ui.add_space(4.);
}
              4=>{                    ui.add_space(5.);ui.label(text("About",15.,c.ink).font(ui_font(15.)));
                    ui.label("Local models run in this process with no server and no telemetry. If you pick a Claude or ChatGPT model, your messages to it, and in Freebird your screen, go to that company under your own account. Otherwise the network is used only for downloads you start and for what Agent mode and Freebird do: web searches, page fetches and any command or app that goes online.");
                    ui.add_space(5.);ui.label(text("Privacy",15.,c.ink).font(ui_font(15.)));
                    ui.label("Regular chats and memory are encrypted for your Windows account in %LOCALAPPDATA%\\Emancipated.");
                    ui.label(text("Other programs running as you may access saved data. Incognito skips the library. Windows paging, screen capture and crash dumps are outside the app’s control.",14.,c.dim));
                    ui.label(text("8,192 tokens per request. Older exchanges are omitted when necessary. The model unloads after 3 minutes idle.",14.,c.dim));
                    self.erase_button(ui,c);
}
              _=>{ui.label(text("Help",18.,c.ink).font(title(18.)));ui.label("Hold Alt to see shortcuts. Alt+B opens Freebird. With hands-free chat enabled, it starts the microphone immediately."); if !self.data.hide_studio {ui.label("Open Studio from the sidebar. Install the optional local runtime, then choose Image or Video. Export to keep a preview.");} guide(ui,c);}
             });
            });
        });
    }
    fn modal(&mut self, ctx: &Context, d: Dialog) {
        let c = self.pal();
        let mut close = false;
        // Each window its own size: one id would squeeze a list into the last question's.
        let id = Id::new(("dialog", std::mem::discriminant(&d)));
        let popup=Modal::new(id).frame(Frame::new().fill(c.card.gamma_multiply(0.996)).corner_radius(18).stroke(Stroke::new(1.0_f32,c.edge)).inner_margin(22)).show(ctx,|ui|{
            // Lists get the room the window has. Questions stay small.
            let long=matches!(d,Dialog::Reader|Dialog::Settings|Dialog::Models|Dialog::Memory|Dialog::Skill(_)|Dialog::Freebird|Dialog::Voices);
            let screen=ctx.content_rect().size();
            ui.set_width(if d==Dialog::Settings{(screen.x-90.).min(820.)}else if long{(screen.x-90.).clamp(475.,720.)}else{475.});
            let tall=(screen.y-170.).min(860.);
            // The scroll bar gets its own space instead of covering the cards.
            ui.spacing_mut().scroll.floating_allocated_width=12.;
            let (name,action)=match d {Dialog::Memory=>("Memory and skills","Done"),Dialog::Skill(_)=>("Skill","Save"),Dialog::Erase=>("Clear all your data?","Delete everything"),Dialog::Delete=>("Delete this chat?","Delete"),Dialog::Rename=>("Rename chat","Save"),Dialog::Models=>("Models","Done"),Dialog::Remove(_)=>("Remove this model?","Remove"),Dialog::Install(i)=>(MODELS[i].name,"Download"),Dialog::Custom=>("Add a model","Download"),Dialog::Settings=>("Settings","Done"),Dialog::Connect=>("Connect your AI","Done"),Dialog::Voice=>("Set up calls","Download"),Dialog::Voices=>("Voice","Done"),Dialog::Reader=>("Window reader","Close"),Dialog::Freebird=>("Freebird","Start session"),Dialog::Project(0)=>("New project","CREATE"),Dialog::Project(_)=>("Project","Save"),Dialog::DropProject(_)=>("Delete this project?","Delete")};
            if d==Dialog::Settings{self.inner=true;}
            let back=match d {Dialog::Install(_)|Dialog::Custom|Dialog::Remove(_)=>Some(("Models",Dialog::Models)),Dialog::Settings=>None,Dialog::Skill(_)=>Some(("MEMORY AND SKILLS",Dialog::Memory)),_=>self.inner.then_some(("Settings",Dialog::Settings))};
            if let Some((label,to))=back && ui.add(Button::new(text(format!("‹ {label}"),12.,c.accent).font(ui_font(12.))).frame(false)).on_hover_cursor(CursorIcon::PointingHand).clicked(){self.dialog=Some(to);}
            ui.horizontal(|ui|{
                if d==Dialog::Freebird{let (badge,_)=ui.allocate_exact_size(vec2(30.,30.),Sense::hover());bird::mark(ui.painter(),badge.center(),26.,c.accent);}
                if d==Dialog::Settings{ui.add_space(3.);}
                ui.label(RichText::new(name).font(title(if d==Dialog::Settings{23.}else{21.})));
                ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                    close=cross(ui,"Close",c);
                });
            });
            ui.add_space(if d==Dialog::Settings{10.}else{4.});
            match d {
                Dialog::Connect=>self.connect(ui,c),
                Dialog::Skill(i)=>{ScrollArea::vertical().max_height(tall).show(ui,|ui|self.skill(ui,i,c));}
                Dialog::Erase=>{
                    ui.label("This deletes every chat, project, fact, skill, your note, your name and your settings from this PC. This action cannot be undone.");
                    ui.label(text("Models stay installed, and you stay signed in to Claude and ChatGPT. What those companies already received is covered by your account with them.",14.,c.dim));
                }
                Dialog::Models=>{ScrollArea::vertical().max_height(tall).show(ui,|ui|self.models(ui,c));}
                Dialog::Remove(i)=>{
                    let again=if i<MODELS.len(){"You can install it again at any time."}else{"You added this one yourself, so keep a copy if you may need it."};
                    ui.label(format!("This deletes the file of {} ({}) from this PC. {again}",self.model_name(i),self.model_size(i)));
                }
                Dialog::Install(i)=>{
                    let m=MODELS[i];
                    ui.label(format!("Choose the matching {} GGUF file ({}) or download it from the Ollama registry.",m.name,m.size()));
                    ui.label(text("Downloads connect to registry.ollama.ai and its file hosts. Only the model is requested. Chat history and memory stay on this PC.",14.,c.dim));
                    ui.label(text("The installer checks file size and SHA-256 before activating the model.",13.,c.dim));
                }
                Dialog::Memory=>{
                    ScrollArea::vertical().max_height(tall).show(ui,|ui|self.memories(ui,c));
                }
                Dialog::Custom=>{
                    ui.label(text("Add any GGUF model. Custom models are NOT size- or hash-verified: only add files you trust. Pick the prompt format that matches the model.",14.,c.dim));
                    ui.add_space(4.);
                    ui.label(text("Name",11.,c.dim).font(ui_font(11.)));
                    ui.add(field(&mut self.cm_name,"e.g. Dolphin 3 8B",1,c).char_limit(60));
                    ui.add_space(4.);
                    ui.label(text("DOWNLOAD URL (optional)",11.,c.dim).font(ui_font(11.)));
                    ui.add(field(&mut self.cm_url,"https://…/model.gguf, or use Local file",1,c));
                    ui.add_space(4.);
                    ui.horizontal(|ui|{
                        ui.label(text("PROMPT FORMAT",11.,c.dim).font(ui_font(11.)));
                        egui::ComboBox::from_id_salt("tmpl").selected_text(Template::ALL[self.cm_template].1).show_ui(ui,|ui|{
                            for (k,(_,label)) in Template::ALL.iter().enumerate(){
                                ui.selectable_value(&mut self.cm_template,k,*label);
                            }
                        });
                    });
                    ui.label(text("DOWNLOAD fetches the URL over HTTPS. Local file copies a GGUF already on this PC.",13.,c.dim));
                }
                Dialog::Settings=>self.settings_page(ui,ctx,c,tall),
                Dialog::Voice=>{
                    ui.label("Calls need two local models: Whisper to hear you (148 MB) and Kokoro to speak with natural voices (350 MB).");
                    ui.label(text("They come from huggingface.co and github.com and are checked by size and SHA-256. After that, calls work offline and nothing you say leaves this PC. Recordings stay in memory and are never saved.",14.,c.dim));
                    if !self.catalog.note.is_empty(){ui.label(text(&self.catalog.note,13.,c.accent));}
                }
                Dialog::Voices=>{ScrollArea::vertical().max_height(tall).show(ui,|ui|self.voices(ui,c));}
                Dialog::Reader=>{ScrollArea::vertical().max_height(tall).show(ui,|ui|self.reader_ui(ui,c));},Dialog::Freebird=>{ScrollArea::vertical().auto_shrink([false,false]).max_height((tall-48.).min(550.)).show(ui,|ui|self.freebird_setup(ui,c));}
                Dialog::Rename=>{ui.add(field(&mut self.edit,"Name",1,c).char_limit(90));}
                Dialog::Project(_)=>{
                    ui.label(text("Chats in a project follow its instructions and can use what was said in its other chats. Claude and ChatGPT models get the instructions, but never anything said to a local model.",14.,c.dim));
                    ui.add(field(&mut self.edit,"Name",1,c).char_limit(60));
                    ui.add(field(&mut self.brief,"Instructions or background (optional)",5,c).char_limit(2000));
                }
                Dialog::DropProject(_)=>{ui.label("Its chats are kept and move to Past chats. Its instructions and what was learned in it are deleted.");}
                Dialog::Delete=>{ui.label("This removes the conversation from your encrypted library. This action cannot be undone.");}
            }
            ui.add_space(6.);
            ui.horizontal(|ui|{
                if d==Dialog::Settings{ui.add_space((ui.available_width()-84.).max(0.));}
                let can_start=d!=Dialog::Freebird || (self.freebird_target().is_some() && (!self.data.free_voice || self.chat_blocker().is_none()));
                let action=if d==Dialog::Freebird && self.data.free_voice {"Start local voice chat"}else{action};
                let action_hit=ui.add_enabled(can_start, Button::new(text(action,13.,c.page).font(ui_font(13.))).corner_radius(18).fill(if matches!(d,Dialog::Delete|Dialog::Remove(_)|Dialog::DropProject(_)|Dialog::Erase){c.down}else{c.ink}).min_size(vec2(80.,38.)));
                if action_hit.clicked(){
                    match d {
                        Dialog::Skill(i)=>{
                            let skills=&mut self.data.learned.skills;
                            if skills.get(i).is_some_and(|s|s.steps.is_empty()||s.task.trim().is_empty()){skills.remove(i);}
                            self.save();self.dialog=Some(Dialog::Memory);return;
                        }
                        Dialog::Erase=>self.erase(ctx),
                        Dialog::Rename=>{
                            if self.edit.trim().is_empty(){return;}
                            if let Some(c)=self.data.chats.get_mut(self.pick){c.title=self.edit.trim().into();}self.store();
                        }
                        Dialog::Project(id)=>{
                            if self.edit.trim().is_empty(){return;}
                            self.save_project(ctx,id);
                        }
                        Dialog::DropProject(id)=>{
                            self.data.projects.retain(|p|p.id!=id);self.data.notebook.reset(id);self.notebook_editor=Default::default();
                            self.data.learned.notes.retain(|n|n.project!=id);
                            for c in &mut self.data.chats{if c.project==id{c.project=0;}}
                            if self.project==id{self.project=0;}
                            self.store();
                        }
                        Dialog::Delete=>self.delete_chat(ctx,self.pick),
                        Dialog::Remove(i)=>{self.remove_model(i);self.dialog=Some(Dialog::Models);return;}
                        Dialog::Install(i)=>{self.catalog.start(i,None);self.dialog=Some(Dialog::Models);return;}
                        Dialog::Custom=>{let url=self.cm_url.trim().to_string();if !url.is_empty(){self.add_custom(Source::Url(url),0);}return;}
                        Dialog::Voice=>{self.catalog.start_speech();return;}
                        Dialog::Freebird=>{self.begin_freebird(ctx);return;}
                        Dialog::Reader|Dialog::Memory|Dialog::Models|Dialog::Settings|Dialog::Connect|Dialog::Voices=>()
                    }
                    self.dialog=None;
                }
                if let Dialog::Install(i)=d && ui.button("LOCAL FILE").clicked() && let Some(path)=catalog::pick_file(self.owner){
                    self.catalog.start(i,Some(path));self.dialog=Some(Dialog::Models);
                }
                if d==Dialog::Custom && ui.button("LOCAL FILE").clicked() && let Some(path)=catalog::pick_file(self.owner){
                    let bytes=std::fs::metadata(&path).map(|m|m.len()).unwrap_or(0);
                    self.add_custom(Source::File(path),bytes);
                }
                if !matches!(d,Dialog::Reader|Dialog::Memory|Dialog::Models|Dialog::Settings|Dialog::Connect|Dialog::Voices)&&ui.button("Cancel").clicked(){self.dialog=None;}
            });
        });
        if close || popup.should_close() {
            self.dialog = None;
        }
        if self.dialog.is_none() {
            self.preview = None;
            self.inner = false;
            // The name or the memory may be another one now.
            self.facts = None;
            self.save();
            self.edit.clear();
            self.focus = true;
        }
    }
}

// A model number as saved, kept to models that still exist. `last` is on this PC.
fn known(model: usize, last: usize) -> usize {
    plan(model).map_or(model.min(last), |i| PLAN + i)
}
fn missing(claude: bool) -> &'static str {
    match claude {
        true => "Install Claude Code and sign in with your plan",
        false => "Install the ChatGPT app and sign in with your plan",
    }
}
// How a call begins. Another one each time.
fn greeting(fresh: bool, name: &str, n: usize) -> String {
    const FRESH: [&str; 8] = [
        "Hey, NAME. What's on your mind?",
        "Hi, NAME! What are we getting into today?",
        "Hey, NAME, good to hear from you. What's up?",
        "Hello, NAME. What can I do for you?",
        "Hey, NAME! Where do you want to start?",
        "Hi, NAME. I'm all ears.",
        "Hey, NAME, how's it going?",
        "Hi there, NAME. What are you working on?",
    ];
    const BACK: [&str; 4] = [
        "Hey, NAME, I'm here. Go ahead.",
        "Hi again, NAME. Where were we?",
        "I'm back, NAME. What's next?",
        "Okay, NAME, I'm listening.",
    ];
    let lines: &[&str] = if fresh { &FRESH } else { &BACK };
    let line = lines[n % lines.len()];
    match name {
        "" => line.replace(", NAME", ""),
        name => line.replace("NAME", name),
    }
}
// Whether a message may tell something about the user worth remembering.
// shortcut: English only, like calls; ask the model every time if that changes.
fn personal(s: &str) -> bool {
    const SIGNS: [&str; 24] = [
        "i",
        "i'm",
        "im",
        "i've",
        "i'd",
        "i'll",
        "my",
        "me",
        "mine",
        "myself",
        "we",
        "we're",
        "our",
        "us",
        "prefer",
        "always",
        "never",
        "remember",
        "forget",
        "actually",
        "favorite",
        "favourite",
        "name",
        "love",
    ];
    let s = s.to_lowercase().replace('’', "'");
    s.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .any(|w| SIGNS.contains(&w))
}
// Stands in until the chat has a proper name.
fn first_title(q: &str) -> String {
    let words = q.split_whitespace().collect::<Vec<_>>();
    words.join(" ").chars().take(60).collect()
}

fn guide(ui: &mut Ui, c: Palette) {
    for (name, body) in GUIDE {
        ui.label(text(name, 15., c.ink).font(ui_font(15.)));
        message(ui, body, c);
        ui.add_space(10.);
    }
}
// A telephone handset: tilted to call, lying flat to hang up.
fn code_rain(ui: &Ui, r: Rect, strength: f32, color: Color32) {
    const CODE: &[u8] =
        b"fn run(){let x=read(p)?;if ok{write(&f)}else{return Err(e)}}for i in 0..n{v[i]+=1;}";
    const TAIL: usize = 14;
    const STEP: f32 = 17.;
    let ctx = ui.ctx();
    let mut moving = 1i32;
    unsafe {
        let out = (&raw mut moving).cast();
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, out, 0);
    }
    if moving != 0 && ctx.input(|i| i.focused) {
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }
    let time = if moving != 0 {
        ctx.input(|i| i.time)
    } else {
        7.
    };
    let p = ui.painter().with_clip_rect(r);
    let span = r.height() + STEP * TAIL as f32;
    for col in 0..(r.width() / 26.) as usize {
        // Any fixed scramble will do: every column has its own pace and start.
        let seed = (col * 7919 + 131) % 997;
        let pace = 28. + (seed % 46) as f64;
        let head = ((time * pace + (seed * 13) as f64) % span as f64) as f32;
        let row = (head / STEP) as usize;
        for i in 0..TAIL.min(row + 1) {
            let glyph = CODE[(seed + row - i) % CODE.len()] as char;
            let fade = strength * (1. - i as f32 / TAIL as f32);
            p.text(
                pos2(
                    r.left() + 13. + col as f32 * 26.,
                    r.top() + (row - i) as f32 * STEP,
                ),
                Align2::CENTER_TOP,
                glyph,
                ui_font(13.),
                color.gamma_multiply(fade),
            );
        }
    }
}
// The start of a name, for places with little room.
fn brief(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) {
        Some((i, _)) => format!("{}…", s[..i].trim_end()),
        None => s.into(),
    }
}
// One line of the sidebar's list, and the title above a group of them.
fn list_row(ui: &mut Ui, w: f32, inset: f32, name: &str, on: bool, c: Palette) -> Response {
    let (row, response) = ui.allocate_exact_size(vec2(w, 36.), Sense::click());
    if on || response.hovered() || response.has_focus() {
        let band = row.shrink2(vec2(8., 2.));
        ui.painter()
            .rect_filled(band, 8, if on { c.fill } else { c.soft });
    }
    ui.painter()
        .with_clip_rect(ui.clip_rect().intersect(row.shrink2(vec2(16., 0.))))
        .text(
            row.left_center() + vec2(inset, 0.),
            Align2::LEFT_CENTER,
            name,
            if on {
                ui_font(14.)
            } else {
                FontId::proportional(14.)
            },
            c.ink,
        );
    response.on_hover_cursor(CursorIcon::PointingHand)
}
fn list_head(ui: &mut Ui, w: f32, name: &str, end: &str, c: Palette) -> Response {
    let (row, response) = ui.allocate_exact_size(vec2(w, 36.), Sense::click());
    let y = row.center().y + 2.;
    let p = ui.painter();
    p.text(
        pos2(row.left() + 18., y),
        Align2::LEFT_CENTER,
        name,
        ui_font(12.),
        c.dim,
    );
    let size = if end == "+" { 18. } else { 12. };
    p.text(
        pos2(row.right() - 19., y),
        Align2::RIGHT_CENTER,
        end,
        ui_font(size),
        c.dim,
    );
    response
}
// A small button that belongs to the line above it.
fn chip(ui: &mut Ui, label: &str) -> Response {
    if matches!(label, "Retry" | "Copy reply" | "Copy prompt") {
        let (r, resp) = ui.allocate_exact_size(
            vec2(
                match label {
                    "Retry" => 66.,
                    "Copy prompt" => 115.,
                    _ => 101.,
                },
                30.,
            ),
            Sense::click(),
        );
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        let c = if resp.hovered() || resp.has_focus() {
            ui.painter()
                .rect_filled(r, 6, ui.visuals().widgets.hovered.weak_bg_fill);
            ui.visuals().text_color()
        } else {
            ui.visuals().weak_text_color()
        };
        glyph(
            ui.painter(),
            r.left_center() + vec2(13., 0.),
            if label == "Retry" {
                Glyph::Retry
            } else {
                Glyph::Copy
            },
            c,
        );
        ui.painter().text(
            r.left_center() + vec2(28., 0.),
            Align2::LEFT_CENTER,
            label,
            ui_font(13.),
            c,
        );
        return resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let label = RichText::new(label).font(ui_font(13.));
    ui.spacing_mut().button_padding = vec2(10., 4.);
    ui.add(
        Button::new(label.color(ui.visuals().weak_text_color()))
            .frame_when_inactive(false)
            .min_size(vec2(0., 28.)),
    )
}
// A small x that takes something out of a list.
fn cross(ui: &mut Ui, tip: &str, c: Palette) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(26., 26.), Sense::click());
    let resp = resp
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
    let on = resp.hovered() || resp.has_focus();
    glyph(
        ui.painter(),
        r.center(),
        Glyph::Close,
        if on { c.accent } else { c.dim },
    );
    resp.clicked()
}
// Align actual painted glyphs, excluding font ascent and line leading.
fn ink_text(
    p: &Painter,
    at: Pos2,
    align: Align2,
    label: impl ToString,
    font: FontId,
    color: Color32,
) {
    let galley = p.layout_no_wrap(label.to_string(), font, color);
    let bounds = galley.mesh_bounds;
    if !bounds.is_positive() {
        return;
    }
    let center = if align == Align2::LEFT_CENTER {
        bounds.left_center()
    } else {
        bounds.center()
    };
    p.galley(at - center.to_vec2(), galley, color);
}
fn private_action(
    ui: &Ui,
    area: Rect,
    private: bool,
    enabled: bool,
    tip: &str,
    mut c: Palette,
) -> bool {
    let hit = mouse(ui, "incog", area).on_hover_text(tip);
    hit.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, private, "Incognito"));
    if private {
        c.pick = c.iris_pick;
        c.accent = c.iris;
    }
    round_action(ui.painter(), &hit, Glyph::Private, private, c);
    enabled && hit.clicked()
}
fn preference(ui: &mut Ui, value: &mut bool, label: &str, c: Palette) -> bool {
    let (r, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::click());
    let hit = hit.on_hover_cursor(CursorIcon::PointingHand);
    let changed = hit.clicked();
    if changed {
        *value = !*value;
    }
    hit.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, *value, label));
    let track = Rect::from_center_size(r.left_center() + vec2(22., 0.), vec2(38., 22.));
    let t = ui.ctx().animate_bool_with_time(hit.id, *value, 0.14);
    ui.painter()
        .rect_filled(track, 11, if *value { c.pick } else { c.fill });
    if hit.has_focus() || hit.hovered() {
        ui.painter().rect_stroke(
            track.expand(2.),
            13,
            Stroke::new(1.0_f32, c.accent),
            StrokeKind::Inside,
        );
    }
    ui.painter().circle_filled(
        track.left_center() + vec2(11. + 16. * t, 0.),
        8.,
        if *value { Color32::BLACK } else { c.dim },
    );
    ink_text(
        ui.painter(),
        r.left_center() + vec2(53., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.),
        c.ink,
    );
    changed
}
fn round_action(p: &Painter, hit: &Response, icon: Glyph, active: bool, c: Palette) {
    let center = hit.rect.center();
    p.circle_filled(
        center,
        17.,
        if active {
            c.pick
        } else if hit.hovered() {
            c.fill
        } else {
            c.soft
        },
    );
    if hit.has_focus() {
        p.circle_stroke(center, 17., Stroke::new(1.5_f32, c.accent));
    }
    glyph(
        p,
        center,
        icon,
        if active {
            Color32::BLACK
        } else if hit.hovered() {
            c.accent
        } else {
            c.ink
        },
    );
}

fn segments(
    ui: &Ui,
    key: &str,
    track: Rect,
    labels: &[&str],
    selected: &mut usize,
    enabled: bool,
    c: Palette,
) {
    let p = ui.painter();
    let inner = track.shrink(3.);
    let step = inner.width() / labels.len() as f32;
    let mut hits = Vec::with_capacity(labels.len());
    for i in 0..labels.len() {
        let area = rect(
            inner.left() + i as f32 * step,
            inner.top(),
            step,
            inner.height(),
        );
        let mut hit = mouse(ui, (key, i), area);
        if key == "conversation-mode" {
            hit = hit.on_hover_text(if i == 0 {
                "Chat without tools"
            } else {
                "Agent can use files, commands and web tools"
            });
        }
        if enabled {
            if hit.clicked() {
                *selected = i;
            }
            if hit.has_focus() {
                let delta = ui.input_mut(|input| {
                    if input.consume_key(Modifiers::NONE, Key::ArrowRight) {
                        1
                    } else if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                        -1
                    } else {
                        0
                    }
                });
                if delta != 0 {
                    *selected = i.saturating_add_signed(delta).min(labels.len() - 1);
                    ui.memory_mut(|m| m.request_focus(ui.id().with((key, *selected))));
                }
            }
        }
        hits.push(hit);
    }
    let t = ui
        .ctx()
        .animate_value_with_time(ui.id().with((key, "thumb")), *selected as f32, 0.16);
    let thumb = rect(inner.left() + t * step, inner.top(), step, inner.height());
    p.rect_filled(track, 19, c.fill.gamma_multiply(0.80));
    p.rect_filled(thumb, 16, c.pick);
    for (i, (hit, &label)) in hits.iter().zip(labels).enumerate() {
        hit.widget_info(|| {
            WidgetInfo::selected(WidgetType::RadioButton, enabled, i == *selected, label)
        });
        if hit.has_focus() {
            p.rect_stroke(
                hit.rect.expand(2.),
                18,
                Stroke::new(1.5_f32, c.accent),
                StrokeKind::Inside,
            );
        }
        let covered = thumb.contains(hit.rect.center()) && (t - i as f32).abs() < 0.001;
        let color = if covered {
            Color32::BLACK
        } else if hit.hovered() {
            c.ink
        } else {
            c.dim
        };
        ink_text(
            p,
            hit.rect.center(),
            Align2::CENTER_CENTER,
            label,
            ui_font(14.),
            color,
        );
        if !covered && hit.rect.intersects(thumb) {
            ink_text(
                &p.with_clip_rect(thumb.intersect(ui.clip_rect())),
                hit.rect.center(),
                Align2::CENTER_CENTER,
                label,
                ui_font(14.),
                Color32::BLACK,
            );
        }
    }
}

// lucide-static 0.468.0. See fonts/lucide-LICENSE.txt.
#[derive(Clone, Copy)]
enum Glyph {
    New,
    Studio,
    Model,
    Settings,
    Mic,
    Help,
    Shield,
    Send,
    Stop,
    Copy,
    Retry,
    Search,
    Plus,
    Bird,
    Call,
    End,
    Private,
    Folder,
    Collapse,
    Close,
    Agent,
}
fn glyph(p: &Painter, at: Pos2, kind: Glyph, color: Color32) {
    let size = match kind {
        Glyph::Plus => 20.,
        Glyph::Call | Glyph::Private | Glyph::End | Glyph::Mic => 16.,
        Glyph::New | Glyph::Studio | Glyph::Bird => 18.,
        Glyph::Send | Glyph::Stop | Glyph::Copy | Glyph::Retry | Glyph::Search => 16.,
        _ => 18.,
    };
    let ch = match kind {
        Glyph::New => '\u{e175}',      // square-pen
        Glyph::Studio => '\u{e5e3}',   // image-play
        Glyph::Model => '\u{e52d}',    // layers
        Glyph::Settings => '\u{e244}', // settings-2
        Glyph::Mic => '\u{e11b}',      // mic
        Glyph::Help => '\u{e082}',     // circle-help
        Glyph::Shield => '\u{e15b}',   // shield
        Glyph::Send => '\u{e04e}',     // arrow-up
        Glyph::Stop => '\u{e16a}',     // square
        Glyph::Copy => '\u{e0a2}',     // copy
        Glyph::Retry => '\u{e14b}',    // rotate-ccw
        Glyph::Search => '\u{e154}',   // search
        Glyph::Plus => '\u{e140}',
        Glyph::Bird => '\u{e3c8}',
        Glyph::Call => '\u{e136}',     // phone
        Glyph::End => '\u{e13b}',      // phone-off
        Glyph::Private => '\u{e0bf}',  // eye-off
        Glyph::Folder => '\u{e0dc}',   // folder
        Glyph::Collapse => '\u{e21b}', // panel-left-close
        Glyph::Close => '\u{e1b1}',    // x
        Glyph::Agent => '\u{e1ba}',    // bot
    };
    ink_text(
        p,
        at,
        Align2::CENTER_CENTER,
        ch,
        FontId::new(size, FontFamily::Name("icons".into())),
        color,
    );
}
fn folder(p: &Painter, at: Pos2, color: Color32) {
    glyph(p, at, Glyph::Folder, color);
}
fn before_call(s: &str) -> &str {
    s.split("<tool_call>").next().unwrap_or("").trim()
}
// One agent action: what it wants to do, the approval buttons, and the result.
fn step(
    ui: &mut Ui,
    s: &Step,
    current: bool,
    asking: bool,
    choice: &mut Option<Approval>,
    c: Palette,
) {
    if s.reply.contains("<tool_call>") && !before_call(&s.reply).is_empty() {
        message(ui, before_call(&s.reply), c);
    }
    let edge = if asking { c.accent } else { c.edge };
    Frame::new()
        .inner_margin(12)
        .fill(c.card)
        .stroke(Stroke::new(1.0_f32, edge))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(text(s.tool.to_uppercase(), 12.5, c.accent).font(ui_font(14.)));
                let state = if asking {
                    "NEEDS YOUR APPROVAL"
                } else if current && s.result.is_empty() {
                    "RUNNING"
                } else {
                    ""
                };
                ui.label(text(state, 12., c.dim).font(ui_font(12.)));
            });
            let block = |ui: &mut Ui, id: &str, body: &str, color| {
                ScrollArea::vertical()
                    .id_salt(id)
                    .max_height(180.)
                    .show(ui, |ui| {
                        ui.add(
                            Label::new(RichText::new(body).font(mono(13.)).color(color))
                                .wrap()
                                .selectable(true),
                        );
                    });
            };
            block(ui, "detail", &s.detail, c.ink);
            if asking {
                ui.horizontal(|ui| {
                    for (label, value) in [
                        ("APPROVE", Approval::Yes),
                        ("Deny", Approval::No),
                        ("ALWAYS THIS SESSION", Approval::Always),
                    ] {
                        if ui.button(label).clicked() {
                            *choice = Some(value);
                        }
                    }
                });
                ui.label(text(
                    "Always approves every later action until you switch chats or close the app.",
                    12.5,
                    c.dim,
                ));
            }
            if !s.result.is_empty() {
                let preview = s.result.lines().take(4).collect::<Vec<_>>().join("\n");
                let preview = cap(preview, 400);
                ui.label(RichText::new(&preview).font(mono(12.5)).color(c.dim));
                if preview.len() < s.result.trim_end().len() {
                    CollapsingHeader::new(text("Full result", 13., c.dim))
                        .id_salt("full")
                        .show(ui, |ui| block(ui, "result", &s.result, c.dim));
                }
            }
        });
    ui.add_space(6.);
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        if let Some(dir) = &self.waiting_profile {
            // Never replace a live draft or downgrade to a different, temporary profile.
            if !Vault::in_use(dir) {
                *self = Self::new(ctx, self.root.clone(), dir.clone());
                ctx.request_repaint();
            } else {
                CentralPanel::default().show(ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(ui.available_height() * 0.38);
                        ui.heading("Emancipated is open in another window");
                        ui.label("Finish your work and close the other window to load your profile here.");
                        ui.label("Your microphone is off.");
                    });
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(750));
            }
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.stop_voice();
            return;
        }
        // Keep native widgets in sync when entering or leaving a private Studio session.
        if ctx.style().visuals.selection.stroke.color != self.pal().accent {
            apply_theme(ctx, self.data.light, self.pal().accent);
        }
        if self.data.follow_system {
            if let Some(theme) = ctx.input(|i| i.raw.system_theme)
                && self.data.light != (theme == Theme::Light)
            {
                self.data.light = theme == Theme::Light;
                apply_theme(ctx, self.data.light, self.pal().accent);
            }
            ctx.send_viewport_cmd(ViewportCommand::SetTheme(SystemTheme::SystemDefault));
        }
        if let Some(rx) = &self.preparing {
            match rx.try_recv() {
                Ok(Reply::Status(_)) => {
                    self.preparing = None;
                    self.notice.clear();
                    let mut studio = studio::Studio::new(self.root.clone());
                    studio.private = self.private.is_some();
                    self.studio = Some(studio);
                }
                Err(mpsc::TryRecvError::Empty) => (),
                _ => {
                    self.preparing = None;
                    self.notice = "Could not release model.".into();
                }
            }
        }
        if self.preparing.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(35));
            return;
        }
        self.tick(ctx);
        if self.free.is_some() && ctx.input(|i| i.viewport().minimized == Some(true)) {
            self.stop_voice();
        }
        self.poll_talk(ctx);
        self.tick_freebird();
        if self.dialog.is_none() && self.free.is_none() && free_shortcut(ctx) {
            self.open_freebird(ctx);
        }
        self.listen(ctx);
        self.take_name();
        self.catalog.poll(ctx);
        if self.dialog == Some(Dialog::Voice) && self.catalog.speech_ready() {
            self.dialog = None;
            self.start_voice(ctx);
        }
        if let Some(m) = self.catalog.finished_custom.take() {
            self.data.custom.push(m);
            self.save();
            self.catalog.refresh();
        }
        if let Ok(win) = frame.window_handle()
            && let RawWindowHandle::Win32(h) = win.as_raw()
        {
            self.owner = h.hwnd.get();
            static START: std::sync::Once = std::sync::Once::new();
            START.call_once(|| desktop::start(None));
            if self.caption_light != Some(self.data.light) {
                style::caption(self.owner, self.pal());
                self.caption_light = Some(self.data.light);
            }
        }
        let private = self.private.is_some() || self.studio.as_ref().is_some_and(|s| s.private);
        if private {
            ctx.input_mut(|i| {
                i.events
                    .retain(|event| !matches!(event, egui::Event::Copy | egui::Event::Cut))
            });
        }
        if self.dialog.is_none()
            && self.free.is_none()
            && !self.data.hide_studio
            && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::S))
        {
            self.open_studio();
        }
        if self.dialog.is_none()
            && self.free.is_none()
            && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Comma))
        {
            self.dialog = Some(Dialog::Settings);
        }
        if self.free.is_none()
            && self.dialog.is_none()
            && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::N))
        {
            self.switch(ctx, self.private.is_some(), None);
        }
        CentralPanel::default()
            .frame(Frame::new().fill(self.pal().page))
            .show(ctx, |ui| {
                if self.free.is_some() {
                    return self.freebird_bar(ui);
                }
                let r = ui.max_rect();
                let width = if self.collapsed {
                    56.
                } else if r.width() < 960. {
                    210.
                } else {
                    238.
                };
                let sidebar = rect(r.left(), r.top(), width, r.height());
                if self.collapsed {
                    self.rail(ui, sidebar);
                } else {
                    self.sidebar(ui, sidebar);
                }
                if self.studio.is_some() {
                    return self.studio_page(
                        ui,
                        rect(sidebar.right(), r.top(), r.width() - width, r.height()),
                    );
                }
                self.center(
                    ui,
                    rect(sidebar.right(), r.top(), r.width() - width, r.height()),
                );
            });
        if let Some(d) = self.dialog {
            self.modal(ctx, d);
        }
        if self.dialog != Some(Dialog::Reader) {
            self.reader = Default::default();
        }
        // Keep capture exclusion active through the frame that drops the private chat.
        let exclude =
            private || self.private.is_some() || self.studio.as_ref().is_some_and(|s| s.private);
        if exclude {
            ctx.output_mut(|o| o.commands.clear());
        }
        // Freebird must not see its own bar while it works.
        let exclude = exclude
            || self.studio.is_some()
            || self.free.as_ref().is_some_and(|f| f.busy && !f.asking);
        if exclude != self.capture_excluded
            && let Ok(window) = frame.window_handle()
            && let RawWindowHandle::Win32(handle) = window.as_raw()
        {
            let affinity = if exclude {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            if unsafe { SetWindowDisplayAffinity(handle.hwnd.get() as _, affinity) } != 0 {
                self.capture_excluded = exclude;
            }
        }
    }
    fn persist_egui_memory(&self) -> bool {
        false
    }
}
fn app_icon() -> IconData {
    IconData {
        rgba: include_bytes!(concat!(env!("OUT_DIR"), "/icon.rgba")).to_vec(),
        width: 256,
        height: 256,
    }
}
fn main() -> eframe::Result {
    engine::restrict_dlls();
    let exe = std::env::current_exe().unwrap();
    let mut root = exe.parent().unwrap().to_path_buf();
    if !root.join("runtime").is_dir()
        && root
            .parent()
            .and_then(|p| p.file_name())
            .is_some_and(|p| p == "target")
    {
        root = root.parent().unwrap().parent().unwrap().to_path_buf();
    }
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("Local profile required"))
        .join("Emancipated");
    // Preview builds keep drafts and the vault isolated, but reuse the verified per-user media library.
    let dir = if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--preview-profile")
    {
        dir.join("Preview").join(format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
        ))
    } else {
        dir
    };
    let icon = app_icon();
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(" ")
            .with_inner_size([1170., 780.])
            .with_min_inner_size(SMALLEST)
            .with_icon(icon),
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "Emancipated",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(&cc.egui_ctx, root, dir)))),
    )
}
#[cfg(test)]
mod privacy {
    use super::*;
    use std::fs;

    #[test]
    fn synthetic_ui_paste_and_reader_off() {
        let dir = std::env::temp_dir().join(format!("emancipated-ui-{}", std::process::id()));
        let ctx = Context::default();
        setup(&ctx);
        let (tx, rx) = mpsc::channel();
        let (_, events) = mpsc::channel();
        let mut a = App::with_channels(dir.clone(), tx, events);
        a.focus = true;
        for frame in 0..5 {
            let mut raw = RawInput {
                screen_rect: Some(rect(0., 0., 1170., 780.)),
                ..Default::default()
            };
            if frame == 2 {
                raw.events
                    .push(egui::Event::Paste("a synthetic note".into()));
            }
            if frame == 3 {
                a.dialog = Some(Dialog::Reader);
            }
            let out = ctx.run(raw, |ctx| {
                CentralPanel::default().show(ctx, |ui| a.center(ui, ui.max_rect()));
                if let Some(d) = a.dialog {
                    a.modal(ctx, d);
                }
            });
            assert!(!out.shapes.is_empty());
        }
        assert_eq!(a.input, "a synthetic note");
        assert!(a.mic.is_none() && a.free.is_none() && rx.try_recv().is_err());
        drop(a);
        for name in ["instance.lock", "library.vault"] {
            let _ = fs::remove_file(dir.join(name));
        }
        let _ = fs::remove_dir(dir);
    }
    #[test]
    fn hidden_studio_keeps_draft_and_cannot_start() {
        let (tx, jobs) = mpsc::channel();
        let mut app = App::with_channels(
            std::env::temp_dir().join("studio-hidden-fixture"),
            tx,
            mpsc::channel().1,
        );
        app.data.hide_studio = true;
        app.input = "keep me".into();
        app.open_studio();
        assert!(app.studio.is_none() && app.preparing.is_none() && jobs.try_recv().is_err());
        assert_eq!(app.input, "keep me");
    }
    #[test]
    fn sidebar_studio_requests_one_release_without_sending_a_draft() {
        let dir = std::env::temp_dir().join(format!("emancipated-studio-{}", std::process::id()));
        let ctx = Context::default();
        setup(&ctx);
        let (tx, rx) = mpsc::channel();
        let mut a = App::with_channels(dir.clone(), tx, mpsc::channel().1);
        a.input = "keep my draft".into();
        a.busy = true;
        a.open_studio();
        assert!(rx.try_recv().is_err());
        a.busy = false;
        for pressed in [false, true, false] {
            let pos = pos2(82., 120.);
            let mut raw = RawInput {
                screen_rect: Some(rect(0., 0., 1170., 780.)),
                ..Default::default()
            };
            raw.events.push(egui::Event::PointerMoved(pos));
            raw.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
            let _ = ctx.run(raw, |ctx| {
                CentralPanel::default().show(ctx, |ui| a.sidebar(ui, rect(0., 0., 248., 780.)));
            });
        }
        let release = rx.try_recv().unwrap();
        assert!(
            release.turns.is_empty() && release.spec.file.is_empty() && release.cloud.is_none()
        );
        a.open_studio();
        assert!(rx.try_recv().is_err());
        assert_eq!(a.input, "keep my draft");
        drop(a);
        let _ = fs::remove_dir_all(dir);
    }
    #[test]
    fn shortcut_labels_use_the_focused_window() {
        let ctx = Context::default();
        setup(&ctx);
        let (tx, _) = mpsc::channel();
        let mut app = App::with_channels(
            std::env::temp_dir().join("emancipated-menu-fixture"),
            tx,
            mpsc::channel().1,
        );
        for (focused, alt) in [(true, false), (true, true), (false, true), (true, false)] {
            let raw = RawInput {
                screen_rect: Some(rect(0., 0., 1170., 780.)),
                focused,
                modifiers: if alt { Modifiers::ALT } else { Modifiers::NONE },
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                CentralPanel::default().show(ctx, |ui| app.sidebar(ui, rect(0., 30., 238., 750.)));
            });
            let has = |label: &str| {
                out.shapes
                    .iter()
                    .any(|shape| matches!(&shape.shape,Shape::Text(t) if t.galley.text()==label))
            };
            for label in ["File", "Edit", "View", "Window"] {
                assert!(!has(label), "{label}");
            }
            for label in ["Ctrl+N", "Ctrl+Shift+S", "Alt+B"] {
                assert_eq!(has(label), focused && alt, "{label}");
            }
        }
    }
    #[test]
    fn alt_hints_are_scoped_and_do_not_repeat() {
        let ctx = Context::default();
        for (focused, alt, repeat) in [
            (true, true, false),
            (true, true, true),
            (true, false, false),
            (false, true, false),
        ] {
            let modifiers = if alt { Modifiers::ALT } else { Modifiers::NONE };
            let events = vec![egui::Event::Key {
                key: Key::B,
                physical_key: None,
                pressed: true,
                repeat,
                modifiers,
            }];
            let _ = ctx.run(
                RawInput {
                    focused,
                    modifiers,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    assert_eq!(hints(ctx), focused && alt);
                    assert_eq!(free_shortcut(ctx), focused && alt && !repeat);
                    assert!(!free_shortcut(ctx));
                },
            );
        }
    }
    #[test]
    fn sidebar_freebird_preserves_draft_and_stays_idle_until_task() {
        let ctx = Context::default();
        setup(&ctx);
        let (tx, rx) = mpsc::channel();
        let mut app = App::with_channels(
            std::env::temp_dir().join("emancipated-bird-fixture"),
            tx,
            mpsc::channel().1,
        );
        app.input = "keep the chat draft".into();
        app.data.brain = LOCAL + 1;
        app.catalog.ready[1] = true;
        let screen = rect(0., 0., 1170., 780.);
        let click = |pos: Pos2, pressed: bool| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]
        };
        let draw = |app: &mut App, events: Vec<egui::Event>| {
            let area = if app.free.is_some() {
                Rect::from_min_size(Pos2::ZERO, BAR)
            } else {
                screen
            };
            ctx.run(
                RawInput {
                    screen_rect: Some(area),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        if app.free.is_some() {
                            app.freebird_bar(ui)
                        } else {
                            app.sidebar(ui, rect(0., 0., 238., 780.))
                        }
                    });
                    if let Some(d) = app.dialog {
                        app.modal(ctx, d);
                    }
                },
            )
        };
        for pressed in [false, true, false] {
            draw(&mut app, click(pos2(84., 161.), pressed));
        }
        assert!(app.dialog == Some(Dialog::Freebird) && app.free.is_none());
        for _ in 0..12 {
            draw(&mut app, vec![]);
        }
        let pos = draw(&mut app, vec![])
            .shapes
            .into_iter()
            .find_map(|s| match s.shape {
                Shape::Text(t) if t.galley.text() == "Start session" => {
                    Some(t.pos + t.galley.size() / 2.)
                }
                _ => None,
            })
            .unwrap();
        for pressed in [false, true, false] {
            draw(&mut app, click(pos, pressed));
        }
        assert!(
            app.free.is_some() && app.mic.is_none() && app.input.is_empty(),
            "start {pos:?} free {} dialog {} draft {}",
            app.free.is_some(),
            app.dialog.is_some(),
            app.input.len()
        );
        for busy in [false, true] {
            app.free.as_mut().unwrap().busy = busy;
            let out = draw(&mut app, vec![]);
            assert!(out.shapes.iter().any(|s|matches!(&s.shape,Shape::Text(t) if t.galley.text()==if busy{"Stop"}else{"Ready"})));
        }
        app.free.as_mut().unwrap().busy = false;
        app.data.brave_alias = true;
        app.spoken_task("Open brace.".into());
        assert_eq!(app.free.as_ref().unwrap().proposal, Some("Brave"));
        let out = draw(&mut app, vec![]);
        assert!(
            out.shapes.iter().any(
                |s| matches!(&s.shape,Shape::Text(t) if t.galley.text()=="Open Brave locally?")
            )
        );
        for pressed in [false, true, false] {
            draw(&mut app, click(pos2(BAR.x - 145., BAR.y - 22.), pressed));
        }
        assert!(app.free.as_ref().unwrap().proposal.is_none());
        app.data.brave_alias = false;
        app.input = "typed independently".into();
        app.spoken_task("Open brace.".into());
        assert_eq!(app.input, "typed independently");
        assert!(!app.free.as_ref().unwrap().busy);
        app.input.clear();
        app.spoken_task("Please start the calculator.".into());
        assert_eq!(app.free.as_ref().unwrap().proposal, Some("Calculator"));
        app.spoken_task("Cancel.".into());
        assert!(app.free.as_ref().unwrap().proposal.is_none());
        app.spoken_task("Do not open Brave.".into());
        assert!(app.input.is_empty());
        assert!(!app.free.as_ref().unwrap().busy);
        app.input = "session only".into();
        for pressed in [false, true, false] {
            draw(&mut app, click(pos2(BAR.x - 21., BAR.y - 22.), pressed));
        }
        assert!(app.free.is_none() && app.mic.is_none());
        assert_eq!(app.input, "keep the chat draft");
        app.private = Some(Default::default());
        app.open_freebird(&ctx);
        assert!(app.free.is_none() && app.dialog != Some(Dialog::Freebird) && app.mic.is_none());
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn local_agent_notebook_scope_and_authority() {
        use emancipated::notebook::{Entry, now};
        let dir = std::env::temp_dir().join(format!("emancipated-notes-{}", std::process::id()));
        let ctx = Context::default();
        let (tx, rx) = mpsc::channel();
        let (events, inbox) = mpsc::channel();
        let mut a = App::with_channels(dir.clone(), tx, inbox);
        a.data.notebook.enabled = true;
        assert!(a.data.notebook.approve(
            Entry {
                key: "calendar".into(),
                value: "Prefer week view".into(),
                ..Default::default()
            },
            None,
            now()
        ));
        a.set_agent(true);
        a.input = "calendar".into();
        a.submit(&ctx, false);
        let job = rx.recv().unwrap();
        assert!(job.aside.contains("Prefer week view"));
        assert!(!job.tools.unwrap().auto);
        events.send(Reply::Error("Stopped".into())).unwrap();
        a.tick(&ctx);
        a.switch(&ctx, true, None);
        a.set_agent(true);
        let before = fs::read(dir.join("library.vault")).unwrap();
        a.input = "calendar".into();
        a.submit(&ctx, false);
        let private = rx.recv().unwrap();
        assert!(!private.aside.contains("Prefer week view") && private.memory.is_empty());
        assert_eq!(before, fs::read(dir.join("library.vault")).unwrap());
        drop(a);
        let (_, d) = Vault::open(&dir).unwrap();
        assert_eq!(d.notebook.entries.len(), 1);
        let _ = fs::remove_dir_all(dir);
    }
    #[test]
    fn speech_waits_its_turn_and_never_approves() {
        let dir = std::env::temp_dir().join(format!("emancipated-voice-{}", std::process::id()));
        let ctx = Context::default();
        let (tx, requests) = mpsc::channel();
        let (_responses, rx) = mpsc::channel();
        let mut app = App::with_channels(dir.clone(), tx, rx);
        app.heard = "first question".into();
        app.listen(&ctx);
        assert_eq!(requests.recv().unwrap().turns[0].user, "first question");
        app.heard = "second".into();
        app.listen(&ctx);
        assert!(app.busy && app.input.is_empty(), "waits for the reply");
        app.asking = true;
        app.listen(&ctx);
        assert!(app.asking && requests.try_recv().is_err());
        assert_eq!(app.input, "second", "kept as a draft");
        app.busy = false;
        app.heard = "spoken in incognito".into();
        app.switch(&ctx, false, None);
        app.listen(&ctx);
        assert!(requests.try_recv().is_err());
        drop(app);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn project_chats_share_context() {
        let dir = std::env::temp_dir().join(format!("emancipated-proj-{}", std::process::id()));
        let ctx = Context::default();
        let (tx, requests) = mpsc::channel();
        let mut app = App::with_channels(dir.clone(), tx, mpsc::channel().1);
        let chat = |app: &mut App, model, ask: &str, answer: &str| {
            app.model = model;
            app.input = ask.into();
            app.submit(&ctx, false);
            app.busy = false;
            app.chat_mut().turns.last_mut().unwrap().answer = answer.into();
            requests.recv().unwrap().memory
        };
        app.data.memory = "private note".into();
        chat(&mut app, 1, "Outside", "Unrelated outside answer.");
        (app.edit, app.brief) = ("Garden".into(), "Metric units.".into());
        app.save_project(&ctx, 0);
        chat(&mut app, 1, "Which roses?", "Plant Iceberg roses.");
        let id = app.data.projects[0].id;
        app.switch(&ctx, false, None);
        app.project = id;
        let seen = chat(&mut app, 1, "What did we say on roses?", "Iceberg.");
        assert!(seen.contains("Iceberg roses") && seen.contains("Metric"));
        assert!(seen.contains("private note") && !seen.contains("Unrelated"));
        app.switch(&ctx, false, None);
        app.project = id;
        let seen = chat(&mut app, PLAN, "And roses?", "Yes.");
        assert!(seen.contains("Metric") && !seen.contains("Iceberg"));
        assert!(!seen.contains("private note"));
        app.switch(&ctx, false, None);
        assert_eq!(chat(&mut app, 1, "Alone", "Ok."), "private note");
        drop(app);
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn settings_stays_fixed_across_tabs() {
        let (tx, _rx) = mpsc::channel();
        let mut app = App::with_channels(
            std::env::temp_dir().join("emancipated-layout-fixture"),
            tx,
            mpsc::channel().1,
        );
        app.dialog = Some(Dialog::Settings);
        let id = Id::new(("dialog", std::mem::discriminant(&Dialog::Settings)));
        for (w, h) in [(810., 600.), (1170., 780.)] {
            for light in [false, true] {
                let ctx = Context::default();
                setup(&ctx);
                app.data.light = light;
                apply_theme(&ctx, light, app.pal().accent);
                let mut expected = None;
                for tab in [0, 1, 2, 3, 4, 5, 0] {
                    app.settings_tab = tab;
                    for frame in 0..4 {
                        let _ = ctx.run(
                            RawInput {
                                screen_rect: Some(rect(0., 0., w, h)),
                                ..Default::default()
                            },
                            |ctx| app.modal(ctx, Dialog::Settings),
                        );
                        let bounds = ctx.memory(|m| m.area_rect(id)).unwrap();
                        if expected.is_some() || frame == 3 {
                            assert_eq!(
                                bounds,
                                *expected.get_or_insert(bounds),
                                "tab {tab}, frame {frame}"
                            );
                            assert!(rect(0., 0., w, h).contains_rect(bounds));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn mode_keyboard_navigation() {
        let ctx = Context::default();
        setup(&ctx);
        let mut mode = 0;
        for key in [None, Some(Key::ArrowRight), Some(Key::ArrowLeft)] {
            let events = key
                .map(|key| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .into_iter()
                .collect();
            let _ = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        segments(
                            ui,
                            "conversation-mode",
                            rect(10., 10., 158., 38.),
                            &["Chat", "Agent"],
                            &mut mode,
                            true,
                            palette(false),
                        );
                        if key.is_none() {
                            ui.memory_mut(|m| {
                                m.request_focus(ui.id().with(("conversation-mode", 0usize)))
                            });
                        }
                    });
                },
            );
            assert_eq!(mode, usize::from(key == Some(Key::ArrowRight)));
        }
    }

    // Clicks through the windows by what their buttons say.
    #[test]
    fn edits_and_clears_what_it_learned() {
        fn frame(app: &mut App, ctx: &Context, events: Vec<egui::Event>) -> Vec<(String, Pos2)> {
            let input = egui::RawInput {
                screen_rect: Some(rect(0., 0., 1170., 2400.)),
                events,
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| {
                if let Some(d) = app.dialog {
                    app.modal(ctx, d);
                }
            });
            let words = out.shapes.iter().filter_map(|s| match &s.shape {
                Shape::Text(t) => {
                    let mid = t.pos + t.galley.size() / 2.;
                    Some((t.galley.text().to_string(), mid))
                }
                _ => None,
            });
            words.collect()
        }
        let dir = std::env::temp_dir().join(format!("emancipated-edit-{}", std::process::id()));
        let ctx = Context::default();
        style::setup(&ctx);
        let (tx, _requests) = mpsc::channel::<Job>();
        let mut app = App::with_channels(dir.clone(), tx, mpsc::channel().1);
        app.data.learned.note("Is vegetarian", false, 0);
        for task in ["Open Notepad", "Open Paint"] {
            let skill = emancipated::learned::Skill {
                task: task.into(),
                steps: vec![serde_json::json!({"do": "open", "target": "x"}); 2],
                ..Default::default()
            };
            app.data.learned.learn(skill, 900);
        }
        let click = |app: &mut App, label: &str| {
            // A new window takes a few frames to find its place.
            for _ in 0..5 {
                frame(app, &ctx, Vec::new());
            }
            let words = frame(app, &ctx, Vec::new());
            let at = words.iter().find(|w| w.0 == label);
            let pos = at.unwrap_or_else(|| panic!("no {label} in {words:?}")).1;
            for pressed in [true, false] {
                let press = egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                };
                frame(app, &ctx, vec![egui::Event::PointerMoved(pos), press]);
            }
        };
        app.dialog = Some(Dialog::Settings);
        click(&mut app, "Light");
        assert!(app.data.light && !app.data.follow_system);
        click(&mut app, "System");
        assert!(app.data.follow_system);
        click(&mut app, "Dark");
        assert!(!app.data.light && !app.data.follow_system);
        click(&mut app, "Help");
        assert_eq!(app.settings_tab, 5);
        click(&mut app, "General");
        click(&mut app, "Show Studio");
        assert!(app.data.hide_studio);
        click(&mut app, "Show Studio");
        assert!(!app.data.hide_studio);
        click(&mut app, "Memory and skills");
        assert!(app.dialog == Some(Dialog::Memory));
        // The newest skill is listed first.
        click(&mut app, "Edit steps");
        assert!(app.dialog == Some(Dialog::Skill(1)));
        click(&mut app, "Save");
        assert!(app.dialog == Some(Dialog::Memory));
        click(&mut app, "All models know this");
        assert!(app.data.learned.notes[0].local);
        click(&mut app, "Delete");
        assert!(app.data.learned.notes.is_empty() && app.data.learned.skills.len() == 2);
        click(&mut app, "Delete");
        assert_eq!(app.data.learned.skills[0].task, "Open Notepad");
        assert_eq!(app.data.learned.skills.len(), 1);
        click(&mut app, "‹ Settings");
        assert!(app.dialog == Some(Dialog::Settings));
        click(&mut app, "Memory and skills");
        click(&mut app, "Clear all my data");
        click(&mut app, "Cancel");
        assert_eq!(app.data.learned.skills.len(), 1);
        app.dialog = Some(Dialog::Memory);
        click(&mut app, "Clear all my data");
        click(&mut app, "Delete everything");
        assert!(app.data.learned.skills.is_empty() && app.dialog.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn remembers_across_chats_and_keeps_local_facts_from_plans() {
        let dir = std::env::temp_dir().join(format!("emancipated-mem-{}", std::process::id()));
        let ctx = Context::default();
        let (tx, requests) = mpsc::channel::<Job>();
        let (replies, rx) = mpsc::channel();
        let mut app = App::with_channels(dir.clone(), tx, rx);
        // Has no plan installed as far as this test goes, so nothing is asked online.
        let chat = |app: &mut App, model, ask: &str, learned: &str| {
            app.switch(&ctx, false, None);
            app.model = model;
            app.input = ask.into();
            app.submit(&ctx, false);
            let job = requests.recv().unwrap();
            app.chat_mut().title = "Named".into();
            let end = Reply::End {
                speed: 0.,
                limited: false,
                trimmed: false,
            };
            replies.send(Reply::Text("Fine.".into())).unwrap();
            replies.send(end).unwrap();
            app.tick(&ctx);
            if !learned.is_empty() {
                let d = requests.recv().unwrap().direct.unwrap();
                assert!(d.msgs[0].text.contains(ask));
                d.out.send(Err(Ok(learned.into()))).unwrap();
                while app.learning.is_some() {
                    app.tick(&ctx);
                }
            }
            job
        };
        chat(&mut app, 1, "I am vegetarian now", "ADD: Is vegetarian");
        app.data.nickname = "Captain".into();
        let job = chat(&mut app, 1, "Suggest dinner", "");
        assert!(job.memory.contains("Is vegetarian") && job.memory.contains("Captain"));
        assert_eq!(
            app.data.chats[0].noted, 1,
            "nothing personal, so nobody was asked"
        );
        let job = chat(&mut app, PLAN, "Suggest dinner", "");
        assert!(!job.memory.contains("vegetarian") && job.memory.contains("Captain"));
        app.data.learned.notes[0].local = false;
        let job = chat(&mut app, PLAN, "Suggest dinner", "");
        assert!(job.memory.contains("Is vegetarian"), "the user shared it");
        let job = chat(&mut app, 1, "I eat fish again", "DROP: 1\nADD: Eats fish");
        assert!(job.memory.contains("vegetarian"));
        assert_eq!(app.data.learned.facts(true, 0), ["Eats fish"]);
        app.erase(&ctx);
        let old = &app.data;
        assert!(old.chats.is_empty() && old.learned.notes.is_empty() && old.nickname.is_empty());
        app.switch(&ctx, true, None);
        assert!(app.known(false).is_empty(), "incognito");
        assert_eq!(greeting(true, "", 0), "Hey. What's on your mind?");
        assert!(greeting(false, "Sam", 1).contains("again, Sam"));
        drop(app);
        let _ = fs::remove_dir_all(dir);
    }
    #[test]
    fn agent_mode_only_takes_models_that_can_act() {
        let dir = std::env::temp_dir().join(format!("emancipated-acts-{}", std::process::id()));
        let ctx = Context::default();
        let (tx, requests) = mpsc::channel();
        let mut app = App::with_channels(dir.clone(), tx, mpsc::channel().1);
        let small = MODELS.iter().position(|m| m.name == "Phi-4 Mini").unwrap();
        app.catalog.ready = [false; MODELS.len()];
        app.clouds = [false; 2];
        app.model = small;
        app.set_agent(true);
        assert!(!app.agent && app.notice.contains("cannot"));
        app.catalog.ready[1] = true;
        app.set_agent(true);
        assert!(app.agent && app.model == 1);
        app.model = small;
        app.input = "Make a folder".into();
        app.submit(&ctx, false);
        assert_eq!(requests.recv().unwrap().turns[0].model, 1);
        drop(app);
        let _ = fs::remove_dir_all(dir);
    }
    #[test]
    fn plans_never_see_incognito_or_memory() {
        let dir = std::env::temp_dir().join(format!("emancipated-plan-{}", std::process::id()));
        let ctx = Context::default();
        let (tx, requests) = mpsc::channel();
        let (responses, rx) = mpsc::channel();
        let mut app = App::with_channels(dir.clone(), tx, rx);
        app.data.memory = "a private note".into();
        app.model = PLAN + 1;
        app.input = "How do tides work?".into();
        app.submit(&ctx, false);
        let job = requests.recv().unwrap();
        assert!(job.memory.is_empty() && job.cloud == Some(1));
        for e in [
            Reply::Text("The Moon pulls.".into()),
            Reply::End {
                speed: 0.,
                limited: false,
                trimmed: false,
            },
        ] {
            responses.send(e).unwrap();
        }
        // No real request for a name in a test.
        app.naming = Some((mpsc::channel().1, String::new()));
        app.tick(&ctx);
        let (name, rx) = mpsc::channel();
        app.naming = Some((rx, "How do tides work?".into()));
        name.send("Ocean Tides".into()).unwrap();
        app.take_name();
        assert_eq!(app.data.chats[0].title, "Ocean Tides");
        app.switch(&ctx, true, None);
        assert!(plan(app.model).is_none(), "incognito is local");
        app.model = PLAN;
        app.input = "secret".into();
        app.submit(&ctx, false);
        assert!(!app.busy && requests.try_recv().is_err());
        app.switch(&ctx, false, Some(0));
        assert_eq!(app.model, PLAN + 1, "saved with the chat");
        app.data.chats[0].turns[0].model = MODELS.len() + 1;
        let custom = |name: &str| CustomModel {
            name: name.into(),
            file: format!("{name}.gguf"),
            bytes: 1,
            detail: String::new(),
            template: Template::ALL[0].0,
        };
        app.data.custom = vec![custom("one"), custom("two")];
        app.remove_model(MODELS.len());
        assert_eq!(app.model_name(app.data.chats[0].turns[0].model), "two");
        app.delete_chat(&ctx, 0);
        assert!(app.data.chats.is_empty() && app.active.is_none());
        drop(app);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn agent_asks_and_remembers_for_the_session() {
        let dir = std::env::temp_dir().join(format!("emancipated-agent-{}", std::process::id()));
        let ctx = Context::default();
        let (tx, requests) = mpsc::channel();
        let (responses, rx) = mpsc::channel();
        let mut app = App::with_channels(dir.clone(), tx, rx);
        let send = |app: &mut App, text: &str| {
            app.input = text.into();
            app.submit(&ctx, false);
            requests.recv().unwrap()
        };
        assert!(send(&mut app, "plain").tools.is_none(), "chat has no tools");
        let end = || Reply::End {
            speed: 1.,
            limited: false,
            trimmed: false,
        };
        responses.send(end()).unwrap();
        app.tick(&ctx);
        app.set_agent(true);
        let tools = send(&mut app, "do it").tools.unwrap();
        assert!(!tools.auto, "confirm is the default");
        for e in [
            Reply::Text("<tool_call>…".into()),
            Reply::Step(Step {
                tool: "run".into(),
                ..Default::default()
            }),
            Reply::Ask,
        ] {
            responses.send(e).unwrap();
        }
        app.tick(&ctx);
        assert!(app.asking);
        app.decide(Approval::Always);
        assert_eq!(tools.approvals.recv().unwrap(), Approval::Always);
        for e in [
            Reply::Result("ok".into()),
            Reply::Text("done".into()),
            Reply::Cwd(dir.clone()),
            end(),
        ] {
            responses.send(e).unwrap();
        }
        app.tick(&ctx);
        let t = app.chat().unwrap().turns.last().unwrap();
        assert_eq!(
            (t.steps[0].result.as_str(), t.answer.as_str()),
            ("ok", "done")
        );
        let tools = send(&mut app, "again").tools.unwrap();
        assert!(tools.auto && tools.cwd == dir);
        responses.send(end()).unwrap();
        app.tick(&ctx);
        app.switch(&ctx, false, Some(0));
        assert!(app.agent_mode(), "mode is saved with the chat");
        let tools = send(&mut app, "later").tools.unwrap();
        assert!(!tools.auto, "always ends when the chat is reopened");
        drop(app);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn incognito_isolated_between_regular_chats() {
        let dir = std::env::temp_dir().join(format!("emancipated-private-{}", std::process::id()));
        let ctx = Context::default();
        let (tx, requests) = mpsc::channel();
        let (responses, rx) = mpsc::channel();
        let mut app = App::with_channels(dir.clone(), tx, rx);
        app.data.memory = "regular preference".into();
        // Naming a chat is a request of its own, which this test does not count.
        app.naming = Some((mpsc::channel().1, String::new()));
        let reply = |app: &mut App, value: &str| {
            responses.send(Reply::Text(value.into())).unwrap();
            responses
                .send(Reply::End {
                    speed: 44.,
                    limited: false,
                    trimmed: false,
                })
                .unwrap();
            app.tick(&ctx);
            assert!(!app.busy);
        };
        app.input = "first".into();
        app.submit(&ctx, false);
        assert_eq!(requests.recv().unwrap().memory, "regular preference");
        reply(&mut app, "normal");
        let snapshot = fs::read(dir.join("library.vault")).unwrap();
        app.switch(&ctx, true, None);
        app.input = "private prompt".into();
        app.submit(&ctx, false);
        let job = requests.recv().unwrap();
        assert!(job.memory.is_empty());
        assert_eq!(job.turns.len(), 1);
        reply(&mut app, "private response");
        app.input = "private follow-up".into();
        app.submit(&ctx, false);
        assert_eq!(requests.recv().unwrap().turns.len(), 2);
        reply(&mut app, "temporary");
        app.input = "private draft".into();
        app.switch(&ctx, false, None);
        assert!(app.input.is_empty());
        assert_eq!(snapshot, fs::read(dir.join("library.vault")).unwrap());
        app.switch(&ctx, false, Some(0));
        app.input = "follow-up".into();
        app.submit(&ctx, false);
        let regular = requests.recv().unwrap();
        assert_eq!(regular.turns.len(), 2);
        assert_eq!(regular.turns[0].answer, "normal");
        reply(&mut app, "saved");
        drop(app);
        let (_, library) = Vault::open(&dir).unwrap();
        assert!(!serde_json::to_string(&library).unwrap().contains("private"));
        assert_eq!(library.chats[0].turns[1].answer, "saved");
        fs::remove_file(dir.join("library.vault")).unwrap();
        fs::remove_file(dir.join("instance.lock")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
