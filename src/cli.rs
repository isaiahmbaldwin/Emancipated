//! Emancipated CLI: a local, offline-capable agent that drives this PC.
//!
//! It runs the same bundled models as the desktop app, in-process, and can run
//! shell commands in a working directory it can change, read and write files,
//! search the web, and fetch URLs. Tools run after you approve them unless you
//! start it in auto mode (--yolo) or type `/auto on`.
//! This is a power tool: in auto mode a small local model can run destructive
//! commands with no confirmation. Use it on code and machines you own.
use emancipated::agent::{self, Approval, Session};
use emancipated::catalog::{MODELS, Model};
use emancipated::engine::{Engine, Event, Msg, Role, Step, cap};
use std::io::{Write, stdin, stdout};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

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
                     emancipated-cli mcp [--auto]   MCP server for other AI tools\n\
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
fn choose_model(root: &Path, want: Option<&str>) -> Option<Model> {
    let present = |file: &str| root.join("models").join(file).is_file();
    if let Some(w) = want {
        let w = w.to_lowercase();
        return MODELS
            .into_iter()
            .find(|m| m.name.to_lowercase().contains(&w) && present(m.file));
    }
    // Default order: uncensored Qwen3, uncensored coder, Foundation-Sec, then any.
    let order = [7usize, 8, 9, 1, 3, 0, 2, 4];
    order
        .into_iter()
        .chain(0..MODELS.len())
        .map(|i| MODELS[i])
        .find(|m| present(m.file))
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

fn show(e: Event) {
    match e {
        Event::Text(t) => {
            print!("\x1b[90m{t}\x1b[0m");
            let _ = stdout().flush();
        }
        Event::Step(_) => println!(),
        Event::Result(r) => {
            let preview = r.lines().take(6).collect::<Vec<_>>().join("\n");
            println!(
                "\x1b[90m  └ {} chars\n{}\x1b[0m",
                r.len(),
                cap(preview, 500)
            );
        }
        _ => {}
    }
}

fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("mcp-catalog")) {
        if std::env::args_os().len() != 2 {
            std::process::exit(2)
        }
        return emancipated::mcp::serve_catalog();
    }
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        // For other AI tools: speaks MCP on standard input and output.
        let auto = std::env::args().any(|a| a == "--auto");
        return emancipated::mcp::serve(find_root(), auto);
    }
    let args = parse_args();
    let root = find_root();
    let Some(mut model) = choose_model(&root, args.model.as_deref()) else {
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
    let backend = match engine.load(model.file) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Could not load {model}: {e}");
            std::process::exit(1);
        }
    };
    let mut session = Session {
        cwd: std::env::current_dir().unwrap_or_else(|_| root.clone()),
        auto: args.auto,
        memory: String::new(),
    };
    println!(
        "Emancipated CLI  ·  {model}  ·  {backend}  ·  {} mode\n\
         Tools: run, read, write, list, cd, search, web. {}\n\
         Working in: {}\n\
         Commands: /auto on|off  /model <name>  /models  /reset  /exit\n",
        if session.auto {
            "AUTO (no prompts)"
        } else {
            "confirm"
        },
        if session.auto {
            "Running without confirmation."
        } else {
            "You approve each action."
        },
        session.cwd.display()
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
                session.auto = true;
                println!("(auto mode on — tools run without asking)");
                continue;
            }
            "/auto off" => {
                session.auto = false;
                println!("(confirm mode on)");
                continue;
            }
            cmd if cmd.starts_with("/model ") => {
                let want = cmd[7..].trim();
                match choose_model(&root, Some(want)) {
                    Some(m) => match engine.load(m.file) {
                        Ok(_) => {
                            model = m;
                            println!("(switched to {m})");
                        }
                        Err(e) => println!("(could not load {m}: {e})"),
                    },
                    None => println!("(no installed model matches '{want}')"),
                }
                continue;
            }
            _ => {}
        }

        msgs.push(Msg::new(Role::User, user));
        let mut approve = |step: &Step| {
            println!("\n  ┌─ approve ─ {}: {}", step.tool, step.detail);
            match ask("  └─ [y]es / [n]o / [a]lways: ").as_str() {
                "a" | "A" | "always" => Approval::Always,
                "y" | "Y" | "yes" | "" => Approval::Yes,
                _ => Approval::No,
            }
        };
        if let Err(e) = agent::run(
            &mut |system, msgs, send| {
                engine.generate(system, msgs, &model.into(), 1, &stop, true, send)
            },
            &mut session,
            &mut msgs,
            &stop,
            &mut approve,
            &show,
        ) {
            print!("({e})");
        }
        println!();

        if oneshot {
            break;
        }
    }
}
