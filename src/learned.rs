//! What Freebird has learned about the user and how to do things. It is kept in
//! the user's encrypted library and gets better with every finished task.
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MOST_SKILLS: usize = 200;
const MOST_NOTES: usize = 60;

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Learned {
    pub notes: Vec<Note>,
    // Oldest use first.
    pub skills: Vec<Skill>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Note {
    pub text: String,
    /// Learned by a model on this PC, so it is never shown to one that is not.
    pub local: bool,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Skill {
    pub task: String,
    /// The actions that worked, in order.
    pub steps: Vec<Value>,
    pub local: bool,
    /// Every step can be repeated without looking at the screen.
    pub instant: bool,
}
impl Learned {
    pub fn note(&mut self, text: &str, local: bool) {
        let text = text.trim();
        if text.is_empty() || self.notes.iter().any(|n| words(&n.text) == words(text)) {
            return;
        }
        let text = text.chars().take(300).collect();
        self.notes.push(Note { text, local });
        let extra = self.notes.len().saturating_sub(MOST_NOTES);
        self.notes.drain(..extra);
    }
    pub fn learn(&mut self, skill: Skill) {
        self.forget(&skill.task);
        self.skills.push(skill);
        let extra = self.skills.len().saturating_sub(MOST_SKILLS);
        self.skills.drain(..extra);
    }
    pub fn forget(&mut self, task: &str) {
        self.skills.retain(|s| words(&s.task) != words(task));
    }
    /// The steps for a task that was done before and needs no thinking.
    pub fn instant(&self, task: &str, local: bool) -> Option<Vec<Value>> {
        let task = words(task);
        let same = |s: &&Skill| s.instant && (local || !s.local) && words(&s.task) == task;
        self.skills.iter().rfind(same).map(|s| s.steps.clone())
    }
    /// What the model should know before it starts on a task.
    pub fn brief(&self, task: &str, local: bool, notes: bool) -> String {
        let mut out = String::new();
        let shown: Vec<_> = self.notes.iter().filter(|n| local || !n.local).collect();
        if notes && !shown.is_empty() {
            out.push_str("What you know about this user:\n");
            for n in shown {
                out.push_str(&format!("- {}\n", n.text));
            }
        }
        let task = words(task);
        let mut like: Vec<(usize, &Skill)> = self
            .skills
            .iter()
            .filter(|s| local || !s.local)
            .map(|s| {
                let known = words(&s.task);
                let both = known.iter().filter(|w| task.contains(w)).count();
                // Two words in common, or one of only two.
                let near = both >= 2 || both == 1 && known.len().min(task.len()) <= 2;
                (
                    if near {
                        both * 100 / known.len().max(task.len())
                    } else {
                        0
                    },
                    s,
                )
            })
            .filter(|(score, _)| *score >= 34)
            .collect();
        like.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        if !like.is_empty() {
            out.push_str("What worked for similar tasks before. Go straight there if it fits:\n");
        }
        for (_, s) in like.into_iter().take(3) {
            let steps: Vec<_> = s.steps.iter().map(Value::to_string).collect();
            out.push_str(&format!("- {:?}: {}\n", s.task, steps.join(" ")));
        }
        out
    }
}
/// The words that matter in a request, so that wording and politeness do not.
pub fn words(task: &str) -> Vec<String> {
    const FILLER: [&str; 21] = [
        "please", "can", "could", "would", "will", "you", "hey", "the", "a", "an", "for", "me",
        "my", "now", "just", "then", "okay", "ok", "so", "to", "i",
    ];
    task.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '.')
        .map(|w| w.trim_matches('.').to_string())
        .filter(|w| !w.is_empty() && !FILLER.contains(&w.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn recalls_and_keeps_local_knowledge_local() {
        let mut l = Learned::default();
        let skill = |task: &str, local, instant| Skill {
            task: task.into(),
            steps: vec![json!({"do":"open","target":task})],
            local,
            instant,
        };
        l.learn(skill("Open my budget spreadsheet", false, true));
        l.learn(skill("Open the secret diary", true, true));
        l.note("Prefers Chrome", false);
        l.note("Private fact", true);
        l.note("prefers chrome.", false);
        assert_eq!(l.notes.len(), 2, "says it once");
        assert!(
            l.instant("please open the budget spreadsheet!", false)
                .is_some()
        );
        assert!(l.instant("open the secret diary", false).is_none());
        assert!(l.instant("open the secret diary", true).is_some());
        let brief = l.brief("print the budget spreadsheet", false, true);
        assert!(brief.contains("budget") && brief.contains("Chrome"));
        assert!(!brief.contains("Private") && !brief.contains("diary"));
        assert_eq!(l.brief("play some music", false, false), "");
        l.forget("Open budget spreadsheet");
        assert!(l.instant("open budget spreadsheet", true).is_none());
    }
}
