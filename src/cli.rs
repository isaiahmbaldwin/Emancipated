//! Emancipated CLI: a local, offline-capable agent that drives this PC.
//!
//! It runs the same bundled models as the desktop app, in-process, and can run
//! shell commands in a working directory it can change, read and write files,
//! search the web, and fetch URLs. Tools run after you approve them unless you
//! start it in auto mode (--yolo) or type `/auto on`.
//! This is a power tool: in auto mode a small local model can run destructive
//! commands with no confirmation. Use it on code and machines you own.
use emancipated::catalog::MODELS;
use emancipated::engine::Engine;
use std::io::{Write, stdin, stdout};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

fn system_prompt(cwd: &Path) -> String {
    format!(
        "You are Emancipated, an autonomous coding and system agent running locally on the \
user's own Windows PC. You help with programming, reviewing the user's code, searching the \
web, and operating their computer. You have real tools and must use them to inspect, act and \
verify instead of guessing or assuming. Work in small steps and keep going until the task is \
done. The current working directory is {cwd}; relative paths resolve against it.

To use a tool, reply with EXACTLY one tool call and nothing else:
<tool_call>{{\"name\":\"<tool>\",\"arguments\":{{...}}}}</tool_call>
Tools:
- run: {{\"command\":\"<shell>\"}}    run a Windows cmd command in the working directory and read its output
- read: {{\"path\":\"<file>\"}}       read a text file
- write: {{\"path\":\"<file>\",\"content\":\"<text>\"}}  create or overwrite a file
- list: {{\"path\":\"<dir>\"}}        list a directory (use \".\" for the working directory)
- cd: {{\"path\":\"<dir>\"}}          change the working directory
- search: {{\"query\":\"<text>\"}}    search the web and get result titles and links
- web: {{\"url\":\"<https url>\"}}    fetch a web page or file over the internet

Call one tool per step and wait for its <tool_response> before the next. Chain tools to finish \
multi-step tasks (e.g. search, then web, then write). When the task is complete, reply to the \
user in plain text with no tool call. Be concise.",
        cwd = cwd.display()
    )
}

struct Args {
    model: Option<String>,
    auto: bool,
    once: Option<String>,
}
fn parse_args() -> Args {
    let mut a = Args {
        model: None,
        auto: false,
        once: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--yolo" | "--auto" => a.auto = true,
            "--confirm" => a.auto = false,
            "-m" | "--model" => a.model = it.next(),
            "-p" | "--prompt" => a.once = it.next(),
            "-h" | "--help" => {
                println!(
                    "emancipated-cli [--model <name>] [--yolo] [--prompt <text>]\n\
                     Local agent. --yolo runs tools without asking; default asks first.\n\
                     In a session: /auto on|off, /model <name>, /models, /reset, /exit"
                );
                std::process::exit(0);
            }
            other if a.once.is_none() && !other.starts_with('-') => a.once = Some(other.into()),
            _ => {}
        }
    }
    a
}

// The installed layout puts runtime/ and models/ next to the executable; in a
// dev build they sit in the crate root two levels up from target/release.
fn find_root() -> PathBuf {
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
    root
}

// Pick a bundled model whose GGUF is present. Prefers an uncensored one.
fn choose_model(root: &Path, want: Option<&str>) -> Option<(String, String)> {
    let present = |file: &str| root.join("models").join(file).is_file();
    if let Some(w) = want {
        let w = w.to_lowercase();
        if let Some(m) = MODELS
            .iter()
            .find(|m| m.name.to_lowercase().contains(&w) && present(m.file))
        {
            return Some((m.name.into(), m.file.into()));
        }
        return None;
    }
    // Default order: uncensored Qwen3, uncensored coder, Foundation-Sec, then any.
    let order = [7usize, 8, 9, 1, 3, 0, 2, 4];
    order
        .into_iter()
        .chain(0..MODELS.len())
        .map(|i| MODELS[i])
        .find(|m| present(m.file))
        .map(|m| (m.name.into(), m.file.into()))
}

#[derive(Clone)]
struct Msg {
    role: &'static str,
    content: String,
}
fn chatml(system: &str, msgs: &[Msg]) -> String {
    let mut p = format!("<|im_start|>system\n{system}<|im_end|>\n");
    for m in msgs {
        p.push_str(&format!(
            "<|im_start|>{}\n{}<|im_end|>\n",
            m.role, m.content
        ));
    }
    p.push_str("<|im_start|>assistant\n");
    p
}
// Keep the system turn plus the most recent messages under a rough budget so the
// prompt fits the 8k context. Drops the oldest exchanges first.
fn trim(msgs: &mut Vec<Msg>) {
    let budget = 18000;
    while msgs.len() > 2 && msgs.iter().map(|m| m.content.len()).sum::<usize>() > budget {
        msgs.remove(0);
    }
}

// Models phrase tool calls differently, so try several shapes: an explicit
// <tool_call> block, a fenced ```json block, or the first {...} object. Accept
// only objects that carry both "name" and "arguments" to avoid false hits.
fn parse_tool(text: &str) -> Option<serde_json::Value> {
    let mut bodies: Vec<&str> = Vec::new();
    if let (Some(a), Some(b)) = (text.find("<tool_call>"), text.find("</tool_call>"))
        && b > a
    {
        bodies.push(&text[a + 11..b]);
    }
    if let Some(a) = text.find("```") {
        let rest = &text[a + 3..];
        if let Some(b) = rest.find("```") {
            bodies.push(
                rest[..b]
                    .trim_start()
                    .strip_prefix("json")
                    .unwrap_or(&rest[..b]),
            );
        }
    }
    if let (Some(a), Some(b)) = (text.find('{'), text.rfind('}'))
        && b > a
    {
        bodies.push(&text[a..=b]);
    }
    for body in bodies {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(body.trim())
            && v.get("name").and_then(|n| n.as_str()).is_some()
            && v.get("arguments").is_some()
        {
            return Some(v);
        }
    }
    None
}

fn cap(mut s: String, n: usize) -> String {
    if s.len() > n {
        s.truncate(n);
        s.push_str("\n…[truncated]");
    }
    s
}
fn ask(prompt: &str) -> String {
    print!("{prompt}");
    let _ = stdout().flush();
    let mut line = String::new();
    if stdin().read_line(&mut line).is_err() {
        return "n".into();
    }
    line.trim().to_string()
}

fn resolve(cwd: &Path, p: &str) -> PathBuf {
    let pb = Path::new(p);
    if pb.is_absolute() {
        pb.to_path_buf()
    } else {
        cwd.join(pb)
    }
}
fn urlencode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                o.push(b as char)
            }
            b' ' => o.push('+'),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}
fn curl(args: &[&str]) -> Result<String, String> {
    let out = Command::new(r"C:\Windows\System32\curl.exe")
        .arg("-q")
        .args(args)
        .output()
        .map_err(|e| format!("curl error: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(format!(
            "request failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}
// DuckDuckGo's official Instant Answer JSON API (no key, meant for programmatic
// use). It returns an abstract plus related topics with links, which is enough
// for the agent to answer or to pick a URL for the `web` tool.
fn ddg_search(query: &str) -> String {
    let url = format!(
        "https://api.duckduckgo.com/?q={}&format=json&no_html=1&skip_disambig=1&t=emancipated",
        urlencode(query)
    );
    let body = match curl(&[
        "--silent",
        "--show-error",
        "--location",
        "--max-time",
        "30",
        &url,
    ]) {
        Ok(b) => b,
        Err(e) => return e,
    };
    let v: serde_json::Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => return format!("search parse error: {e}"),
    };
    let mut out = String::new();
    for key in ["AbstractText", "Answer", "Definition"] {
        if let Some(s) = v[key].as_str().filter(|s| !s.is_empty()) {
            out.push_str(s);
            out.push('\n');
            let link = v["AbstractURL"].as_str().or(v["DefinitionURL"].as_str());
            if let Some(u) = link.filter(|s| !s.is_empty()) {
                out.push_str(&format!("  {u}\n"));
            }
            out.push('\n');
            break;
        }
    }
    // RelatedTopics / Results are arrays that may nest a "Topics" array.
    fn walk(val: &serde_json::Value, out: &mut String, n: &mut usize) {
        if *n >= 8 {
            return;
        }
        if let Some(arr) = val.as_array() {
            for it in arr {
                walk(it, out, n);
            }
        } else if let Some(topics) = val.get("Topics") {
            walk(topics, out, n);
        } else if let Some(text) = val.get("Text").and_then(|t| t.as_str()) {
            let link = val.get("FirstURL").and_then(|u| u.as_str()).unwrap_or("");
            *n += 1;
            out.push_str(&format!("{}. {text}\n   {link}\n", *n));
        }
    }
    let mut n = 0;
    walk(&v["Results"], &mut out, &mut n);
    walk(&v["RelatedTopics"], &mut out, &mut n);
    if out.trim().is_empty() {
        "No instant results. Use the web tool with a specific https URL to read a page.".into()
    } else {
        cap(out, 4000)
    }
}

// Returns the tool result, or None if the user declined.
fn run_tool(
    name: &str,
    args: &serde_json::Value,
    auto: &mut bool,
    cwd: &mut PathBuf,
) -> Option<String> {
    let arg = |k: &str| {
        args.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    // Actions that change the machine or reach the network ask first.
    let needs_ok = matches!(name, "run" | "write" | "web" | "search");
    if needs_ok && !*auto {
        let what = match name {
            "run" => format!("run command:  {}", arg("command")),
            "write" => format!("write file:   {}", resolve(cwd, &arg("path")).display()),
            "web" => format!("fetch url:    {}", arg("url")),
            "search" => format!("web search:   {}", arg("query")),
            _ => name.into(),
        };
        println!("\n  ┌─ approve ─ {what}");
        match ask("  └─ [y]es / [n]o / [a]lways: ").as_str() {
            "a" | "A" | "always" => *auto = true,
            "y" | "Y" | "yes" | "" => {}
            _ => return None,
        }
    }
    Some(match name {
        "run" => {
            let out = Command::new("cmd")
                .args(["/C", &arg("command")])
                .current_dir(&*cwd)
                .output();
            match out {
                Ok(o) => {
                    let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
                    s.push_str(&String::from_utf8_lossy(&o.stderr));
                    if s.trim().is_empty() {
                        s = format!("(no output, exit {})", o.status.code().unwrap_or(-1));
                    }
                    cap(s, 6000)
                }
                Err(e) => format!("failed to start: {e}"),
            }
        }
        "read" => match std::fs::read_to_string(resolve(cwd, &arg("path"))) {
            Ok(s) => cap(s, 6000),
            Err(e) => format!("read error: {e}"),
        },
        "write" => {
            let path = resolve(cwd, &arg("path"));
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            match std::fs::write(&path, arg("content")) {
                Ok(()) => format!("wrote {} bytes to {}", arg("content").len(), path.display()),
                Err(e) => format!("write error: {e}"),
            }
        }
        "list" => {
            let dir = arg("path");
            let dir = if dir.is_empty() { ".".into() } else { dir };
            match std::fs::read_dir(resolve(cwd, &dir)) {
                Ok(rd) => {
                    let mut names: Vec<String> = rd
                        .flatten()
                        .map(|e| {
                            let d = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                            format!(
                                "{}{}",
                                e.file_name().to_string_lossy(),
                                if d { "/" } else { "" }
                            )
                        })
                        .collect();
                    names.sort();
                    cap(names.join("\n"), 6000)
                }
                Err(e) => format!("list error: {e}"),
            }
        }
        "cd" => {
            let target = resolve(cwd, &arg("path"));
            if target.is_dir() {
                *cwd = std::fs::canonicalize(&target).unwrap_or(target);
                format!("working directory is now {}", cwd.display())
            } else {
                format!("not a directory: {}", target.display())
            }
        }
        "search" => ddg_search(&arg("query")),
        "web" => match curl(&[
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--max-time",
            "30",
            &arg("url"),
        ]) {
            Ok(body) => cap(body, 8000),
            Err(e) => e,
        },
        other => format!("unknown tool: {other}"),
    })
}

fn main() {
    let args = parse_args();
    let root = find_root();
    let Some((name, file)) = choose_model(&root, args.model.as_deref()) else {
        eprintln!(
            "No usable model found in {}\\models. Install one in the Emancipated app first, \
             or pass --model <name>.",
            root.display()
        );
        std::process::exit(1);
    };
    let mut engine = match Engine::new(root.clone()) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("Could not start the local runtime: {e}");
            std::process::exit(1);
        }
    };
    let backend = match engine.load(&file) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Could not load {name}: {e}");
            std::process::exit(1);
        }
    };
    let mut auto = args.auto;
    let mut cwd = std::env::current_dir().unwrap_or_else(|_| root.clone());
    println!(
        "Emancipated CLI  ·  {name}  ·  {backend}  ·  {} mode\n\
         Tools: run, read, write, list, cd, search, web. {}\n\
         Working in: {}\n\
         Commands: /auto on|off  /model <name>  /models  /reset  /exit\n",
        if auto { "AUTO (no prompts)" } else { "confirm" },
        if auto {
            "Running without confirmation."
        } else {
            "You approve each action."
        },
        cwd.display()
    );

    let stop = AtomicBool::new(false);
    let mut msgs: Vec<Msg> = Vec::new();
    let oneshot = args.once.is_some();
    loop {
        let user = match args.once.clone() {
            Some(p) => p,
            None => ask("\x1b[32m» \x1b[0m"),
        };
        let user = user.trim().to_string();
        if user.is_empty() && !oneshot {
            continue;
        }
        match user.as_str() {
            "/exit" | "/quit" => break,
            "/reset" => {
                msgs.clear();
                println!("(conversation cleared)");
                continue;
            }
            "/models" => {
                for m in MODELS {
                    let here = if root.join("models").join(m.file).is_file() {
                        "installed"
                    } else {
                        "-"
                    };
                    println!("  {:32} {}", m.name, here);
                }
                continue;
            }
            "/auto on" => {
                auto = true;
                println!("(auto mode on — tools run without asking)");
                continue;
            }
            "/auto off" => {
                auto = false;
                println!("(confirm mode on)");
                continue;
            }
            cmd if cmd.starts_with("/model ") => {
                let want = cmd[7..].trim();
                match choose_model(&root, Some(want)) {
                    Some((n, f)) => match engine.load(&f) {
                        Ok(_) => {
                            println!("(switched to {n})");
                        }
                        Err(e) => println!("(could not load {n}: {e})"),
                    },
                    None => println!("(no installed model matches '{want}')"),
                }
                continue;
            }
            _ => {}
        }

        msgs.push(Msg {
            role: "user",
            content: user,
        });

        // Agent loop: let the model call tools until it answers in plain text.
        for _ in 0..16 {
            trim(&mut msgs);
            let prompt = chatml(&system_prompt(&cwd), &msgs);
            let mut reply = String::new();
            print!("\x1b[90m");
            let _ = stdout().flush();
            let r = engine.complete(&prompt, 2048, &stop, |t| {
                print!("{t}");
                let _ = stdout().flush();
                reply.push_str(t);
            });
            println!("\x1b[0m");
            if let Err(e) = r {
                if e == "context" {
                    if msgs.len() > 2 {
                        msgs.drain(0..2);
                        continue;
                    }
                    println!("(the request is too large for the local context)");
                } else {
                    println!("(inference error: {e})");
                }
                break;
            }
            let reply = reply.trim().to_string();
            match parse_tool(&reply) {
                Some(call) => {
                    let tool = call["name"].as_str().unwrap_or("");
                    msgs.push(Msg {
                        role: "assistant",
                        content: reply.clone(),
                    });
                    match run_tool(tool, &call["arguments"], &mut auto, &mut cwd) {
                        Some(result) => {
                            let preview = result.lines().take(6).collect::<Vec<_>>().join("\n");
                            println!(
                                "\x1b[90m  └ {tool} → {} chars\x1b[0m\n\x1b[90m{}\x1b[0m",
                                result.len(),
                                cap(preview, 500)
                            );
                            msgs.push(Msg {
                                role: "user",
                                content: format!("<tool_response>\n{result}\n</tool_response>"),
                            });
                        }
                        None => {
                            println!("  (declined)");
                            msgs.push(Msg {
                                role: "user",
                                content:
                                    "<tool_response>\nUser declined this action.\n</tool_response>"
                                        .into(),
                            });
                        }
                    }
                }
                None => {
                    msgs.push(Msg {
                        role: "assistant",
                        content: reply,
                    });
                    break;
                }
            }
        }

        if oneshot {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tool_call_shapes() {
        for text in [
            r#"<tool_call>{"name":"run","arguments":{"command":"dir"}}</tool_call>"#,
            "```json\n{\"name\":\"run\",\"arguments\":{\"command\":\"dir\"}}\n```",
            "sure: {\"name\":\"run\",\"arguments\":{\"command\":\"dir\"}}",
        ] {
            let v = parse_tool(text).expect("should parse");
            assert_eq!(v["name"], "run");
            assert_eq!(v["arguments"]["command"], "dir");
        }
        // Plain prose and objects without both fields are not tool calls.
        assert!(parse_tool("the answer is 42").is_none());
        assert!(parse_tool(r#"{"name":"run"}"#).is_none());
    }

    #[test]
    fn encodes_query() {
        assert_eq!(urlencode("a b&c"), "a+b%26c");
        assert_eq!(urlencode("rust lang"), "rust+lang");
    }
}
