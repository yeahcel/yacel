//! Model Context Protocol server on stdin and stdout, so that agents can call `yacel` as a tool.
//!
//! Every call runs this program again as a child process. That keeps stdout free for the
//! protocol, lets a call be cancelled together with everything it started, and keeps the
//! server alive whatever happens to the call.
//!
//! Two generations of the protocol are in use: up to 2025-11-25 a connection starts with
//! `initialize`; since 2026-07-28 every request carries its own version instead.

use crate::project::{canon, kill_tree};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const MODERN: &str = "2026-07-28";
const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
/// Longest answer in characters, about 10,000 tokens.
const LIMIT: usize = 30_000;

const INSTRUCTIONS: &str = "\
Checks for Rust code. After editing Rust code call `verify` before you report the work as done.
- DIFFERS: old and new version disagree on the input shown. Decide whether the task asked for that; if not, fix the code.
- unnoticed: a fault that no test catches. Turn the input shown into a test.
- NOT COMPARED, NOT MEASURED, NOT VERIFIED: nobody checked this. Say so in your summary, or check it another way.
- `same on N inputs` is evidence, not proof.
Use `check` while the code does not compile yet, and `outline` before opening a large file.
If much is skipped because of a dependency, tell the user that they can vouch for it by adding `--pure CRATE` to this server's command.";

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    List,
    Flag,
    Number,
}

