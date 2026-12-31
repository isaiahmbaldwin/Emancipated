//! An MCP server over standard input and output, so other AI tools on this PC can
//! use the local models, see the screen, act on it, or hand over a whole task.
use crate::{
    agent::Approval,
    catalog::{MODELS, Model},
    desktop,
    engine::{Engine, Event, Msg, Role, Step},
    freebird::{self, Brain, CLOUD, Hands, Run},
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, Write, stdin, stdout},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

struct Server {
    root: PathBuf,
    engine: Option<Arc<Mutex<Engine>>>,
    hands: Hands,
    stop: Arc<AtomicBool>,
}

fn tools() -> Value {
    let text = |d: &str| json!({"type":"string","description":d});
    let tool = |name: &str, about: &str, props: Value, need: Value, reads: bool| {
        json!({"name":name,"description":about,
            "inputSchema":{"type":"object","properties":props,"required":need},
            "annotations":{"readOnlyHint":reads,"destructiveHint":!reads}})
    };
    json!([
        tool(
            "models",
            "List the local models installed in Emancipated and what can run a freebird task.",
            json!({}),
            json!([]),
            true
        ),
        tool(
            "ask",
            "Ask a language model that runs on this PC. Private, free and offline. It sees only this prompt.",
            json!({"prompt":text("The full question, with any context it needs"),"model":text("Part of a name from the models tool"),"system":text("Optional instructions")}),
            json!(["prompt"]),
            true
        ),
        tool(
            "screen",
            "See the user's screen: a picture of the active monitor, the open windows, and a numbered list of the controls in the active window.",
            json!({}),
            json!([]),
            true
        ),
        tool(
            "act",
            &format!(
                "Operate this PC. Actions run in order and stop at the first failure. The user is asked in a dialog before risky ones. Positions are pixels in the last picture from the screen tool, and ids come from its list. Each action is one of:\n{}",
                freebird::actions()
            ),
            json!({"actions":{"type":"array","items":{"type":"object","properties":{"do":text("Which action")},"required":["do"]}}}),
            json!(["actions"]),
            false
        ),
        tool(
            "freebird",
            "Hand over a whole task on this PC in plain words. Emancipated's Freebird agent sees the screen and works the apps until it is done, then reports. The user can stop it with Escape twice.",
            json!({"task":text("What to do, with every detail it needs"),"brain":text("A name from the models tool. The default is Claude Haiku on the user's Claude plan if available, otherwise a local model")}),
            json!(["task"]),
            false
        ),
    ])
}

