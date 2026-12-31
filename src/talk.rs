//! Local, text-only voice conversation. No tools, desktop observations, cloud or speech playback.
use super::*;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Talk {
    history: Vec<engine::Msg>,
    active: Option<Pending>,
}
struct Pending {
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<String, Result<String, String>>>,
    question: String,
    answer: String,
    last: Option<Instant>,
    dirty: bool,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.question.zeroize();
        self.answer.zeroize();
    }
}
impl Talk {
    pub(super) fn cancel(&mut self) {
        self.active = None;
    }
}
impl Drop for Talk {
    fn drop(&mut self) {
        for m in &mut self.history {
            m.text.zeroize();
        }
    }
}
impl App {
    pub(super) fn voice_model(&self) -> Option<usize> {
        if let Some(file) = &self.data.voice_chat_file {
            return (0..self.model_count())
                .find(|&i| self.model_ready(i) && self.spec(i).file == *file);
        }
        if let Some(i) = self.data.brain.checked_sub(LOCAL)
            && i < self.model_count()
            && self.model_ready(i)
        {
            return Some(i);
        }
        // Legacy profiles may have only a desktop provider. Never substitute for
        // a specifically selected, missing voice model or auto-select custom files.
        MODELS
            .iter()
            .enumerate()
            .filter(|(i, m)| self.model_ready(*i) && !m.acts && m.budget[0] == 0)
            .min_by_key(|(_, m)| m.bytes)
            .map(|(i, _)| i)
    }

    pub(super) fn pin_voice_model(&mut self) {
        if self.data.free_voice
            && self.data.voice_chat_file.is_none()
            && let Some(i) = self.voice_model()
        {
            self.data.voice_chat_file = Some(self.spec(i).file);
            self.store();
        }
    }

