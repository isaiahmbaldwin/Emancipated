//! What the app is, for its Guide and for the models that run in it.
use crate::learned::words;

/// Every model is told this, so the user can ask it about the app.
pub const ABOUT: &str = "You run inside Emancipated, a Windows desktop app for private AI, and can \
explain it when asked. Facts: it chats with models on this PC (GGUF files, run by llama.cpp on the \
graphics card or processor) or with Claude and ChatGPT through the user's own plan, using those \
companies' own programs. It has chats, projects that share context, a memory, dictation, phone-like \
calls, incognito, and Agent mode, which runs commands and works with files and the web after asking. \
Freebird is its helper for the whole PC: a small bar at the top of the screen, opened with Ctrl + \
Shift + Space, that sees the screen, uses the mouse and keyboard, draws arrows and notes, and learns \
tasks so that it repeats them faster. Other AI tools can use the app through MCP. It is written in \
Rust with an egui window and some C++. Whisper turns speech into text and Kokoro speaks, both on this \
PC. Chats, memory and learned skills are encrypted with the Windows account. There is no telemetry \
and no server. Do not bring this up unasked, and do not invent features.";

pub const GUIDE: [(&str, &str); 14] = [
    (
        "CHAT",
        "Type a message and press **Enter**. **Shift + Enter** adds a line, **Esc** stops a reply, spoken or written, and **Ctrl + N** starts a new chat. The **Effort** slider trades speed for longer thinking and answers. **Retry** replaces the last reply. Past chats are in the sidebar, where you can search them. Right-click one to rename or delete it. Each chat is named by the model that answered it. Click the logo for a new chat.",
    ),
    (
        "DICTATION",
        "Press the microphone under the message box and talk. Press it again to stop. Your words appear in the box, where you can fix them before you press **Send**. Speech is turned into text on this PC and never saved.",
    ),
    (
        "AGENT MODE",
        "Switch a chat from **Chat** to **Agent** at the top, then describe a task. The agent works in steps and shows each one with its result. Models that are too small to do this are left out. It starts in your home folder. To work elsewhere, ask it to change to that folder.\n\nIts tools:\n`run`  runs a Windows command\n`read`  reads a text file\n`write`  creates or replaces a file\n`list`  lists a folder\n`cd`  changes the working folder\n`search`  searches the web\n`web`  reads a web page",
    ),
    (
        "CONFIRM OR AUTONOMOUS",
        "By default the agent waits for you before it runs a command, writes a file, searches or opens a page. The card shows exactly what it wants to do. **Approve** allows that one action, **Deny** refuses it, and **Always this session** allows everything until you switch chats or close the app.\n\n**Settings** can turn on **Autonomous**, which never asks. Local models make mistakes and there is no undo, so keep important files backed up.",
    ),
    (
        "FREEBIRD",
        "**Freebird** in the sidebar, or **Ctrl + Shift + Space** from anywhere while the app is open, lets a model work in your real apps. It sees the screen and uses the mouse and keyboard, opens apps and sites, handles files and runs commands. It works silently. When it needs to show, tell or ask you something, it draws arrows, circles and notes on your screen.\n\nThe window becomes a small bar at the top of the screen that stays above your apps. Type a task and press **Go**, or press the microphone and say it. Click the bird to change what runs it, and drag the bar to move it. Keep talking while it works: what you add is done next. Move the mouse or type to pause it. Press **Esc** twice, press **Stop** or say “stop” to stop it.\n\nIt learns. What worked and what you prefer is saved on this PC, whichever model runs it. A simple task it has done once is then repeated at once, without a model, also with other words in it: after “search YouTube for cats”, “search YouTube for trains” is instant. Say “no” or “undo” right after a task to make it forget that one, or “no, …” to show how it should go. **Settings**, then **Memory and skills**, lists every skill, and you can change or delete each one. What it learned with a local model is never shown to Claude or ChatGPT.\n\nText is pasted in one go, and your clipboard is put back right after.\n\nIt asks before it runs a command, writes a file, sends, buys, deletes, installs or closes something you did not ask to close. It can misjudge what a button does, so save your work first and watch it. **Autonomous** in **Settings** turns the questions off.\n\nChoose what runs it. **Claude** and **ChatGPT** use the plans you are signed in to on this PC, count toward their limits, and receive pictures of your screen. **Local models** keep everything here but only manage simple tasks. It cannot control apps running as administrator or Windows permission screens.",
    ),
    (
        "OTHER AI TOOLS",
        "**Settings** can add Emancipated to Claude Code, ChatGPT and other tools that support MCP. They can then ask your local models, see your screen, use the mouse and keyboard, or hand over a whole Freebird task. Windows shows a Yes or No question before risky actions. Whatever such a tool sees goes to the company behind it.",
    ),
    (
        "INTERNET",
        "Local chats stay on this PC. Agent mode and Freebird can go online. A search sends your query to DuckDuckGo and, if that finds nothing, to Wikipedia. Reading a page contacts that site. Commands the agent runs may also use the network. Claude and ChatGPT models work over the internet, and only when you pick them.",
    ),
    (
        "CALLS AND VOICES",
        "Press the **phone** at the top, next to Agent, and just talk, like a phone call. Replies are short and spoken in a natural voice, and it answers as soon as you finish. Just talk over it to interrupt, or click the dot. A quick “yeah” or “okay” does not stop it. **Mute** pauses the microphone. The whole call is written into the chat when you hang up. The first call downloads the speech models.\n\nPick one of ten voices from the call screen or **Settings**; choosing one plays a sample. **Settings** also has **Push to talk**, which records only while you hold **F2** or the button. The app filters its own voice out of the microphone, but headphones still work best.\n\nAgent chats work on calls too, but approvals always need a click. Calls are in English. Audio is never saved or sent anywhere, though with a Claude or ChatGPT model the words go to that company.",
    ),
    (
        "INCOGNITO",
        "The **sunglasses** at the top right start an incognito chat. It turns the app purple and keeps the chat in memory only. Saved notes, history and copying are off, and the window asks Windows to block screen capture. Leaving discards the chat. In Agent mode, files it writes and sites it visits still leave traces outside the app.",
    ),
    (
        "PROJECTS",
        "Press **+** next to **Projects** in the sidebar to make one, with a name and optional instructions. Click a project to start a chat in it and see its chats. Chats in a project follow the instructions and can use what was said in its other chats. Local models use the parts that fit your question best.\n\nRight-click a chat to move it into a project or take it out. Right-click a project to edit or delete it. Deleting one keeps its chats. Claude and ChatGPT models get the instructions and what Claude or ChatGPT answered before, never anything said to a local model.",
    ),
    (
        "MEMORY",
        "The app remembers. After a reply, the model that answered picks out what is worth keeping about you, and later chats, calls and Freebird use it with any model. It also corrects itself when something changes. What it learns in a project is used only in that project. When a question matches something from an earlier chat, the fitting part of that chat is added.\n\n**Settings**, then **Memory and skills**, lists every fact and every skill. You can rewrite or delete each one, and choose for each fact whether Claude and ChatGPT may know it. You can also write a note of your own, or turn learning off. **Clear all my data**, at the bottom of **Settings**, deletes your chats, projects, memory and skills for good. Incognito never uses or adds to memory.\n\nWhat a local model learned, and your own note, stay with local models unless you choose otherwise there. **Your name** in **Settings** is what every model calls you.",
    ),
    (
        "CLAUDE AND CHATGPT",
        "The model menu, next to **Effort**, lists Claude and ChatGPT models if Claude Code or the ChatGPT app is installed and signed in on this PC. They use your own plan and count toward its limits. Emancipated never sees your password.\n\nThey receive only what you send them and what they answered in that chat, plus tool results in Agent mode. They never see Incognito chats or anything you said to a local model, and only the part of **Memory** marked as shared. **Settings**, then **Connect Claude and ChatGPT**, installs and signs in to them. Local models never contact them.",
    ),
    (
        "MODELS",
        "Pick a model next to **Effort**. **Settings**, then **Manage models**, is where you install them. Catalog models download with one click and are verified, and **Install all** gets every one. Right-click an installed model to remove it. **Add a model** accepts any GGUF file or link, so only add files you trust, and pick the matching prompt format. Bigger models answer better but need more graphics memory.",
    ),
    (
        "UNCENSORED MODELS",
        "Models marked **Uncensored** have had their refusals removed. The app adds no content filter of its own, in Chat or Agent mode. Approvals exist only to protect your files. Check these models' answers with extra care.",
    ),
];

