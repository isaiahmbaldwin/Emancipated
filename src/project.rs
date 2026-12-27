//! Projects: chats that share instructions and can draw on each other.
use crate::{cloud::plan, engine::cap, learned::words, vault::Chat};
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Project {
    // Never 0, which marks a chat outside any project.
    pub id: u64,
    pub name: String,
    pub instructions: String,
}

/// What a new message in a project should know: its instructions, then exchanges
/// from its `others`, newest chat first. A cloud model gets only what a cloud
/// model answered. Everything said to a local model stays on this PC.
pub fn context(p: &Project, others: &[&Chat], question: &str, cloud: bool) -> String {
    // A local model has a small context, so it gets what fits the question. The
    // cloud text must not change with the question, or each one starts afresh.
    // shortcut: matches words, not meaning; use embeddings if it misses things.
    let (room, ask, reply) = if cloud {
        (40_000, 2_000, 6_000)
    } else {
        (6_000, 400, 900)
    };
    let wanted = if cloud { Vec::new() } else { words(question) };
    let mut found = Vec::new();
    for (c, chat) in others.iter().enumerate() {
        for (t, turn) in chat.turns.iter().enumerate() {
            if turn.answer.is_empty() || cloud && plan(turn.model).is_none() {
                continue;
            }
            let said = words(&format!("{} {}", turn.user, turn.answer));
            let score = wanted.iter().filter(|w| said.contains(w)).count();
            let text = format!(
                "User: {}\nAssistant: {}\n",
                cap(turn.user.clone(), ask),
                cap(turn.answer.clone(), reply)
            );
            found.push((score, c, t, text));
        }
    }
    found.sort_by_key(|f| (std::cmp::Reverse(f.0), f.1, std::cmp::Reverse(f.2)));
    let mut used = 0;
    found.retain(|f| {
        let fits = used + f.3.len() <= room;
        used += if fits { f.3.len() } else { 0 };
        fits
    });
    found.sort_by_key(|f| (std::cmp::Reverse(f.1), f.2));
    let mut out = format!("This chat is part of the project \"{}\".\n", p.name);
    if !p.instructions.is_empty() {
        out += &format!("Project instructions: {}\n", p.instructions);
    }
    let mut last = None;
    for (_, c, _, text) in found {
        if last.is_none() {
            out += "Below are parts of other chats in the project, for reference only.\n";
        }
        if last != Some(c) {
            // The name of a chat comes from the model that answered first.
            let open = !cloud || plan(others[c].turns[0].model).is_some();
            let title = if open { &others[c].title } else { "untitled" };
            out += &format!("\nFrom the chat \"{title}\":\n");
            last = Some(c);
        }
        out += &text;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cloud::PLAN, engine::Turn};

    #[test]
    fn shares_what_fits_and_keeps_local_chats_local() {
        let turn = |user: &str, answer: &str, model| Turn {
            user: user.into(),
            answer: answer.into(),
            model,
            ..Default::default()
        };
        let chat = |title: &str, turns| Chat {
            title: title.into(),
            turns,
            ..Default::default()
        };
        let p = Project {
            id: 1,
            name: "Party".into(),
            instructions: "Keep it cheap.".into(),
        };
        let cake = chat("Cake", vec![turn("Which cake?", "Lemon cake.", 1)]);
        let venue = chat("Venue", vec![turn("Where?", "The boat house.", PLAN)]);
        let long = "filler ".repeat(120);
        let noise = chat("Noise", (0..20).map(|_| turn("Hm?", &long, PLAN)).collect());
        let local = context(
            &p,
            &[&noise, &venue, &cake],
            "Remind me about the cake",
            false,
        );
        assert!(local.contains("cheap") && local.contains("Lemon cake."));
        assert!(local.len() < 7_000);
        let cloud = context(&p, &[&venue, &cake], "Which cake?", true);
        assert!(cloud.contains("cheap") && cloud.contains("boat house"));
        assert!(!cloud.contains("Lemon") && !cloud.contains("Cake"));
        assert_eq!(cloud, context(&p, &[&venue, &cake], "Other", true));
    }
}
