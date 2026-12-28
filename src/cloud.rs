//! Chats answered by Claude or ChatGPT through the user's own plan and that
//! company's own program. Only what was said to such a model is ever sent.
use crate::{
    engine::{Event, Msg, Role, Turn},
    freebird::{Brain, CLOUD, STOPPED},
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

/// Model numbers from here on are places in `CLOUD`. Lower ones run on this PC.
pub const PLAN: usize = 1000;
/// The place in `CLOUD`, if this model is not on this PC.
pub fn plan(model: usize) -> Option<usize> {
    model.checked_sub(PLAN).map(|i| i.min(CLOUD.len() - 1))
}
/// The turns a cloud model may see: the new one and those a cloud model
/// answered. Everything said to a local model stays on this PC.
pub fn shareable(turns: &[Turn]) -> Vec<Turn> {
    let turns = turns.iter().filter(|t| plan(t.model).is_some());
    turns.cloned().collect()
}

pub const CHAT: &str = "You are a helpful assistant in a desktop chat app. Give accurate, clear \
answers in Markdown. In a chat you have no tools and cannot see the user's files or screen.";
const EFFORT: [&str; 3] = ["low", "medium", "high"];

/// The conversation the vendor's program currently has open.
#[derive(Default)]
pub struct Plan(Option<Live>);
struct Live {
    key: (usize, usize, String),
    brain: Brain,
    // What it has been told, to know when a request simply continues it.
    seen: Vec<Msg>,
}
impl Plan {
    /// Connect ahead of time, so that the first answer starts sooner.
    pub fn open(&mut self, which: usize, effort: usize, system: &str) -> Result<(), String> {
        let key = (which, effort, system.to_string());
        if self.0.as_ref().is_none_or(|l| l.key != key) {
            self.0 = None;
            self.0 = Some(Live {
                brain: Brain::cloud(&CLOUD[which], system, EFFORT[effort.min(2)])?,
                key,
                seen: Vec::new(),
            });
        }
        Ok(())
    }
    /// Answer the last message. `aside` goes with it but is not remembered.
    #[allow(clippy::too_many_arguments)]
    pub fn generate(
        &mut self,
        which: usize,
        effort: usize,
        system: &str,
        msgs: &[Msg],
        aside: &str,
        stop: &AtomicBool,
        send: &dyn Fn(Event),
    ) -> Result<(String, Event), String> {
        self.open(which, effort, system)?;
        let new = |l: &Live| fresh(&l.seen, msgs);
        if !self.0.as_ref().is_some_and(|l| new(l).is_some()) {
            self.0 = None;
            self.open(which, effort, system)?;
        }
        let live = self.0.as_mut().unwrap();
        let mut text = match new(live) {
            Some(t) if !live.seen.is_empty() => t,
            _ => transcript(msgs),
        };
        text.push_str(aside);
        let mut reply = String::new();
        let begun = Instant::now();
        let mut first = None;
        let result = live.brain.turn(&text, None, stop, &mut |s| {
            first.get_or_insert_with(|| begun.elapsed());
            // One tool call at a time: the rest would be guesses.
            if !reply.contains("</tool_call>") {
                reply.push_str(s);
                send(Event::Text(s.into()));
            }
        });
        match result {
            Err(e) if e == STOPPED && stop.load(Ordering::Relaxed) => {}
            Err(e) => {
                self.0 = None;
                return Err(e);
            }
            Ok(()) => {}
        }
        if let Some(end) = reply.find("</tool_call>") {
            reply.truncate(end + 12);
        }
        let ok = live.brain.alive();
        live.seen = msgs.to_vec();
        live.seen.push(Msg::new(Role::Assistant, &reply));
        if !ok {
            self.0 = None;
        }
        let end = Event::End {
            speed: 0.,
            limited: false,
            trimmed: false,
        };
        Ok((reply, end))
    }
}
// What to say next if `msgs` continues what the model has `seen`.
fn fresh(seen: &[Msg], msgs: &[Msg]) -> Option<String> {
    let rest = msgs.get(seen.len()..).filter(|r| !r.is_empty())?;
    let mut text = String::new();
    for (i, (a, b)) in seen.iter().zip(msgs).enumerate() {
        if a.text.trim() == b.text.trim() && a.role == b.role {
            continue;
        }
        // On a call the user may have talked over the last answer.
        let cut = b.text.trim().trim_end_matches('…');
        if i + 1 != seen.len() || a.role != Role::Assistant || !a.text.trim().starts_with(cut) {
            return None;
        }
        let from = cut.ceil_char_boundary(cut.len().saturating_sub(80));
        text = format!("(I only heard you up to \"{}\")\n", &cut[from..]);
    }
    for m in rest {
        if m.role == Role::Tool {
            text.push_str(&format!("<tool_response>\n{}\n</tool_response>", m.text));
        } else {
            text.push_str(&m.text);
        }
    }
    Some(text)
}
// A conversation the program does not have open, as one message.
fn transcript(msgs: &[Msg]) -> String {
    let (last, before) = msgs.split_last().unwrap();
    if before.is_empty() {
        return last.text.clone();
    }
    let mut text = String::from("Our conversation so far:\n");
    for m in before {
        let who = match m.role {
            Role::User => "Me",
            Role::Assistant => "You",
            Role::Tool => "Tool result",
        };
        text.push_str(&format!("\n{who}: {}\n", m.text));
    }
    text.push_str(&format!("\nContinue it. My next message:\n{}", last.text));
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_turns_are_never_shared() {
        let turn = |user: &str, model| Turn {
            user: user.into(),
            model,
            ..Default::default()
        };
        let all = [
            turn("secret", 1),
            turn("to claude", PLAN),
            turn("also secret", PLAN - 1),
            turn("now", PLAN + 3),
        ];
        let sent: Vec<_> = shareable(&all).into_iter().map(|t| t.user).collect();
        assert_eq!(sent, ["to claude", "now"]);
        assert_eq!((plan(9), plan(PLAN + 1)), (None, Some(1)));
    }
    #[test]
    fn continues_only_the_same_conversation() {
        let m = |role, text: &str| Msg::new(role, text);
        let seen = [m(Role::User, "a"), m(Role::Assistant, "Long answer here.")];
        let next = |answer: &str| {
            let msgs = [
                seen[0].clone(),
                m(Role::Assistant, answer),
                m(Role::User, "b"),
            ];
            fresh(&seen, &msgs)
        };
        assert_eq!(next("Long answer here.").unwrap(), "b");
        assert!(
            next("Long answer…")
                .unwrap()
                .contains("up to \"Long answer\")")
        );
        assert!(next("Another answer").is_none());
        assert!(fresh(&seen, &seen).is_none(), "nothing new");
        assert!(transcript(&[seen[0].clone(), m(Role::User, "b")]).ends_with("\nb"));
    }
    // Uses the user's plan for a few short messages, with nothing private in them.
    #[test]
    #[ignore = "Asks the vendors' programs a few short questions"]
    fn chats_through_a_plan() {
        let which = std::env::var("FREEBIRD_BRAIN").unwrap().parse().unwrap();
        let mut plan = Plan::default();
        let stop = AtomicBool::new(false);
        let mut msgs = vec![Msg::new(
            Role::User,
            "Remember the word violet. Say only OK.",
        )];
        for ask in [
            "Which word did I ask you to remember? One word.",
            "What is 2+2? Digit only.",
        ] {
            let begun = Instant::now();
            let (r, _) = plan
                .generate(which, 0, CHAT, &msgs, "", &stop, &|_| {})
                .unwrap();
            println!("{:?} {r}", begun.elapsed());
            msgs.push(Msg::new(Role::Assistant, r));
            msgs.push(Msg::new(Role::User, ask));
        }
        assert!(msgs[3].text.to_lowercase().contains("violet"));
        // Stopping keeps the conversation and the connection.
        msgs.push(Msg::new(Role::User, "Count from 1 to 300 in words."));
        let cut = |e| {
            if let Event::Text(_) = e {
                stop.store(true, Ordering::Relaxed);
            }
        };
        let (r, _) = plan
            .generate(which, 0, CHAT, &msgs, "", &stop, &cut)
            .unwrap();
        println!(
            "stopped after {} letters, open {}",
            r.len(),
            plan.0.is_some()
        );
        stop.store(false, Ordering::Relaxed);
        msgs.push(Msg::new(Role::Assistant, r));
        msgs.push(Msg::new(Role::User, "Which word was it again? One word."));
        let begun = Instant::now();
        let (r, _) = plan
            .generate(which, 0, CHAT, &msgs, "", &stop, &|_| {})
            .unwrap();
        println!("{:?} {r}", begun.elapsed());
        assert!(r.to_lowercase().contains("violet"));
    }
    #[test]
    #[ignore = "Has a plan's model use a tool, and names two short chats"]
    fn works_and_names_through_a_plan() {
        use crate::{agent, engine};
        let which: usize = std::env::var("FREEBIRD_BRAIN").unwrap().parse().unwrap();
        let dir = std::env::temp_dir().join(format!("emancipated-plan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("note.txt"), "The code word is MARIGOLD.").unwrap();
        let (mut plan, stop) = (Plan::default(), AtomicBool::new(false));
        let mut s = agent::Session {
            cwd: dir.clone(),
            auto: false,
            memory: String::new(),
        };
        let ask = "Read note.txt, then write only its code word to out.txt.";
        let mut asked = 0;
        agent::run(
            &mut |system, msgs, send| plan.generate(which, 0, system, msgs, "", &stop, send),
            &mut s,
            &mut vec![Msg::new(Role::User, ask)],
            &stop,
            &mut |step| {
                asked += 1;
                println!("ask {} {}", step.tool, step.detail);
                agent::Approval::Yes
            },
            &|_| {},
        )
        .unwrap();
        assert!(asked > 0, "it must ask before writing");
        let out = std::fs::read_to_string(dir.join("out.txt")).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(out.contains("MARIGOLD"));
        let root = env!("CARGO_MANIFEST_DIR").into();
        let (tx, _events) = engine::worker(root, Default::default());
        for model in [PLAN + which, 7] {
            let turn = Turn {
                user: "can you help me plan a birthday party for my sister who loves space".into(),
                answer: "Sure! Try a planet cake, star lights and a rocket game.".into(),
                model,
                ..Default::default()
            };
            let spec = || crate::catalog::MODELS[7].into();
            let name = engine::name_chat(tx.clone(), &turn, spec, || {});
            let name = name
                .recv_timeout(std::time::Duration::from_secs(40))
                .unwrap();
            println!("named {name}");
            assert!((1..=6).contains(&name.split_whitespace().count()));
        }
    }
}