/// The parts of the Guide that fit a question about the app, or nothing.
pub fn help(question: &str) -> String {
    let asked = question.to_lowercase();
    let about = [
        "emancipated",
        "freebird",
        "this app",
        "the app",
        "incognito",
        "agent mode",
    ];
    if !about.iter().any(|a| asked.contains(a)) {
        return String::new();
    }
    let asked = words(&asked);
    let score = |(name, body): &(&str, &str)| {
        let (name, body) = (words(name), body.to_lowercase());
        let hit = |w: &&String| w.len() > 3 && body.contains(w.as_str());
        let named = asked.iter().filter(|w| name.contains(w)).count();
        named * 4 + asked.iter().filter(hit).count()
    };
    let mut parts: Vec<_> = GUIDE.iter().map(|g| (score(g), g)).collect();
    parts.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    let mut out = "\n\n(From the app's guide, in case I am asking about it:".to_string();
    for (_, (name, body)) in parts.into_iter().take(3).filter(|(s, _)| *s > 0) {
        out.push_str(&format!("\n{name}: {}", body.replace("**", "")));
    }
    out.push(')');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn helps_only_with_the_app() {
        assert!(help("How does Freebird learn new skills?").contains("It learns."));
        assert!(help("What is incognito for in this app?").contains("sunglasses"));
        assert!(help("How do tides work?").is_empty());
    }
}