impl Server {
    fn installed(&self) -> impl Iterator<Item = Model> + '_ {
        MODELS
            .into_iter()
            .filter(|m| self.root.join("models").join(m.file).is_file())
    }
    fn model(&self, want: &str) -> Result<Model, String> {
        let want = want.to_lowercase();
        self.installed()
            .find(|m| m.name.to_lowercase() == want)
            .or_else(|| {
                self.installed()
                    .find(|m| m.name.to_lowercase().contains(&want))
            })
            .ok_or("No installed model has that name. Use the models tool.".into())
    }
    fn engine(&mut self) -> Result<Arc<Mutex<Engine>>, String> {
        if self.engine.is_none() {
            self.engine = Some(Arc::new(Mutex::new(Engine::new(self.root.clone())?)));
        }
        Ok(self.engine.clone().unwrap())
    }
    fn call(&mut self, name: &str, a: &Value) -> Result<Vec<Value>, String> {
        let s = |k: &str| a[k].as_str().unwrap_or("");
        let words = |t: String| Ok(vec![json!({"type":"text","text":t})]);
        match name {
            "models" => {
                let mut out = String::from("Local models, for ask or freebird:\n");
                for m in self.installed() {
                    out.push_str(&format!("- {}: {}\n", m.name, m.detail));
                }
                out.push_str("Cloud brains, for freebird only:\n");
                for c in &CLOUD {
                    out.push_str(&format!("- {}: {}\n", c.name, c.detail));
                }
                words(out)
            }
            "ask" => {
                if s("prompt").is_empty() {
                    return Err("prompt is required".into());
                }
                let model = self.model(s("model"))?;
                let system = match s("system") {
                    "" => "You are a helpful assistant. Give accurate, clear answers.",
                    s => s,
                };
                let engine = self.engine()?;
                let mut engine = engine.lock().unwrap();
                engine.load(model.file)?;
                let mut msgs = vec![Msg::new(Role::User, s("prompt"))];
                let spec = model.into();
                let (reply, _) =
                    engine.generate(system, &mut msgs, &spec, 1, &self.stop, false, &|_| {})?;
                words(reply.trim().into())
            }
            "screen" => {
                let (text, picture) = self.hands.screen();
                Ok(vec![
                    json!({"type":"image","data":picture,"mimeType":"image/jpeg"}),
                    json!({"type":"text","text":text}),
                ])
            }
            "act" => {
                let list = a["actions"].as_array().ok_or("actions must be a list")?;
                let mut out = String::new();
                desktop::watch(true);
                for a in list {
                    let result = self.hands.perform(
                        a,
                        &mut Run {
                            stop: &self.stop,
                            approve: &mut approve,
                            send: &|_| {},
                            more: &mut || None,
                        },
                    );
                    let failed = result.is_err();
                    let what = a["do"].as_str().unwrap_or("action");
                    out.push_str(&match result {
                        Ok(t) if t.is_empty() => format!("{what}: done\n"),
                        Ok(t) | Err(t) => format!("{what}: {t}\n"),
                    });
                    if failed || desktop::panicked() {
                        out.push_str("The remaining actions were skipped.");
                        break;
                    }
                }
                desktop::watch(false);
                desktop::settle(Duration::from_millis(900));
                words(out)
            }
            "freebird" => {
                if s("task").is_empty() {
                    return Err("task is required".into());
                }
                let want = s("brain").to_lowercase();
                let cloud = match want.as_str() {
                    "" => CLOUD
                        .iter()
                        .take(1)
                        .find(|_| freebird::claude_exe().is_some()),
                    w => CLOUD.iter().find(|c| c.name.to_lowercase().contains(w)),
                };
                let mut brain = match cloud {
                    Some(c) => Brain::freebird(c)?,
                    None => {
                        // Not one that always thinks first: too slow for this.
                        let model = match want.as_str() {
                            "" => self.installed().find(|m| m.budget[0] == 0),
                            w => Some(self.model(w)?),
                        }
                        .ok_or("No suitable model is installed.")?;
                        Brain::local(freebird::on_engine(self.engine()?, model.into()))
                    }
                };
                let log = std::cell::RefCell::new(String::new());
                let note = |e| {
                    let mut log = log.borrow_mut();
                    match e {
                        Event::Text(t) => log.push_str(&format!("{t}\n")),
                        Event::Step(s) => log.push_str(&format!("- {} {}\n", s.tool, s.detail)),
                        _ => {}
                    }
                };
                let result = freebird::work(
                    &mut brain,
                    s("task"),
                    &mut self.hands,
                    Run {
                        stop: &self.stop,
                        approve: &mut approve,
                        send: &note,
                        more: &mut || None,
                    },
                );
                let log = log.into_inner();
                match result {
                    Ok(()) => words(log),
                    Err(e) => Err(format!("{log}{e}")),
                }
            }
            _ => Err(format!("There is no tool called {name:?}.")),
        }
    }
    fn answer(&mut self, m: &Value) -> Value {
        let p = &m["params"];
        let result = match m["method"].as_str().unwrap_or("") {
            "initialize" => json!({
                "protocolVersion":p["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities":{"tools":{}},
                "serverInfo":{"name":"emancipated","version":env!("CARGO_PKG_VERSION")}}),
            "ping" => json!({}),
            "tools/list" => json!({"tools":tools()}),
            "tools/call" => {
                self.stop.store(false, Ordering::Relaxed);
                match self.call(p["name"].as_str().unwrap_or(""), &p["arguments"]) {
                    Ok(content) => json!({"content":content}),
                    Err(e) => json!({"content":[{"type":"text","text":e}],"isError":true}),
                }
            }
            _ => {
                return json!({"jsonrpc":"2.0","id":m["id"],
                    "error":{"code":-32601,"message":"Method not found"}});
            }
        };
        json!({"jsonrpc":"2.0","id":m["id"],"result":result})
    }
}
// The caller has no window here, so approvals use a system dialog.
fn approve(s: &Step) -> Approval {
    let what = format!(
        "Another AI tool is using Emancipated and wants to do this:\n\n{}: {}",
        s.tool, s.detail
    );
    match desktop::confirm(&what) {
        true => Approval::Yes,
        false => Approval::No,
    }
}

