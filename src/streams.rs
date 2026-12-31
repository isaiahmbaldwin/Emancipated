use super::*;

pub(super) struct Stream {
    rx: mpsc::Receiver<Reply>,
    stop: Arc<AtomicBool>,
    status: String,
    spec: Spec,
    memory: String,
    cloud: Option<usize>,
    priority: bool,
}
impl App {
    fn stream_id(&self) -> u64 {
        self.chat().map_or(0, |c| c.id)
    }
    pub(super) fn streaming(&self) -> bool {
        self.streams.contains_key(&self.stream_id())
    }
    pub(super) fn sync_stream(&mut self) {
        if let Some(s) = self.streams.get(&self.stream_id()) {
            self.busy = true;
            self.stop = s.stop.clone();
            self.status = s.status.clone();
        }
    }
    pub(super) fn start_stream(&mut self, mut job: Job) {
        let id = self.stream_id();
        let (tx, rx) = mpsc::sync_channel(128);
        job.route = Some(tx);
        let stream = Stream {
            rx,
            stop: job.stop.clone(),
            status: "Waiting for model…".into(),
            spec: job.spec.clone(),
            memory: job.memory.clone(),
            cloud: job.cloud,
            priority: false,
        };
        self.streams.insert(id, stream);
        self.sync_stream();
        let _ = self.tx.send(job);
    }
    pub(super) fn enqueue(&mut self, ctx: &Context, now: bool) {
        let text = self.input.trim().to_owned();
        if text.is_empty() {
            return;
        }
        let id = self.stream_id();
        if self.chat().unwrap().pending.len() >= 8 {
            self.notice = "Queue full. Eight messages are waiting.".into();
            return;
        }
        if now {
            let s = self.streams.get_mut(&id).unwrap();
            if s.priority {
                return;
            }
            s.priority = true;
            s.stop.store(true, Ordering::Relaxed);
            self.chat_mut().pending.push_front(text);
        } else {
            self.chat_mut().pending.push_back(text);
        }
        self.reset_input(ctx);
        self.save();
    }
    pub(super) fn poll_streams(&mut self, ctx: &Context) {
        let current = self.stream_id();
        let ids: Vec<_> = self.streams.keys().copied().collect();
        for id in ids {
            let mut stream = self.streams.remove(&id).unwrap();
            let Some(chat) = self.data.chats.iter_mut().find(|c| c.id == id) else {
                stream.stop.store(true, Ordering::Relaxed);
                continue;
            };
            let turn = chat.turns.last_mut().unwrap();
            let mut terminal = None;
            for _ in 0..128 {
                match stream.rx.try_recv() {
                    Ok(Reply::Text(t)) => turn.answer.push_str(if turn.answer.is_empty() {
                        t.trim_start()
                    } else {
                        &t
                    }),
                    Ok(Reply::Status(s)) => stream.status = s,
                    Ok(Reply::End {
                        speed,
                        limited,
                        trimmed,
                    }) => {
                        turn.speed = speed;
                        turn.limited = limited;
                        turn.trimmed = trimmed;
                        terminal = Some(String::new());
                        break;
                    }
                    Ok(Reply::Error(e)) => {
                        terminal = Some(e);
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    _ => {
                        terminal = Some("Response interrupted.".into());
                        break;
                    }
                }
            }
            let Some(mut message) = terminal else {
                self.streams.insert(id, stream);
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
                continue;
            };
            if stream.stop.load(Ordering::Relaxed) {
                message = "Stopped.".into();
            }
            if (message.is_empty() || stream.priority)
                && let Some(user) = chat.pending.pop_front()
            {
                let model = turn.model;
                let effort = turn.effort;
                chat.turns.push(Turn {
                    user,
                    model,
                    effort,
                    ..Default::default()
                });
                let (tx, rx) = mpsc::sync_channel(128);
                stream.rx = rx;
                stream.stop = Default::default();
                stream.priority = false;
                stream.status = "Waiting for model…".into();
                let job = Job {
                    route: Some(tx),
                    turns: chat.turns[chat.turns.len().saturating_sub(25)..].to_vec(),
                    memory: stream.memory.clone(),
                    aside: String::new(),
                    spec: stream.spec.clone(),
                    tools: None,
                    stop: stream.stop.clone(),
                    direct: None,
                    call: false,
                    keep: false,
                    cloud: stream.cloud,
                };
                self.streams.insert(id, stream);
                let _ = self.tx.send(job);
            } else if id == current {
                self.busy = false;
                self.notice = message;
                if self.streams.is_empty() && self.notice.is_empty() {
                    self.name_chat(ctx);
                    self.learn(ctx);
                }
            }
            // A saved chat can complete while an incognito window is selected.
            self.unsaved = self
                .vault
                .as_ref()
                .is_none_or(|v| v.save(&self.data).is_err());
        }
        self.sync_stream();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routes_and_steers() {
        let (tx, rx) = mpsc::channel();
        let (_, events) = mpsc::channel();
        let ctx = Context::default();
        let dir = std::env::temp_dir().join(format!("streams-{}", std::process::id()));
        let mut a = App::with_channels(dir.clone(), tx, events);
        a.routed = true;
        a.data.no_learning = true;
        a.input = "first".into();
        a.submit(&ctx, false);
        let one = rx.recv().unwrap();
        a.input = "later".into();
        a.enqueue(&ctx, false);
        a.input = "now".into();
        a.enqueue(&ctx, true);
        assert!(one.stop.load(Ordering::Relaxed));
        a.switch(&ctx, false, None);
        a.input = "other".into();
        a.submit(&ctx, false);
        let two = rx.recv().unwrap();
        one.route
            .as_ref()
            .unwrap()
            .send(Reply::Text("partial".into()))
            .unwrap();
        one.route
            .unwrap()
            .send(Reply::Error("Stopped".into()))
            .unwrap();
        two.route
            .unwrap()
            .send(Reply::Text("second".into()))
            .unwrap();
        a.tick(&ctx);
        let next = rx.try_recv().unwrap();
        assert_eq!(next.turns[0].answer, "partial");
        assert_eq!(next.turns[1].user, "now");
        assert_eq!(a.data.chats[1].pending[0], "later");
        assert_eq!(a.chat().unwrap().turns[0].answer, "second");
        drop(a);
        for f in ["instance.lock", "library.vault"] {
            let _ = std::fs::remove_file(dir.join(f));
        }
        let _ = std::fs::remove_dir(dir);
    }

    #[test]
    fn dispatch_latency() {
        for routed in [false, true] {
            let (tx, rx) = mpsc::channel();
            let (events, inbox) = mpsc::channel();
            let ctx = Context::default();
            let dir = std::env::temp_dir().join(format!(
                "emancipated-dispatch-{}-{routed}",
                std::process::id()
            ));
            let mut a = App::with_channels(dir.clone(), tx, inbox);
            a.routed = routed;
            a.data.no_learning = true;
            a.input = "hello".into();
            a.submit(&ctx, false);
            let job = rx.recv().unwrap();
            let mut samples = vec![];
            for _ in 0..500 {
                let now = std::time::Instant::now();
                if let Some(out) = &job.route {
                    out.send(Reply::Text("x".into())).unwrap()
                } else {
                    events.send(Reply::Text("x".into())).unwrap()
                }
                a.tick(&ctx);
                samples.push(now.elapsed().as_nanos());
            }
            assert_eq!(a.chat().unwrap().turns[0].answer.len(), 500);
            samples.sort();
            println!(
                "routed={routed} token to UI state ns p50={} p95={}",
                samples[249], samples[474]
            );
            drop(a);
            for name in ["instance.lock", "library.vault"] {
                let _ = std::fs::remove_file(dir.join(name));
            }
            let _ = std::fs::remove_dir(dir);
        }
    }
}
