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
        let i = self.data.brain.checked_sub(LOCAL)?;
        (i < self.model_count() && self.model_ready(i)).then_some(i)
    }
    pub(super) fn hands_free_setting(&mut self, ui: &mut Ui, c: Palette) {
        let current = self.voice_model();
        ui.horizontal_wrapped(|ui| {
            ui.label("Local voice model");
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
        let available = self.voice_model().is_some()
            && self.catalog.speech_ready()
            && Voice::installed(&self.root);
        ui.add_enabled_ui(available || self.data.free_voice, |ui| {
            if preference(
                ui,
                &mut self.data.free_voice,
                "Hands-free local chat when I open Freebird",
                c,
            ) {
                if self.data.free_voice
                    && let Some(i) = self.voice_model()
                {
                    self.data.voice_chat_file = Some(self.spec(i).file);
                }
                self.store();
            }
        });
        ui.label(text(if available{
            "Opening Freebird starts the mic. Local Whisper sends completed phrases to local chat. No desktop actions or screen sharing. Nearby voices can be heard. Tap the mic to mute."
        }else{"Choose an installed voice model above and set up speech in Voice."},13.,c.dim));
    }
    pub(super) fn send_talk(&mut self, question: &str) {
        let Some(index) = self.voice_model() else {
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
            "Answer the spoken question directly in one or two short plain sentences. You cannot see the screen or perform actions. Ask for clarification if unclear.",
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
            free.status = "Offline".into();
            return;
        }
        if let Some(m) = &self.mic {
            m.mute(true);
        }
        free.busy = true;
        free.status = "Replying".into();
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
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(65))
        {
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
        app.spoken_task("Um.".into());
        assert!(jobs.try_recv().is_err());
        app.spoken_task("What color is a lemon?".into());
        let job = jobs.try_recv().unwrap();
        assert!(!job.keep && job.cloud.is_none() && job.tools.is_none() && job.turns.is_empty());
        assert_eq!(
            job.direct.as_ref().unwrap().msgs.last().unwrap().text,
            "What color is a lemon?"
        );
        assert!(app.input.is_empty());
        app.spoken_task("What color is a lemon?".into());
        assert!(jobs.try_recv().is_err());
        app.spoken_task("Stop.".into());
        assert!(job.stop.load(Ordering::Acquire));
        app.spoken_task("Open Brave.".into());
        let next = jobs.try_recv().unwrap();
        assert!(next.direct.is_some() && next.tools.is_none() && next.cloud.is_none());
        assert!(app.free.as_ref().unwrap().proposal.is_none());
        app.end_freebird(&ctx);
        assert!(next.stop.load(Ordering::Acquire));
        assert_eq!(app.input, "preserve draft");
        assert!(app.free.is_none() && app.mic.is_none() && app.data.chats.is_empty());
        app.data.voice_chat_file = Some("removed.gguf".into());
        assert!(app.voice_model().is_none());
    }
}