/// Name, option it stands for (empty: a plain argument), type, description.
type Param = (&'static str, &'static str, Kind, &'static str);

const NAMES: Param = ("names", "", Kind::List, "Functions like `total` or `Cart::total`, or paths like `src/cart.rs`. Default: all that changed since base");
const BASE: Param = ("base", "--base", Kind::Text, "Git revision to compare with. Default HEAD; if you already committed, name an earlier one");
const BUDGET: Param = ("budget", "--budget", Kind::Number, "Seconds to spend on deliberate faults. Default 60");
const PACKAGE: Param = ("package", "-p", Kind::Text, "Only this package of the workspace");
const DIR: Param = ("dir", "-C", Kind::Text, "Folder inside the project to work in, such as a git worktree");
const FIX: Param = ("fix", "--fix", Kind::Flag, "Also apply the corrections rustc is certain of");
const TARGET: Param = ("target", "", Kind::Text, "File, folder or name. Default: the whole crate");
const PUBLIC: Param = ("public", "--pub", Kind::Flag, "Only public items");

struct Tool {
    name: &'static str,
    about: &'static str,
    params: &'static [Param],
    /// Whether it leaves everything alone, and whether it might do damage. The project's own
    /// tests can do anything, and `strength` runs them against faulty code.
    read_only: bool,
    destructive: bool,
}

const TOOLS: [Tool; 5] = [
    Tool {
        name: "verify",
        about: "Call after editing Rust code. Compiles, runs the tests, shows on which inputs changed functions now behave differently, and which faults no test would notice.",
        params: &[BASE, BUDGET, PACKAGE, DIR],
        read_only: false,
        destructive: true,
    },
    Tool {
        name: "check",
        about: "Compiler errors and warnings, compact, with suggested fixes. Faster than verify.",
        params: &[FIX, PACKAGE, DIR],
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "diff",
        about: "Runs the old and new version of functions on the same generated inputs and shows where they differ.",
        params: &[NAMES, BASE, PACKAGE, DIR],
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "strength",
        about: "Breaks functions on purpose and lists the faults no test notices, with inputs to turn into tests.",
        params: &[NAMES, BASE, BUDGET, PACKAGE, DIR],
        read_only: false,
        destructive: true,
    },
    Tool {
        name: "outline",
        about: "Signatures and types with line numbers, without bodies. A small fraction of the source.",
        params: &[TARGET, PUBLIC, PACKAGE, DIR],
        read_only: true,
        destructive: false,
    },
];

impl Tool {
    fn describe(&self) -> Value {
        let props: Map<String, Value> = self.params.iter().map(|(name, _, kind, about)| {
            let mut p = match kind {
                Kind::Text => json!({"type": "string"}),
                Kind::List => json!({"type": "array", "items": {"type": "string"}}),
                Kind::Flag => json!({"type": "boolean"}),
                Kind::Number => json!({"type": "integer", "minimum": 0}),
            };
            p["description"] = json!(about);
            (name.to_string(), p)
        }).collect();
        json!({
            "name": self.name,
            "description": self.about,
            "inputSchema": {"type": "object", "properties": props, "additionalProperties": false},
            "annotations": {"readOnlyHint": self.read_only, "destructiveHint": self.destructive, "openWorldHint": self.destructive},
            // Claude Code: offer the tool directly instead of behind a search. All five are small.
            "_meta": {"anthropic/alwaysLoad": true},
        })
    }

    /// Command line for a call, without `dir`, which is returned separately.
    fn command(&self, args: &Map<String, Value>) -> Result<(Vec<String>, Option<String>), String> {
        let (mut options, mut plain, mut dir) = (vec![self.name.to_string()], vec![], None);
        // A value must never be read as an option: some options switch safety checks off.
        let text = |name: &str, v: &Value| match v.as_str() {
            Some(s) if s.starts_with('-') || s.is_empty() => Err(format!("`{name}` cannot be `{s}`")),
            Some(s) => Ok(s.to_string()),
            None => Err(format!("`{name}` must be text")),
        };
        for (key, v) in args.iter().filter(|(_, v)| !v.is_null()) {
            let Some((name, flag, kind, _)) = self.params.iter().find(|p| p.0 == key) else {
                let known: Vec<&str> = self.params.iter().map(|p| p.0).collect();
                return Err(format!("`{}` has no argument `{key}`; it takes {}", self.name, known.join(", ")));
            };
            match kind {
                Kind::Flag => match v.as_bool() {
                    Some(true) => options.push(flag.to_string()),
                    Some(false) => {}
                    None => return Err(format!("`{name}` must be true or false")),
                },
                Kind::Number => {
                    let n = v.as_u64().ok_or(format!("`{name}` must be a whole number"))?;
                    options.extend([flag.to_string(), n.to_string()]);
                }
                Kind::List => {
                    let one = std::slice::from_ref(v);
                    for x in v.as_array().map_or(one, |l| l) {
                        plain.push(text(name, x)?);
                    }
                }
                Kind::Text if *name == "dir" => dir = Some(text(name, v)?),
                Kind::Text if flag.is_empty() => plain.push(text(name, v)?),
                Kind::Text => options.extend([flag.to_string(), text(name, v)?]),
            }
        }
        options.append(&mut plain);
        Ok((options, dir))
    }
}

/// Keeps whole entries, which start with an unindented line. The most important come first.
fn shorten(text: &str) -> String {
    if text.chars().count() <= LIMIT {
        return text.to_string();
    }
    let (mut end, mut at, mut used) = (0, 0, 0);
    for line in text.split_inclusive('\n') {
        if !line.starts_with(' ') {
            end = at;
        }
        used += line.chars().count();
        if used > LIMIT {
            break;
        }
        at += line.len();
    }
    let end = if end == 0 { at } else { end };
    let rest = text[end..].lines().filter(|l| !l.starts_with(' ')).count();
    format!("{}CUT: {rest} more entries. Ask for fewer functions or one package.\n", &text[..end])
}

#[derive(Default)]
struct Call {
    cancelled: AtomicBool,
    child: Mutex<Option<Child>>,
}

fn hold<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Call {
    fn cancel(&self) {
        self.cancelled.store(true, SeqCst);
        if let Some(c) = &*hold(&self.child) {
            kill_tree(c.id());
        }
    }
}

struct Server {
    exe: PathBuf,
    root: PathBuf,
    /// Options the user gave the server; they apply to every call.
    options: Vec<String>,
    budget: u64,
    calls: Mutex<HashMap<String, Arc<Call>>>,
}

fn send(message: &Value) {
    let mut out = std::io::stdout().lock();
    // If nobody listens any more, stdin ends too and the server stops.
    let _ = writeln!(out, "{message}").and_then(|()| out.flush());
}

fn collect(from: Option<impl Read + Send + 'static>) -> (Arc<Mutex<Vec<u8>>>, std::thread::JoinHandle<()>) {
    let text = Arc::new(Mutex::new(vec![]));
    let copy = text.clone();
    let reader = std::thread::spawn(move || {
        let (Some(mut from), mut buf) = (from, [0; 8192]) else { return };
        while let Ok(n @ 1..) = from.read(&mut buf) {
            hold(&copy).extend_from_slice(&buf[..n]);
        }
    });
    (text, reader)
}

impl Server {
    /// Text for the agent and whether the call failed. `None` if it was cancelled.
    fn run(&self, tool: &Tool, args: &Map<String, Value>, token: &Value, call: &Call) -> Option<(String, bool)> {
        let (mut line, dir) = match tool.command(args) {
            Ok(x) => x,
            Err(e) => return Some((e, true)),
        };
        let cwd = canon(&self.root.join(dir.unwrap_or_default()));
        if !cwd.is_dir() || !cwd.starts_with(&self.root) {
            return Some((format!("`dir` must be a folder inside {}", self.root.display()), true));
        }
        let has = |line: &[String], o: &str| line.iter().any(|x| x == o);
        let mut options = self.options.clone();
        if tool.params.contains(&BUDGET) && !has(&line, "--budget") {
            options.extend(["--budget".into(), self.budget.to_string()]);
        }
        if tool.name == "outline" {
            options.extend(["--limit".into(), LIMIT.to_string()]);
        }
        line.splice(1..1, options);

        let mut cmd = Command::new(&self.exe);
        cmd.args(&line).current_dir(&cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let ((out, a), (err, b)) = {
            let mut slot = hold(&call.child);
            if call.cancelled.load(SeqCst) {
                return None;
            }
            match cmd.spawn() {
                Ok(mut c) => {
                    let pipes = (collect(c.stdout.take()), collect(c.stderr.take()));
                    *slot = Some(c);
                    pipes
                }
                Err(e) => return Some((format!("cannot run {}: {e}", self.exe.display()), true)),
            }
        };
        let (start, mut told) = (Instant::now(), 0);
        let status = loop {
            {
                let mut slot = hold(&call.child);
                let done = slot.as_mut().map(Child::try_wait);
                if !matches!(done, Some(Ok(None))) {
                    *slot = None;
                    break done.and_then(Result::ok).flatten();
                }
            }
            let secs = start.elapsed().as_secs();
            if !token.is_null() && secs >= told + 2 {
                told = secs;
                let so_far = String::from_utf8_lossy(&hold(&out)).into_owned();
                let stage = so_far.lines().rfind(|l| !l.starts_with(' ')).unwrap_or("working");
                send(&json!({"jsonrpc": "2.0", "method": "notifications/progress",
                    "params": {"progressToken": token, "progress": secs, "message": format!("{secs} s, {stage}")}}));
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        if call.cancelled.load(SeqCst) {
            return None;
        }
        let _ = (a.join(), b.join());
        let text = |b: &Mutex<Vec<u8>>| String::from_utf8_lossy(&hold(b)).trim_end().to_string();
        let (out, err) = (text(&out), text(&err));
        let failed = !matches!(status.and_then(|s| s.code()), Some(0 | 1));
        let mut all = if failed { format!("{out}\n{err}").trim().to_string() } else { out };
        if failed && all.contains("could not find `Cargo.toml`") {
            all += "\nPass the folder of the Rust project as `dir`.";
        }
        if all.is_empty() {
            all = if failed { "yacel stopped unexpectedly".into() } else { "nothing to show".into() };
        }
        Some((shorten(&all), failed))
    }

    /// Answers one message. `greeted` tells whether the client opened with `initialize`.
    fn handle(self: &Arc<Self>, m: Value, greeted: &mut bool) {
        let (id, params) = (m["id"].clone(), &m["params"]);
        let fail = |code: i64, message: String, data: Value| {
            let mut e = json!({"code": code, "message": message});
            if !data.is_null() {
                e["data"] = data;
            }
            send(&json!({"jsonrpc": "2.0", "id": id, "error": e}));
        };
        let Some(method) = m["method"].as_str() else {
            // Without a method it is an answer, and this server never asks anything.
            if m.get("result").is_none() && m.get("error").is_none() {
                fail(-32600, "not a JSON-RPC request".into(), Value::Null);
            }
            return;
        };
        if id.is_null() {
            if method == "notifications/cancelled" {
                let call = hold(&self.calls).get(&params["requestId"].to_string()).cloned();
                if let Some(c) = call {
                    // On its own thread, because ending a process tree takes a moment.
                    std::thread::spawn(move || c.cancel());
                }
            }
            return;
        }
        let meta = &params["_meta"];
        let modern = match meta[VERSION_KEY].as_str() {
            Some(MODERN) if meta[CAPABILITIES_KEY].is_object() => true,
            Some(MODERN) => return fail(-32602, format!("missing _meta[\"{CAPABILITIES_KEY}\"]"), Value::Null),
            Some(v) => return fail(-32022, "Unsupported protocol version".into(), json!({"supported": [MODERN], "requested": v})),
            None if *greeted || matches!(method, "initialize" | "ping") => false,
            None => return fail(-32602, format!("missing _meta[\"{VERSION_KEY}\"]; older clients start with `initialize`"), Value::Null),
        };
        let info = json!({"name": "yacel", "version": env!("CARGO_PKG_VERSION")});
        let ok = {
            let (id, info) = (id.clone(), info.clone());
            move |mut result: Value| {
                if modern {
                    result["resultType"] = json!("complete");
                    result["_meta"] = json!({"io.modelcontextprotocol/serverInfo": info});
                }
                send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
            }
        };
        match method {
            "initialize" if !modern => {
                *greeted = true;
                let asked = params["protocolVersion"].as_str().unwrap_or_default();
                let version = LEGACY.iter().find(|v| **v == asked).unwrap_or(&LEGACY[0]);
                ok(json!({"protocolVersion": version, "capabilities": {"tools": {}}, "serverInfo": info, "instructions": INSTRUCTIONS}));
            }
            "ping" if !modern => ok(json!({})),
            "server/discover" if modern => ok(json!({
                "supportedVersions": [MODERN], "capabilities": {"tools": {}}, "instructions": INSTRUCTIONS,
                "ttlMs": 3_600_000, "cacheScope": "public",
            })),
            "tools/list" => {
                let mut r = json!({"tools": TOOLS.iter().map(Tool::describe).collect::<Vec<_>>()});
                if modern {
                    r["ttlMs"] = json!(3_600_000);
                    r["cacheScope"] = json!("public");
                }
                ok(r);
            }
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                let Some(tool) = TOOLS.iter().find(|t| t.name == name) else {
                    return fail(-32602, format!("Unknown tool: {name}"), Value::Null);
                };
                let args = match &params["arguments"] {
                    Value::Null => Map::new(),
                    Value::Object(o) => o.clone(),
                    _ => return fail(-32602, "`arguments` must be an object".into(), Value::Null),
                };
                let (call, key, token) = (Arc::new(Call::default()), id.to_string(), meta["progressToken"].clone());
                // Registered before the thread starts, so that no cancellation is missed.
                hold(&self.calls).insert(key.clone(), call.clone());
                let server = self.clone();
                std::thread::spawn(move || {
                    let answer = server.run(tool, &args, &token, &call);
                    hold(&server.calls).remove(&key);
                    if let Some((text, failed)) = answer {
                        ok(json!({"content": [{"type": "text", "text": text}], "isError": failed}));
                    }
                });
            }
            _ => fail(-32601, format!("Method not found: {method}"), Value::Null),
        }
    }
}

/// Starts the slow part of the first comparison early, with low priority. A call that comes
/// before it is ready waits for it, because it needs the same work done.
fn warm(server: &Server) -> Option<Child> {
    #[cfg(unix)]
    let mut cmd = Command::new("nice");
    #[cfg(unix)]
    cmd.args(["-n", "10"]).arg(&server.exe);
    #[cfg(not(unix))]
    let mut cmd = Command::new(&server.exe);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x4000); // below normal priority
    cmd.arg("warm").args(&server.options).current_dir(&server.root);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()
}

/// Serves until stdin ends. `root` is the only place calls may work in.
pub fn serve(root: PathBuf, options: Vec<String>, budget: u64) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let server = Arc::new(Server { exe, root: canon(&root), options, budget, calls: Default::default() });
    let warming = warm(&server);
    let (mut input, mut line, mut greeted) = (std::io::stdin().lock(), vec![], false);
    while input.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        if !line.trim_ascii().is_empty() {
            match serde_json::from_slice(&line) {
                Ok(Value::Array(batch)) => batch.into_iter().for_each(|m| server.handle(m, &mut greeted)),
                Ok(m) => server.handle(m, &mut greeted),
                Err(e) => send(&json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("Parse error: {e}")}})),
            }
        }
        line.clear();
    }
    let running: Vec<_> = hold(&server.calls).values().cloned().collect();
    running.iter().for_each(|c| c.cancel());
    if let Some(mut c) = warming {
        if let Ok(None) = c.try_wait() {
            kill_tree(c.id());
            let _ = c.wait();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(tool: &str, args: Value) -> Result<(Vec<String>, Option<String>), String> {
        TOOLS.iter().find(|t| t.name == tool).unwrap().command(args.as_object().unwrap())
    }

    #[test]
    fn arguments_become_a_command_line() {
        let (l, dir) = line("strength", json!({"names": ["a", "B::c"], "budget": 5, "base": "main", "dir": "sub", "package": null})).unwrap();
        assert_eq!(l.join(" "), "strength --base main --budget 5 a B::c");
        assert_eq!(dir.as_deref(), Some("sub"));
        assert_eq!(line("check", json!({"fix": false})).unwrap().0, ["check"]);
        // Models sometimes send one name instead of a list.
        assert_eq!(line("diff", json!({"names": "a"})).unwrap().0, ["diff", "a"]);
    }

    #[test]
    fn an_agent_cannot_pass_options() {
        for bad in [json!({"names": ["--pure", "std"]}), json!({"names": "--pure"}), json!({"base": "-C"}), json!({"pure": "std"}), json!({"dir": "-x"}), json!({"names": [1]})] {
            assert!(line("diff", bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn long_answers_keep_whole_entries() {
        let entry = format!("f src/lib.rs:1\n  {}\n", "ü".repeat(1000));
        let text = entry.repeat(100);
        let short = shorten(&text);
        assert!(short.chars().count() <= LIMIT + 100);
        let kept = short.matches("f src").count();
        assert_eq!(short, format!("{}CUT: {} more entries. Ask for fewer functions or one package.\n", entry.repeat(kept), 100 - kept));
        assert_eq!(shorten(&entry), entry);
        assert!(shorten(&"x".repeat(LIMIT + 1)).starts_with("CUT"));
    }
}