    pub(super) fn chat_blocker(&self) -> Option<&'static str> {
        if self.voice_model().is_none() {
            Some(
                "Mic off. Choose an installed local answer model. Install one in Models if needed.",
            )
        } else if !self.root.join("runtime/whisper/whisper-cli.exe").is_file() {
            Some("Mic off. The local Whisper runtime is missing. Repair the app installation.")
        } else if !self.catalog.recognition_ready() {
            Some("Mic off. Set up calls from regular chat to install speech recognition.")
        } else {
            None
        }
    }

    pub(super) fn start_chat_microphone(&mut self, ctx: &Context) {
        if !self.data.free_voice
            || self.private.is_some()
            || self.mic.is_some()
            || !self
                .free
                .as_ref()
                .is_some_and(|f| f.talk.is_some() && !f.busy)
        {
            return;
        }
        if let Some(reason) = self.chat_blocker() {
            self.notice = reason.into();
            return;
        }
        self.notice.clear();
        self.mic = Some(self.speech(ctx, Mode::Conversation));
    }
    pub(super) fn hands_free_setting(&mut self, ui: &mut Ui, c: Palette) {
        let current = self.voice_model();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 36.;
            ui.label("Local answer model");
            ComboBox::from_id_salt("handsfree-local")
                .selected_text(current.map_or("Choose model".to_string(), |i| {
                    self.model_name(i).to_string()
                }))
                .show_ui(ui, |ui| {
                    for i in 0..self.model_count() {
                        if self.model_ready(i)
                            && ui
                                .selectable_label(
                                    current == Some(i),
                                    self.model_name(i).to_string(),
                                )
                                .clicked()
                        {
                            self.data.voice_chat_file = Some(self.spec(i).file);
                            self.store();
                        }
                    }
                });
        });
        let blocker = self.chat_blocker();
        ui.add_enabled_ui(blocker.is_none() || self.data.free_voice, |ui| {
            if preference(
                ui,
                &mut self.data.free_voice,
                "Start listening every time I open Freebird (local chat)",
                c,
            ) {
                if self.data.free_voice
                    && let Some(i) = self.voice_model()
                {
                    self.data.voice_chat_file = Some(self.spec(i).file);
                }
                self.store();
                if self
                    .vault
                    .as_ref()
                    .is_none_or(|v| v.set_voice_startup(self.data.free_voice).is_err())
                {
                    self.unsaved = true;
                }
            }
        });
        ui.label(text(blocker.unwrap_or(
            "Whisper sends completed phrases to local chat automatically. Nearby voices can trigger replies. Mute lasts until you reopen Freebird. No screen sharing or desktop actions."
        ), 13., c.dim));
    }
    pub(super) fn send_talk(&mut self, question: &str) {
        let Some(index) = self.voice_model() else {
            self.notice = "Local model unavailable.".into();
            return;
        };
        let spec = self.spec(index);
        let free = self.free.as_mut().unwrap();
        let talk = free.talk.as_mut().unwrap();
        if free.busy || question.trim().is_empty() {
            return;
        }
        let mut msgs = talk.history.clone();
        msgs.push(engine::Msg::new(engine::Role::User, question));
        let mut system = String::from(
            "Give only the answer in one or two short sentences. Omit progress updates. You cannot see the screen or perform actions. Ask for clarification if unclear.",
        );
        if self.data.free_personal {
            let mut prefs = Learned::default();
            for line in self.data.examples.lines() {
                prefs.note(line, true, 0);
            }
            system.push('\n');
            system.push_str(&prefs.reviewed_context(question, true));
        }
        let (out, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let job = Job {
            route: None,
            turns: vec![],
            call: false,
            keep: false,
            memory: String::new(),
            aside: String::new(),
            spec,
            stop: cancel.clone(),
            tools: None,
            cloud: None,
            direct: Some(engine::Direct { system, msgs, out }),
        };
        if self.tx.send(job).is_err() {
            self.notice = "Local model offline.".into();
            return;
        }
        if let Some(m) = &self.mic {
            m.mute(true);
        }
        free.busy = true;
        free.status.clear();
        talk.active = Some(Pending {
            cancel,
            rx,
            question: question.into(),
            answer: String::new(),
            last: None,
            dirty: false,
        });
    }
    pub(super) fn poll_talk(&mut self, ctx: &Context) {
        let Some(f) = &mut self.free else { return };
        let Some(talk) = &mut f.talk else { return };
        let Some(p) = talk.active.as_mut() else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(16));
        let end = loop {
            match p.rx.try_recv() {
                Ok(Ok(piece)) => {
                    p.answer.push_str(&piece);
                    p.dirty = true;
                }
                Ok(Err(done)) => break Some(done),
                Err(mpsc::TryRecvError::Disconnected) => {
                    break Some(Err("Local worker disconnected.".into()));
                }
                Err(mpsc::TryRecvError::Empty) => break None,
            }
        };
        if let Some(done) = end {
            match done {
                Ok(answer) if !answer.trim().is_empty() => {
                    p.answer = answer;
                    talk.history
                        .push(engine::Msg::new(engine::Role::User, p.question.clone()));
                    talk.history
                        .push(engine::Msg::new(engine::Role::Assistant, p.answer.clone()));
                    if talk.history.len() > 4 {
                        for mut old in talk.history.drain(..2) {
                            old.text.zeroize();
                        }
                    }
                }
                _ => {
                    p.answer =
                        "Couldn’t answer locally. Check the selected model and available memory."
                            .into()
                }
            }
            #[cfg(not(test))]
            desktop::note(&engine::cap(p.answer.clone(), 800));
            talk.active = None;
            f.busy = false;
            f.status.clear();
            if let Some(m) = &self.mic {
                m.mute(false);
            }
        } else if p.dirty
            && !p.answer.trim().is_empty()
            && p.last
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(33))
        {
            #[cfg(not(test))]
            desktop::note(&engine::cap(p.answer.clone(), 800));
            p.dirty = false;
            p.last = Some(Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opt_in_cannot_start_in_private_chat_or_rewrite_permissions() {
        let ctx = Context::default();
        let (tx, jobs) = mpsc::channel();
        let mut app = App::with_channels(
            std::env::temp_dir().join("voice-isolation-fixture"),
            tx,
            mpsc::channel().1,
        );
        app.data.free_voice = true;
        app.catalog.ready[4] = true;
        app.data.voice_chat_file = Some(app.spec(4).file);
        app.data.vocabulary = "brayve | Brave | brave".into();
        app.data.auto = false;
        app.switch(&ctx, true, None);
        app.open_freebird(&ctx);
        app.begin_freebird(&ctx);
        assert!(app.free.is_none() && app.mic.is_none() && jobs.try_recv().is_err());
        assert!(!app.data.auto && app.data.free_voice);
        let phrase = "Please open Brayve.";
        assert_eq!(
            voice::correct(phrase, &app.data.vocabulary, false),
            "Please open Brave."
        );
        assert!(voice::app_proposal(phrase, false).is_none());
        app.switch(&ctx, false, None);
        app.data.vocabulary.clear();
        assert_eq!(voice::correct(phrase, &app.data.vocabulary, false), phrase);
        assert!(!app.data.auto && app.free.is_none() && app.mic.is_none());
    }

    #[test]
    fn desktop_picker_preserves_provider_across_voice_chat() {
        let ctx = Context::default();
        setup(&ctx);
        let (tx, jobs) = mpsc::channel();
        let folder = std::env::temp_dir().join("freebird-picker-synthetic");
        let mut app = App::with_channels(folder, tx, mpsc::channel().1);
        app.clouds = [true, true];
        app.catalog.ready[4] = true;
        app.data.voice_chat_file = Some(app.spec(4).file);
        let draw = |app: &mut App, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(rect(0., 0., 800., 1800.)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| app.freebird_setup(ui, app.pal()));
                },
            )
        };
        for i in [3, 0, 1, 2, 4] {
            let pos = draw(&mut app, vec![])
                .shapes
                .into_iter()
                .find_map(|s| match s.shape {
                    Shape::Text(t) if t.galley.text() == CLOUD[i].name => {
                        Some(t.pos + t.galley.size() / 2.)
                    }
                    _ => None,
                })
                .unwrap();
            for pressed in [false, true, false] {
                draw(
                    &mut app,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
            let target = app.freebird_target().unwrap();
            assert_eq!(target, i);
            assert_eq!(CLOUD[target].claude, i < 3);
            // Exercise a reply at the model boundary only. No Session, screen or vendor process.
            let mut mock = Brain::local(Box::new(|_, msgs, _, emit| {
                assert_eq!(msgs.last().unwrap().text, "What color is a lemon?");
                emit("Yellow.");
                Ok("Yellow.".into())
            }));
            let mut displayed = String::new();
            mock.turn(
                "What color is a lemon?",
                None,
                &AtomicBool::new(false),
                &mut |t| displayed.push_str(t),
            )
            .unwrap();
            assert_eq!(displayed, "Yellow.");
            app.data.free_voice = true;
            assert_eq!(app.freebird_target(), Some(LOCAL + 4));
            app.data.free_voice = false;
            assert_eq!(app.freebird_target(), Some(i));
            assert!(app.free.is_none() && app.mic.is_none() && jobs.try_recv().is_err());
        }
        app.clouds = [false, false];
        assert_eq!(app.freebird_target(), None);
    }

    #[test]
    fn voice_readiness_is_local_and_does_not_need_playback() {
        let dir = std::env::temp_dir().join(format!("voice-readiness-{}", std::process::id()));
        let mut app = App::with_channels(dir.clone(), mpsc::channel().0, mpsc::channel().1);
        app.root = dir.clone();
        app.catalog.folder = dir.join("models");
        assert!(!app.data.free_voice && app.mic.is_none());
        assert!(app.chat_blocker().unwrap().contains("model"));
        app.catalog.ready[4] = true;
        assert!(app.chat_blocker().unwrap().contains("Whisper"));
        std::fs::create_dir_all(dir.join("runtime/whisper")).unwrap();
        std::fs::write(dir.join("runtime/whisper/whisper-cli.exe"), []).unwrap();
        assert!(app.chat_blocker().unwrap().contains("recognition"));
        app.data.free_voice = true;
        app.pin_voice_model();
        assert_eq!(app.voice_model(), Some(4));
        app.data.voice_chat_file = Some("missing.gguf".into());
        assert!(app.chat_blocker().unwrap().contains("model"));
        assert!(app.mic.is_none() && app.free.is_none());
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn speech_is_ephemeral_tool_free_and_cancellable() {
        let ctx = Context::default();
        let (tx, jobs) = mpsc::channel();
        let (_, events) = mpsc::channel();
        let folder = std::env::temp_dir().join(format!("emancipated-talk-{}", std::process::id()));
        let mut app = App::with_channels(folder.clone(), tx, events);
        // This dummy runtime cannot ever open the microphone or load a model.
        app.root = folder.join("missing-runtime");
        assert!(!Voice::installed(&app.root));
        assert!(!app.data.free_voice);
        app.data.free_voice = true;
        app.data.brain = 0;
        app.catalog.ready[4] = true;
        app.data.voice_chat_file = Some(app.spec(4).file);
        app.input = "preserve draft".into();
        app.begin_freebird(&ctx);
        let warm = jobs.try_recv().unwrap();
        assert!(
            warm.cloud.is_none()
                && warm.tools.is_none()
                && warm.turns.is_empty()
                && warm.direct.is_none()
        );
        assert!(app.mic.is_none());
        assert_eq!(app.freebird_target(), Some(LOCAL + 4));
        app.spoken_task("Um.".into());
        assert!(jobs.try_recv().is_err());
        app.input = "typing, not speaking".into();
        app.spoken_task("What color is a lemon?".into());
        let job = jobs.try_recv().unwrap();
        assert!(!job.keep && job.cloud.is_none() && job.tools.is_none() && job.turns.is_empty());
        assert_eq!(
            job.direct.as_ref().unwrap().msgs.last().unwrap().text,
            "What color is a lemon?"
        );
        assert_eq!(app.input, "typing, not speaking");
        app.spoken_task("What color is a lemon?".into());
        assert!(jobs.try_recv().is_err());
        let direct = job.direct.as_ref().unwrap();
        direct.out.send(Ok("Yellow.".into())).unwrap();
        direct.out.send(Err(Ok("Yellow.".into()))).unwrap();
        app.poll_talk(&ctx);
        let f = app.free.as_ref().unwrap();
        assert!(!f.busy && f.talk.as_ref().unwrap().history[1].text == "Yellow.");
        assert_eq!(app.input, "typing, not speaking");
        app.spoken_task("Please repeat.".into());
        let followup = jobs.try_recv().unwrap();
        assert_eq!(followup.direct.as_ref().unwrap().msgs[1].text, "Yellow.");
        app.spoken_task("Stop.".into());
        assert!(followup.stop.load(Ordering::Acquire));
        assert!(job.stop.load(Ordering::Acquire));
        app.spoken_task("Open Brave.".into());
        let next = jobs.try_recv().unwrap();
        assert!(next.direct.is_some() && next.tools.is_none() && next.cloud.is_none());
        assert!(app.free.as_ref().unwrap().proposal.is_none());
        app.end_freebird(&ctx);
        assert!(next.stop.load(Ordering::Acquire));
        assert_eq!(app.input, "preserve draft");
        assert!(app.free.is_none() && app.mic.is_none() && app.data.chats.is_empty());
        assert_eq!(app.data.brain, 0);
        app.data.voice_chat_file = Some("removed.gguf".into());
        app.clouds = [true, true];
        app.begin_freebird(&ctx);
        assert!(app.free.is_none() && app.mic.is_none() && jobs.try_recv().is_err());
        assert_eq!(app.input, "preserve draft");
        assert!(app.voice_model().is_none());
    }
}