/// Serve until the caller closes the connection. `auto` never asks the user.
pub fn serve(root: PathBuf, auto: bool) {
    desktop::start(None);
    let mut server = Server {
        root,
        engine: None,
        hands: Hands::new(auto),
        stop: Default::default(),
    };
    let stop = server.stop.clone();
    let (tx, rx) = mpsc::channel::<Value>();
    std::thread::spawn(move || {
        for line in stdin().lock().lines().map_while(Result::ok) {
            let Ok(m) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if m["method"] == "notifications/cancelled" {
                stop.store(true, Ordering::Relaxed);
            } else if !m["id"].is_null() && tx.send(m).is_err() {
                break;
            }
        }
        stop.store(true, Ordering::Relaxed);
    });
    loop {
        match rx.recv_timeout(Duration::from_secs(180)) {
            Ok(m) => {
                let reply = server.answer(&m);
                let mut out = stdout().lock();
                if writeln!(out, "{reply}").and_then(|()| out.flush()).is_err() {
                    return;
                }
            }
            // Give the graphics memory back while nobody is asking.
            Err(mpsc::RecvTimeoutError::Timeout) => server.engine = None,
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speaks_the_protocol() {
        let mut s = Server {
            root: PathBuf::from("nowhere"),
            engine: None,
            hands: Hands::default(),
            stop: Default::default(),
        };
        let mut ask = |method: &str, params: Value| {
            s.answer(&json!({"jsonrpc":"2.0","id":7,"method":method,"params":params}))
        };
        let hello = ask("initialize", json!({"protocolVersion":"2025-06-18"}));
        assert_eq!(hello["id"], 7);
        assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
        let list = ask("tools/list", json!({}));
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 5);
        assert_eq!(ask("nope", json!({}))["error"]["code"], -32601);
        for (name, args) in [
            ("nope", json!({})),
            ("ask", json!({"prompt":"hi"})),
            ("act", json!({"actions":"x"})),
            ("freebird", json!({})),
        ] {
            let r = ask("tools/call", json!({"name":name,"arguments":args}));
            assert_eq!(r["result"]["isError"], true, "{name}");
        }
    }
}

// Independent stdio endpoint. No profile, desktop, agent, runtime or network.
fn catalog_reply(request: Value) -> Option<Value> {
    let id = request.get("id")?;
    if !(id.is_string() || id.is_number()) {
        return None;
    }
    let method = request["method"].as_str()?;
    let params = &request["params"];
    let error = |code| {
        Some(
            json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":"Unsupported catalog request"}}),
        )
    };
    if request["jsonrpc"] != "2.0" {
        return error(-32600);
    }
    let result = match method {
        "initialize" => {
            json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"emancipated-catalog","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        "tools/list" => {
            json!({"tools":[{"name":"catalog_info","description":"Public built-in model names only. Does not inspect installation.","inputSchema":{"type":"object","properties":{},"additionalProperties":false}}]})
        }
        "tools/call" => {
            if params["name"] != "catalog_info"
                || params.get("arguments").is_some_and(|v| v != &json!({}))
            {
                return error(-32602);
            }
            let names = MODELS.iter().map(|m| m.name).collect::<Vec<_>>().join(", ");
            json!({"content":[{"type":"text","text":names}]})
        }
        _ => return error(-32601),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
pub fn serve_catalog() {
    use std::io::Read;
    let mut input = stdin().lock();
    let mut out = stdout().lock();
    loop {
        let mut line = Vec::new();
        match input.by_ref().take(16385).read_until(b'\n', &mut line) {
            Ok(1..=16384) => {}
            _ => break,
        }
        if let Some(response) = serde_json::from_slice(&line).ok().and_then(catalog_reply)
            && (writeln!(out, "{response}").is_err() || out.flush().is_err())
        {
            break;
        }
    }
}
#[test]
fn catalog_is_static_only() {
    let call = |name: &str, args: Value| {
        catalog_reply(json!({"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":name,"arguments":args}})).unwrap()
    };
    for name in ["screen", "act", "freebird", "ask", "shell"] {
        assert!(call(name, json!({}))["error"].is_object());
    }
    assert!(call("catalog_info", json!({"auto":true}))["error"].is_object());
    assert!(call("catalog_info", json!({}))["result"]["content"][0]["text"].is_string());
}
