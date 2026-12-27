#![windows_subsystem = "windows"]
mod engine;
mod style;
mod vault;
use eframe::egui::{self, *};
use engine::{Event as Reply, Job, MODELS, Turn};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};
use style::*;
use vault::{Chat, Library, Vault};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};
use zeroize::Zeroize;

const EFFORT: [&str; 3] = ["Quick", "Balanced", "Deep"];
#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    Memory,
    Delete,
    Rename,
    About,
}
struct App {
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
    capture_excluded: bool,
    dialog: Option<Dialog>,
    edit: String,
    model: usize,
    effort: usize,
}
impl App {
    fn new(ctx: &Context, root: PathBuf, dir: PathBuf) -> Self {
        setup(ctx);
        let (tx, rx) = engine::worker(root, ctx.clone());
        Self::with_channels(dir, tx, rx)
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
        Self {
            vault,
            active: None,
            private: limited.then(Chat::default),
            model: data.model.min(2),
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
            capture_excluded: false,
            dialog: None,
            edit: String::new(),
        }
    }
    fn chat(&self) -> Option<&Chat> {
        self.private
            .as_ref()
            .or_else(|| self.active.and_then(|i| self.data.chats.get(i)))
    }
    fn chat_mut(&mut self) -> &mut Chat {
        if let Some(c) = &mut self.private {
            return c;
        }
        &mut self.data.chats[self.active.unwrap()]
    }
    fn save(&mut self) {
        if self.private.is_some() {
            return;
        }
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
        if self.busy {
            return;
        }
        if let Some(mut c) = self.private.take() {
            for t in &mut c.turns {
                t.user.zeroize();
                t.answer.zeroize();
            }
            self.model = self.data.model.min(2);
            self.effort = self.data.effort.min(2);
        }
        self.reset_input(ctx);
        self.private = private.then(Chat::default);
        self.active = index;
        self.notice.clear();
        self.filter.clear();
        self.generation += 1;
        if let Some(t) = self.chat().and_then(|c| c.turns.last()) {
            (self.model, self.effort) = (t.model.min(2), t.effort.min(2));
        }
    }
    fn submit(&mut self, ctx: &Context, retry: bool) {
        if self.busy {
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
        self.reset_input(ctx);
        self.notice.clear();
        if self.private.is_none() {
            let c = match self.active {
                Some(i) => self.data.chats.remove(i),
                None => Chat {
                    title: q
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(60)
                        .collect(),
                    ..Default::default()
                },
            };
            self.data.chats.insert(0, c);
            self.active = Some(0);
        }
        let t = Turn {
            user: q,
            model: self.model,
            effort: self.effort,
            ..Default::default()
        };
        self.chat_mut().turns.push(t);
        self.save();
        self.stop = Default::default();
        let turns = &self.chat().unwrap().turns;
        let job = Job {
            turns: turns[turns.len().saturating_sub(25)..].to_vec(),
            memory: if self.private.is_some() {
                String::new()
            } else {
                self.data.memory.clone()
            },
            stop: self.stop.clone(),
        };
        self.busy = self.tx.send(job).is_ok();
        self.status = "Starting…".into();
        if !self.busy {
            self.notice = "Worker unavailable. Restart the app.".into();
        }
    }
    fn tick(&mut self) {
        while self.busy {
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
                    if self.stop.load(Ordering::Relaxed) {
                        self.notice = "Stopped.".into();
                    }
                    self.save();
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
    }
    fn sidebar(&mut self, ui: &mut Ui, r: Rect) {
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        let x = r.left() + 16.;
        let y = r.top();
        let w = r.width() - 32.;
        p.rect_filled(r, 0, SIDE);
        logo(&p, pos2(x + 18., y + 34.), 26., MINT);
        p.text(
            pos2(x + 42., y + 33.),
            Align2::LEFT_CENTER,
            "Emancipated",
            title(20.),
            TEXT,
        );
        let private = self.private.is_some();
        let accent = if private { LILAC } else { MINT };
        if pill(
            ui,
            "new",
            rect(x, y + 78., w, 40.),
            if private {
                "+   New incognito chat"
            } else {
                "+   New chat"
            },
            true,
            accent,
        )
        .on_hover_text("Ctrl+N")
        .clicked()
        {
            self.switch(&ctx, private, None);
        }
        let lock_y = r.bottom() - 76.;
        p.hline(x..=x + w, lock_y, Stroke::new(1.0_f32, LINE));
        let local = mouse(ui, "privacy", rect(x, lock_y + 8., w, 60.));
        let c = pos2(x + 15., lock_y + 37.);
        p.circle_filled(c, 10., Color32::from_rgb(26, 59, 51));
        p.circle_filled(c, 4., MINT);
        p.text(
            c + vec2(22., -10.),
            Align2::LEFT_CENTER,
            "On this device",
            title(14.),
            TEXT,
        );
        p.text(
            c + vec2(22., 10.),
            Align2::LEFT_CENTER,
            "Offline   ·   3 local models",
            FontId::proportional(13.),
            DIM,
        );
        if local
            .on_hover_text("Local storage and model details")
            .clicked()
        {
            self.dialog = Some(Dialog::About);
        }
        if private {
            let mut pane = box_ui(ui, "private-info", rect(x + 6., y + 147., w - 12., 200.));
            pane.label(text("INCOGNITO", 12., LILAC));
            pane.add_space(8.);
            pane.label(text(
                "No history or memory. Clipboard copying is off.",
                15.,
                TEXT,
            ));
            pane.add_space(5.);
            pane.label(text("Starting a new chat, leaving this mode or closing the app discards this conversation.",14.,DIM));
            return;
        }
        let mem = rect(x, y + 131., w, 39.);
        let resp = mouse(ui, "memory", mem);
        if resp.hovered() {
            p.rect_filled(mem, 8, PANEL);
        }
        let c = mem.left_center() + vec2(18., 0.);
        for a in [-4., 4.] {
            p.circle_stroke(c + vec2(a, 0.), 5.5, Stroke::new(1.6_f32, DIM));
        }
        p.text(
            c + vec2(21., 0.),
            Align2::LEFT_CENTER,
            "Memory",
            title(15.),
            TEXT,
        );
        p.text(
            mem.right_center() - vec2(10., 0.),
            Align2::RIGHT_CENTER,
            if self.data.memory.is_empty() {
                "Empty"
            } else {
                "On"
            },
            FontId::proportional(13.),
            if self.data.memory.is_empty() {
                DIM
            } else {
                MINT
            },
        );
        if resp.clicked() {
            self.edit = self.data.memory.clone();
            self.dialog = Some(Dialog::Memory);
        }
        p.hline(x..=x + w, y + 185., Stroke::new(1.0_f32, LINE));
        p.text(
            pos2(x + 6., y + 210.),
            Align2::LEFT_CENTER,
            "CHATS",
            title(12.),
            DIM,
        );
        let search = rect(x, y + 231., w, 34.);
        p.rect_filled(search, 8, BG);
        let sc = search.left_center() + vec2(15., -1.);
        p.circle_stroke(sc, 5., Stroke::new(1.4_f32, DIM));
        p.line_segment(
            [sc + vec2(4., 4.), sc + vec2(8., 8.)],
            Stroke::new(1.4_f32, DIM),
        );
        let mut edit = box_ui(ui, "search", rect(x + 31., y + 237., w - 38., 24.));
        edit.add(
            TextEdit::singleline(&mut self.filter)
                .frame(false)
                .hint_text(text("Search chats", 14., DIM))
                .font(FontId::proportional(14.)),
        );
        let mut pane = box_ui(ui, "list", rect(x, y + 279., w, lock_y - y - 285.));
        let mut choose = None;
        let query = self.filter.to_lowercase();
        ScrollArea::vertical().show(&mut pane, |ui| {
            let mut found = false;
            for (i, chat) in self.data.chats.iter().enumerate() {
                if !query.is_empty()
                    && !chat.title.to_lowercase().contains(&query)
                    && !chat.turns.iter().any(|t| {
                        t.user.to_lowercase().contains(&query)
                            || t.answer.to_lowercase().contains(&query)
                    })
                {
                    continue;
                }
                found = true;
                let (row, resp) = ui.allocate_exact_size(vec2(w - 5., 36.), Sense::click());
                if resp.hovered() || self.active == Some(i) {
                    ui.painter().rect_filled(row, 7, PANEL);
                }
                ui.painter()
                    .with_clip_rect(ui.clip_rect().intersect(row))
                    .text(
                        row.left_center() + vec2(9., 0.),
                        Align2::LEFT_CENTER,
                        &chat.title,
                        FontId::proportional(14.5),
                        if self.active == Some(i) { MINT } else { TEXT },
                    );
                if resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(&chat.title)
                    .clicked()
                {
                    choose = Some(i);
                }
            }
            if !found {
                ui.add_space(8.);
                ui.label(text(
                    if query.is_empty() {
                        "Your chats will appear here."
                    } else {
                        "No matches."
                    },
                    14.,
                    DIM,
                ));
            }
        });
        if let Some(i) = choose {
            self.switch(&ctx, false, Some(i));
        }
    }
    fn bar(&mut self, ui: &mut Ui, r: Rect) {
        let private = self.private.is_some();
        let p = ui.painter().clone();
        let mut top = box_ui(ui, "top", r.shrink2(vec2(24., 0.)));
        top.horizontal_centered(|ui| {
            ui.spacing_mut().interact_size.y = 36.;
            ui.add_enabled_ui(!self.busy, |ui| {
                ComboBox::from_id_salt("model")
                    .width(163.)
                    .selected_text(text(MODELS[self.model], 16., TEXT))
                    .show_ui(ui, |ui| {
                        for (i, m) in MODELS.iter().enumerate() {
                            let hint = ["Fast reasoning", "General purpose", "Microsoft"][i];
                            ui.selectable_value(&mut self.model, i, format!("{m}    ·    {hint}"));
                        }
                    });
            });
            if self.active.is_some() && !private && !self.busy {
                if ui.small_button("Rename").clicked() {
                    self.edit = self.chat().unwrap().title.clone();
                    self.dialog = Some(Dialog::Rename);
                }
                if ui.small_button("Delete").clicked() {
                    self.dialog = Some(Dialog::Delete);
                }
            }
        });
        let toggle = rect(r.right() - 161., r.top() + 15., 137., 36.);
        let resp = mouse(ui, "incognito", toggle);
        p.rect_filled(
            toggle,
            18,
            if private {
                Color32::from_rgb(58, 48, 77)
            } else if resp.hovered() {
                LINE
            } else {
                PANEL
            },
        );
        let c = toggle.left_center() + vec2(21., 0.);
        let color = if private { LILAC } else { DIM };
        for a in [-5., 5.] {
            p.circle_stroke(c + vec2(a, 1.), 3.8, Stroke::new(1.5_f32, color));
        }
        p.line_segment(
            [c + vec2(-1.5, 0.), c + vec2(1.5, 0.)],
            Stroke::new(1.5_f32, color),
        );
        p.line_segment(
            [c + vec2(-9., -6.), c + vec2(9., -6.)],
            Stroke::new(1.6_f32, color),
        );
        p.text(
            c + vec2(18., -1.),
            Align2::LEFT_CENTER,
            if private {
                "Exit incognito"
            } else {
                "Incognito"
            },
            title(14.),
            color,
        );
        if resp
            .on_hover_text(if self.busy {
                "Stop generation first"
            } else if private {
                "Discard this conversation"
            } else {
                "Start a private conversation"
            })
            .clicked()
            && self.vault.is_some()
        {
            self.switch(ui.ctx(), !private, None);
        }
        p.hline(r.x_range(), r.bottom(), Stroke::new(1.0_f32, LINE));
    }
    fn composer(&mut self, ui: &mut Ui, r: Rect, accent: Color32) {
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        let id = Id::new("draft");
        let focused = ctx.memory(|m| m.has_focus(id));
        let enter = self.dialog.is_none()
            && focused
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        p.rect_filled(r, 19, PANEL);
        p.rect_stroke(
            r,
            19,
            Stroke::new(
                1.0_f32,
                if focused {
                    accent.gamma_multiply(0.54)
                } else {
                    LINE
                },
            ),
            StrokeKind::Inside,
        );
        let mut area = box_ui(
            ui,
            "input",
            rect(
                r.left() + 20.,
                r.top() + 15.,
                r.width() - 40.,
                r.height() - 78.,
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
                        .font(FontId::proportional(17.))
                        .hint_text(text("Ask anything…", 17., DIM))
                        .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)),
                );
                if self.focus {
                    resp.request_focus();
                    self.focus = false;
                }
            });
        let y = r.bottom() - 32.;
        p.text(
            pos2(r.left() + 20., y),
            Align2::LEFT_CENTER,
            "Effort",
            title(14.),
            DIM,
        );
        let line = rect(r.left() + 74., y - 14., 111., 28.);
        let resp = ui
            .interact(line, ui.id().with("effort"), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::PointingHand);
        if let Some(pos) = resp.interact_pointer_pos()
            && (resp.dragged() || resp.clicked())
        {
            self.effort = (((pos.x - line.left() - 6.) / 49.5).round() as usize).min(2);
        }
        resp.on_hover_text(match self.model {
            0 => "Qwen Thinking   ·   128 / 512 / 1,536 reasoning tokens",
            1 => "Qwen3   ·   Direct answer / 384 / 1,536 reasoning tokens",
            _ => "Phi   ·   1,024 / 2,048 / 3,072 answer tokens",
        });
        let x = line.left() + 6.;
        p.line_segment([pos2(x, y), pos2(x + 99., y)], Stroke::new(3.0_f32, LINE));
        p.line_segment(
            [pos2(x, y), pos2(x + 49.5 * self.effort as f32, y)],
            Stroke::new(3.0_f32, accent),
        );
        for i in 0..3 {
            p.circle_filled(
                pos2(x + i as f32 * 49.5, y),
                if i == self.effort { 6.5 } else { 3.5 },
                if i <= self.effort { accent } else { DIM },
            );
        }
        p.text(
            pos2(line.right() + 10., y),
            Align2::LEFT_CENTER,
            EFFORT[self.effort],
            title(14.),
            accent,
        );
        if r.width() > 515. {
            p.text(
                pos2(r.right() - 72., y),
                Align2::RIGHT_CENTER,
                "Shift + Enter for a new line",
                FontId::proportional(13.),
                DIM,
            );
        }
        let c = pos2(r.right() - 34., y);
        let send = mouse(ui, "send", Rect::from_center_size(c, Vec2::splat(41.))).on_hover_text(
            if self.busy {
                "Stop   ·   Esc"
            } else {
                "Send   ·   Enter"
            },
        );
        let enabled = self.busy || !self.input.trim().is_empty();
        p.circle_filled(c, 19., if enabled { accent } else { LINE });
        if self.busy {
            p.rect_filled(Rect::from_center_size(c, Vec2::splat(13.)), 3, SIDE);
            if send.clicked() || ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.stop.store(true, Ordering::Relaxed);
            }
        } else {
            let pen = Stroke::new(2.0_f32, if enabled { SIDE } else { DIM });
            for a in [vec2(0., 8.), vec2(7., -1.), vec2(-7., -1.)] {
                p.line_segment([c - vec2(0., 8.), c + a], pen);
            }
            if send.clicked() || enter {
                self.submit(&ctx, false);
            }
        }
    }
    fn transcript(&mut self, ui: &mut Ui, r: Rect, accent: Color32) {
        let mut pane = box_ui(ui, "conversation", r);
        let mut retry = false;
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
                                .inner_margin(Margin::symmetric(16, 11))
                                .corner_radius(16)
                                .fill(Color32::from_rgb(42, 51, 56))
                                .show(ui, |ui| {
                                    ui.set_max_width(r.width() * 0.78);
                                    ui.add(
                                        Label::new(text(&t.user, 16., TEXT))
                                            .wrap()
                                            .selectable(true),
                                    );
                                });
                        });
                        ui.add_space(12.);
                        let last = i + 1 == chat.turns.len();
                        ui.horizontal(|ui| {
                            let (mark, _) = ui.allocate_exact_size(vec2(22., 24.), Sense::hover());
                            logo(ui.painter(), mark.center(), 19., accent);
                            ui.label(text(MODELS[t.model.min(2)], 15., TEXT).font(title(15.)));
                            ui.label(text(EFFORT[t.effort.min(2)], 13., DIM));
                            if last && self.busy {
                                ui.add(Spinner::new().size(14.).color(accent));
                                if t.answer.is_empty() {
                                    ui.label(text(&self.status, 13., DIM));
                                }
                            } else if t.speed > 0. {
                                ui.label(text(format!("{:.0} tok/s", t.speed), 13., DIM));
                            }
                        });
                        if !t.answer.is_empty() {
                            message(ui, &t.answer);
                        }
                        if t.trimmed {
                            ui.label(text(
                                "Earlier turns omitted to fit local context.",
                                13.,
                                DIM,
                            ));
                        }
                        if t.limited {
                            ui.label(text("Response limit reached. Ask to continue.", 13., DIM));
                        }
                        if !(self.busy && last) {
                            ui.horizontal(|ui| {
                                if self.private.is_none()
                                    && !t.answer.is_empty()
                                    && ui.small_button("Copy").clicked()
                                {
                                    ui.ctx().copy_text(t.answer.clone());
                                }
                                if last
                                    && self.input.is_empty()
                                    && ui.small_button("Retry").clicked()
                                {
                                    retry = true;
                                }
                                if t.answer.is_empty() {
                                    ui.label(text("No reply saved.", 13., DIM));
                                }
                            });
                        }
                        ui.add_space(26.);
                        seen += 1;
                    });
                }
            });
        if retry && seen > 0 {
            self.submit(ui.ctx(), true);
        }
    }
    fn center(&mut self, ui: &mut Ui, r: Rect) {
        let private = self.private.is_some();
        let accent = if private { LILAC } else { MINT };
        self.bar(ui, rect(r.left(), r.top(), r.width(), 66.));
        let p = ui.painter().clone();
        let home = self.chat().is_none_or(|c| c.turns.is_empty());
        let w = (r.width() - 70.).min(756.);
        let x = r.center().x;
        let left = x - w / 2.;
        let h = if self.input.len() > 125 || self.input.lines().count() > 2 {
            181.
        } else {
            133.
        };
        let y = if home {
            (r.top() + r.height() * 0.48).min(r.bottom() - h - 115.)
        } else {
            r.bottom() - h - 49.
        };
        if home {
            let center = pos2(x, y - 139.);
            for i in (1..=14).rev() {
                p.circle_filled(
                    center,
                    30. + (i as f32) * 3.,
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 2),
                );
            }
            logo(&p, center, 49., accent);
            p.text(
                pos2(x, y - 78.),
                Align2::CENTER_CENTER,
                if private {
                    "Incognito chat"
                } else {
                    "What’s on your mind?"
                },
                title(34.),
                TEXT,
            );
            p.text(
                pos2(x, y - 37.),
                Align2::CENTER_CENTER,
                if private {
                    "Temporary chat   ·   No memory or history"
                } else {
                    "Private by default. Powered by your PC."
                },
                FontId::proportional(16.),
                DIM,
            );
            let suggestions = [
                (
                    "Explain a topic",
                    "Explain this topic with a simple example: ",
                ),
                (
                    "Review code",
                    "Review this code for clarity, correctness and maintainability:\n",
                ),
                ("Plan a project", "Help me make a step-by-step plan for "),
            ];
            for (i, (label, prompt)) in suggestions.iter().enumerate() {
                let sw = 145.;
                let row = rect(
                    x + (i as f32 - 1.) * (sw + 10.) - sw / 2.,
                    y + h + 22.,
                    sw,
                    36.,
                );
                let resp = mouse(ui, label, row);
                if resp.hovered() {
                    p.rect_filled(row, 18, PANEL);
                }
                p.rect_stroke(row, 18, Stroke::new(1.0_f32, LINE), StrokeKind::Inside);
                p.text(
                    row.center(),
                    Align2::CENTER_CENTER,
                    *label,
                    FontId::proportional(14.),
                    if resp.hovered() { accent } else { DIM },
                );
                if resp.clicked() && self.input.is_empty() {
                    self.input = prompt.to_string();
                    self.focus = true;
                }
            }
        } else {
            self.transcript(ui, rect(left, r.top() + 68., w, y - r.top() - 81.), accent);
        }
        self.composer(ui, rect(left, y, w, h), accent);
        let (footer, color) = if self.vault.is_none() {
            (
                "Storage locked or unavailable. Incognito only. Close other windows and reopen.",
                WARN,
            )
        } else if self.unsaved {
            (
                "Could not save changes. Check disk space and folder access.",
                WARN,
            )
        } else if !self.notice.is_empty() {
            (self.notice.as_str(), WARN)
        } else if private {
            ("Nothing is added to your chat library.", LILAC)
        } else {
            (
                "Local models can make mistakes. Check important answers.",
                DIM,
            )
        };
        let mut msg = box_ui(ui, "footer", rect(left, r.bottom() - 37., w, 37.));
        msg.vertical_centered(|ui| ui.label(text(footer, 13., color)));
    }
    fn modal(&mut self, ctx: &Context, d: Dialog) {
        let popup=Modal::new(Id::new("dialog")).frame(Frame::new().fill(PANEL).corner_radius(16).inner_margin(24)).show(ctx,|ui|{
            ui.set_width(440.);
            let (name,action)=match d {Dialog::Memory=>("Memory","Save"),Dialog::Delete=>("Delete this chat?","Delete"),Dialog::Rename=>("Rename chat","Save"),Dialog::About=>("On this device","Done")};
            ui.label(RichText::new(name).font(title(22.)));
            ui.add_space(8.);
            match d {
                Dialog::Memory=>{
                    ui.label(text("Only notes you add here are included in regular chats. Incognito ignores them. Clear and save to forget.",15.,DIM));
                    ui.add_space(5.);
                    ScrollArea::vertical().max_height(205.).show(ui,|ui|{
                        ui.add(TextEdit::multiline(&mut self.edit).desired_rows(7).desired_width(f32::INFINITY).char_limit(1200).hint_text("Preferences, background, or goals…"));
                    });
                    ui.horizontal(|ui|{if ui.small_button("Clear").clicked(){self.edit.clear();} ui.label(text(format!("{} / 1200",self.edit.chars().count()),13.,DIM));});
                }
                Dialog::Rename=>{ui.add(TextEdit::singleline(&mut self.edit).desired_width(f32::INFINITY).char_limit(90));}
                Dialog::Delete=>{ui.label("This removes the conversation from your encrypted library. This action cannot be undone.");}
                Dialog::About=>{
                    ui.label(text("LOCAL INFERENCE",12.,MINT));
                    ui.label("Qwen3 8B   ·   Direct answers or reasoning\nQwen3 4B   ·   Thinking edition\nPhi-4 Mini   ·   Fast instruction following");
                    ui.add_space(8.);
                    ui.label(text("PRIVACY",12.,MINT));
                    ui.label("Models run in this process. No server, remote inference, telemetry or tool execution. Regular chats and memory are encrypted for your Windows account in %LOCALAPPDATA%\\Emancipated.");
                    ui.label(text("Other programs running as you may access saved data. Incognito skips the library. Windows paging, screen capture and crash dumps are outside the app’s control.",14.,DIM));
                    ui.add_space(8.);
                    ui.label(text("8,192 tokens per request. Older exchanges are omitted when necessary. The model unloads after 3 minutes idle.",14.,DIM));
                }
            }
            ui.add_space(12.);
            ui.horizontal(|ui|{
                if ui.add(Button::new(text(action,15.,SIDE)).fill(if d==Dialog::Delete{WARN}else{MINT}).corner_radius(8).min_size(vec2(80.,34.))).clicked(){
                    match d {
                        Dialog::Memory=>{self.data.memory=self.edit.trim().into();self.save();}
                        Dialog::Rename=>{
                            if self.edit.trim().is_empty(){return;}
                            let title=self.edit.trim().to_string();self.chat_mut().title=title;self.save();
                        }
                        Dialog::Delete=>{self.data.chats.remove(self.active.unwrap());self.switch(ctx,false,None);self.save();}
                        Dialog::About=>()
                    }
                    self.dialog=None;
                }
                if d!=Dialog::About && ui.button("Cancel").clicked(){self.dialog=None;}
            });
        });
        if popup.should_close() {
            self.dialog = None;
        }
        if self.dialog.is_none() {
            self.edit.clear();
            self.focus = true;
        }
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.tick();
        let private = self.private.is_some();
        if private {
            ctx.input_mut(|i| {
                i.events
                    .retain(|event| !matches!(event, egui::Event::Copy | egui::Event::Cut))
            });
        }
        if self.dialog.is_none() && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::N)) {
            self.switch(ctx, private, None);
        }
        CentralPanel::default()
            .frame(Frame::new().fill(BG))
            .show(ctx, |ui| {
                let r = ui.max_rect();
                let width = if r.width() < 960. { 210. } else { 246. };
                let sidebar = rect(r.left(), r.top(), width, r.height());
                self.sidebar(ui, sidebar);
                self.center(
                    ui,
                    rect(sidebar.right(), r.top(), r.width() - width, r.height()),
                );
            });
        if let Some(d) = self.dialog {
            self.modal(ctx, d);
        }
        // Keep capture exclusion active through the frame that drops the private chat.
        let exclude = private || self.private.is_some();
        if exclude {
            ctx.output_mut(|o| o.commands.clear());
        }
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
    let icon = IconData {
        rgba: include_bytes!(concat!(env!("OUT_DIR"), "/icon.rgba")).to_vec(),
        width: 64,
        height: 64,
    };
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1170., 780.])
            .with_min_inner_size([810., 600.])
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
    fn incognito_isolated_between_regular_chats() {
        let dir = std::env::temp_dir().join(format!("emancipated-private-{}", std::process::id()));
        let ctx = Context::default();
        let (tx, requests) = mpsc::channel();
        let (responses, rx) = mpsc::channel();
        let mut app = App::with_channels(dir.clone(), tx, rx);
        app.data.memory = "regular preference".into();
        let reply = |app: &mut App, value: &str| {
            responses.send(Reply::Text(value.into())).unwrap();
            responses
                .send(Reply::End {
                    speed: 44.,
                    limited: false,
                    trimmed: false,
                })
                .unwrap();
            app.tick();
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
