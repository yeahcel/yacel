//! Runs the real program on small crates with known faults.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sh(dir: &Path, cmd: &str, args: &[&str]) -> String {
    let out = Command::new(cmd).args(args).current_dir(dir).output().unwrap();
    assert!(out.status.success(), "{cmd} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

impl Project {
    fn new(name: &str, lib: &str) -> Project {
        let dir = std::env::temp_dir().join(format!("yacel-e2e-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let p = Project(dir);
        p.write("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n");
        p.write(".gitignore", "/target\n");
        p.write("src/lib.rs", lib);
        sh(&p.0, "cargo", &["generate-lockfile"]);
        sh(&p.0, "git", &["init", "-q"]);
        sh(&p.0, "git", &["add", "-A"]);
        sh(&p.0, "git", &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "base"]);
        p
    }
    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.0.join(file), text).unwrap();
    }
    fn edit(&self, from: &str, to: &str) {
        let s = std::fs::read_to_string(self.0.join("src/lib.rs")).unwrap();
        assert_eq!(s.matches(from).count(), 1, "{from}");
        self.write("src/lib.rs", &s.replace(from, to));
    }
    /// Exit code and output.
    fn yacel(&self, args: &[&str]) -> (i32, String) {
        let before = sh(&self.0, "git", &["status", "--porcelain"]);
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_yacel"));
        let out = cmd.args(args).current_dir(&self.0).env_remove("CARGO_TARGET_DIR").output().unwrap();
        if !args.contains(&"--fix") {
            assert_eq!(before, sh(&self.0, "git", &["status", "--porcelain"]), "the user's files were touched");
        }
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        (out.status.code().unwrap(), text)
    }
}

/// The lines about one function.
fn about<'a>(out: &'a str, name: &str) -> &'a str {
    let at = out.lines().find(|l| l.starts_with(&format!("{name} src/"))).unwrap_or_else(|| panic!("no {name} in:\n{out}"));
    let from = at.as_ptr() as usize - out.as_ptr() as usize;
    let rest = &out[from + at.len() + 1..];
    let end = rest.match_indices('\n').find(|(i, _)| !rest[i + 1..].starts_with(' ')).map_or(rest.len(), |(i, _)| i);
    &rest[..end]
}

const SHOP: &str = r#"
use std::collections::HashMap;
pub const LIMIT: i64 = 100;
#[derive(Clone)]
pub struct Line { pub sku: String, pub qty: i64 }
pub fn total(lines: &[Line], prices: &HashMap<String, i64>) -> Result<i64, String> {
    let mut sum = 0i64;
    for l in lines {
        if l.qty <= 0 { return Err(l.sku.clone()); }
        sum += prices.get(&l.sku).ok_or("unknown")? * l.qty;
    }
    Ok(sum)
}
pub fn shipping(total: i64) -> i64 { if total >= LIMIT { 0 } else { 15 } }
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() { out.push(c) } else if !out.ends_with('-') { out.push('-') }
    }
    out
}
pub fn digits(mut n: u32) -> u32 { let mut d = 1; while n >= 10 { n /= 10; d += 1; } d }
pub fn names(p: &HashMap<String, i64>) -> Vec<String> { let mut v: Vec<String> = p.keys().cloned().collect(); v.sort(); v }
pub fn wipe(dir: &str) -> bool { std::fs::remove_dir_all(dir).is_ok() }
pub struct Stack { items: Vec<u8>, cap: usize }
impl Stack {
    pub fn new(cap: usize) -> Option<Stack> { if cap == 0 { None } else { Some(Stack { items: vec![], cap }) } }
    pub fn push(&mut self, x: u8) -> bool { if self.items.len() >= self.cap { return false; } self.items.push(x); true }
    pub fn free(&self) -> usize { self.cap - self.items.len() }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adds_up() {
        let l = Line { sku: "a".into(), qty: 2 };
        assert_eq!(total(&[l.clone(), l], &HashMap::from([("a".to_string(), 5)])), Ok(20));
    }
    #[test]
    fn ships() { assert_eq!(shipping(5), 15); assert_eq!(shipping(500), 0); }
    #[test]
    fn frees() { let mut s = Stack::new(2).unwrap(); s.push(1); assert_eq!(s.free(), 1); }
}
"#;

#[test]
fn diff_tells_changed_behaviour_from_refactoring() {
    let p = Project::new("diff", SHOP);
    p.edit("l.qty <= 0", "l.qty < 0");
    p.edit("LIMIT: i64 = 100", "LIMIT: i64 = 90");
    p.edit(
        "if c.is_ascii_alphanumeric() { out.push(c) } else if !out.ends_with('-') { out.push('-') }",
        "match c { c if c.is_ascii_alphanumeric() => out.push(c), _ if out.ends_with('-') => {} _ => out.push('-') }",
    );
    p.edit("while n >= 10 { n /= 10; d += 1; }", "while n != 0 { if n >= 10 { n /= 10; d += 1 } else if n != 7 { break } }");
    p.edit("v.sort(); v", "v");
    p.edit("remove_dir_all(dir).is_ok()", "remove_dir_all(dir).is_err()");
    p.edit("self.items.len() >= self.cap", "self.items.len() > self.cap");
    let (code, out) = p.yacel(&["diff"]);
    assert_eq!(code, 1, "{out}");
    assert!(about(&out, "total").contains("DIFFERS") && about(&out, "total").contains("qty: 0"), "{out}");
    assert!(about(&out, "shipping").contains("DIFFERS"), "a changed constant must be followed: {out}");
    assert!(about(&out, "slug").contains("same on 1000"), "{out}");
    assert!(about(&out, "digits").contains("runs forever") && about(&out, "digits").contains("n=7"), "{out}");
    assert!(about(&out, "names").contains("DIFFERS") || about(&out, "names").contains("different result on every run"), "{out}");
    assert!(about(&out, "wipe").contains("NOT COMPARED: reaches `std::fs::remove_dir_all`"), "{out}");
    assert!(about(&out, "Stack::push").contains("DIFFERS"), "{out}");
    // `free` did not change, and the caller of nothing is not mentioned.
    assert!(!out.contains("Stack::free"), "{out}");

    // Undoing the edit must give "same" again: both copies are really rebuilt.
    p.write("Cargo.toml", &std::fs::read_to_string(p.0.join("Cargo.toml")).unwrap().replace("0.1.0", "0.2.0"));
    p.write("src/lib.rs", SHOP);
    p.edit("l.qty <= 0", "l.qty < 1");
    let (code, out) = p.yacel(&["diff"]);
    assert_eq!((code, about(&out, "total").contains("same on 1000")), (0, true), "{out}");
}

#[test]
fn strength_names_the_missing_test() {
    let p = Project::new("strength", SHOP);
    let (code, out) = p.yacel(&["strength", "total", "shipping", "wipe"]);
    assert_eq!(code, 1, "{out}");
    assert!(about(&out, "total").contains("`l.qty <= 0` -> `l.qty < 0`") && about(&out, "total").contains("qty: 0"), "{out}");
    assert!(about(&out, "shipping").contains("`total >= LIMIT` -> `total > LIMIT`") && about(&out, "shipping").contains("total=100"), "{out}");
    assert!(about(&out, "wipe").contains("NOT MEASURED"), "{out}");

    p.edit("assert_eq!(shipping(500), 0);", "assert_eq!(shipping(100), 0); assert_eq!(shipping(99), 15);");
    let (code, out) = p.yacel(&["strength", "shipping"]);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn verify_reports_every_stage() {
    let p = Project::new("verify", SHOP);
    let (code, out) = p.yacel(&["verify"]);
    assert!(code == 0 && out.starts_with("no Rust code changed since HEAD"), "{out}");

    // Common in libraries, and no reason to stop.
    std::fs::create_dir(p.0.join("benches")).unwrap();
    p.write("benches/speed.rs", "#![feature(test)]\nextern crate test;\n#[bench]\nfn b(b: &mut test::Bencher) { b.iter(|| 1) }\n");

    // Tests stay green although the behaviour changed; a removed test is pointed out.
    p.edit("l.qty <= 0", "l.qty < 0");
    p.edit("    #[test]\n    fn frees() { let mut s = Stack::new(2).unwrap(); s.push(1); assert_eq!(s.free(), 1); }\n", "");
    let (code, out) = p.yacel(&["verify"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("compile ok") && out.contains("tests 2 passed, 0 failed") && out.contains("DIFFERS"), "{out}");
    assert!(out.contains("TEST REMOVED  src/lib.rs::tests::frees"), "{out}");

    p.edit("Ok(sum)", "Ok(sum + 1)");
    let (code, out) = p.yacel(&["verify"]);
    assert!(code == 1 && out.contains("TEST FAILED  tests::adds_up") && out.contains("Ok(21)"), "{out}");

    p.edit("Ok(sum + 1)", "Ok(sum + \"1\")");
    let (code, out) = p.yacel(&["verify"]);
    assert!(code == 1 && out.contains("E0277 src/lib.rs:"), "{out}");
}

#[test]
fn check_fixes_only_what_is_certain() {
    let p = Project::new("check", "pub fn f(v: &Vec<i32>) -> usize { let unused = 1; v.len() }\npub fn g(x: Option<i32>) -> i32 { match x { Some(v) -> v, None => 0 } }\n");
    let (code, out) = p.yacel(&["check", "--fix"]);
    let text = std::fs::read_to_string(p.0.join("src/lib.rs")).unwrap();
    assert!(text.contains("let unused = 1"), "a warning must not be silenced: {text}");
    assert!(code == 1 || text.contains("Some(v) => v"), "{out}");

    let (_, out) = p.yacel(&["outline"]);
    assert!(out.contains("pub fn f(v: &Vec<i32>) -> usize") || code == 1, "{out}");
}

#[test]
fn what_cannot_be_seen_is_reported() {
    let p = Project::new("unseen", "macro_rules! hide { ($($t:tt)*) => { $($t)* } }\nhide! { mod secret; pub use secret::two; }\n");
    p.write("src/secret.rs", "pub fn two() -> i32 { 2 }\n");
    sh(&p.0, "git", &["add", "-A"]);
    sh(&p.0, "git", &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "more"]);
    p.write("src/secret.rs", "pub fn two() -> i32 { 3 }\n");
    let (_, out) = p.yacel(&["diff"]);
    assert!(out.contains("NOT VERIFIED  src/secret.rs"), "{out}");
    let (_, out) = p.yacel(&["outline"]);
    assert!(out.contains("not shown") && out.contains("src/secret.rs"), "{out}");
}

/// Shapes of code that need special care in generated checks. All must be compared, not skipped.
#[test]
fn unusual_code_is_really_compared() {
    let p = Project::new(
        "shapes",
        r#"
use std::{collections::BTreeMap, fmt, io::{self, Write}, path::{Path, PathBuf}};
pub enum Tree { Leaf(i32), Node(Box<Tree>, Box<Tree>) }
pub fn depth(t: &Tree) -> usize { match t { Tree::Leaf(_) => 1, Tree::Node(a, b) => 1 + depth(a).max(depth(b)) } }
pub struct Name<'a> { pub text: &'a str }
impl<'a> Name<'a> { pub fn first(&self) -> &'a str { self.text.split(' ').next().unwrap_or("") } }
impl fmt::Display for Name<'_> { fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "<{}>", self.text) } }
pub fn biggest<T: PartialOrd + Copy>(v: &[T]) -> Option<T> { let mut b = *v.first()?; for x in v { if *x > b { b = *x } } Some(b) }
pub fn evens(it: impl Iterator<Item = u32>) -> Vec<u32> { it.filter(|x| x % 2 == 0).collect() }
pub fn upto(n: u8) -> impl Iterator<Item = u8> { 0..n }
pub struct Grid<const N: usize> { pub cells: [u8; N] }
impl<const N: usize> Grid<N> { pub fn sum(&self) -> u32 { self.cells.iter().map(|c| *c as u32).sum() } }
pub fn save(w: &mut impl Write, x: &BTreeMap<String, u8>) -> io::Result<()> { for (k, v) in x { writeln!(w, "{k}={v}")?; } Ok(()) }
pub fn backup(p: &Path) -> PathBuf { p.with_extension("bak") }
#[cfg(any(unix, windows))] pub fn os(x: i32) -> i32 { x + 1 }
pub fn swap(v: &mut Vec<i32>) { v.reverse(); }
pub mod inner { type Res<T> = Result<T, super::Bad>; pub fn half(x: i32) -> Res<i32> { if x % 2 == 0 { Ok(x / 2) } else { Err(super::Bad(x)) } } }
#[derive(Debug)] pub struct Bad(i32);
pub struct Countdown(pub u8);
impl Iterator for Countdown { type Item = u8; fn next(&mut self) -> Option<u8> { self.0 = self.0.checked_sub(1)?; Some(self.0) } }
"#,
    );
    let (code, out) = p.yacel(&["diff", "src/"]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("NOT COMPARED"), "{out}");
    assert_eq!(out.matches("same on").count(), 13, "{out}");
}

#[test]
fn library_code_is_really_compared() {
    let p = Project::new(
        "library",
        r#"
use std::{borrow::Cow, collections::{hash_map::RandomState, HashMap,}, hash::{BuildHasher, Hash}, path::Path,};
macro_rules! larger { ($a:expr, $b:expr) => { if $a > $b { $a } else { $b } } }
macro_rules! spare { () => { 1 } }
pub struct Bag<K, V, S = RandomState> { items: HashMap<K, V, S> }
impl<K: Hash + Eq, V> Bag<K, V> { pub fn new() -> Self { Bag { items: HashMap::new() } } }
impl<K: Hash + Eq, V, S: BuildHasher> Bag<K, V, S> {
    pub fn put(&mut self, k: K, v: V) -> Option<V> { self.items.insert(k, v) }
    pub fn size(&self) -> usize { self.items.len() }
}
pub trait Shape { type Unit; fn area(&self) -> Self::Unit; }
pub mod square { pub struct Square(pub i16); impl super::Shape for Square { type Unit = i64; fn area(&self) -> i64 { i64::from(self.0).pow(2) } } }
pub fn first<S: Shape>(s: &[S], other: S::Unit) -> S::Unit { s.first().map_or(other, |s| s.area()) }
pub fn top(a: i32, b: i32) -> i32 { larger!(a, b) }
pub fn trim(s: Cow<'_, str>) -> String { s.trim().to_string() }
pub fn ext(p: impl AsRef<Path>) -> bool { p.as_ref().extension().is_some() }
#[cfg(target_os = "none")] pub fn elsewhere() -> u8 { 1 }
#[cfg(not(target_os = "none"))] pub fn elsewhere() -> u8 { 2 }
#[cfg(test)] use tests::helper;
#[cfg(test)] pub fn uses_helper() -> u8 { helper() }
#[cfg(test)] mod tests {
    pub fn helper() -> u8 { 1 }
}
"#,
    );
    // A file or folder stands for everything in it.
    for name in ["src", "./src/", "lib.rs"] {
        let (code, out) = p.yacel(&["diff", name]);
        assert_eq!(code, 0, "{out}");
        assert!(!out.contains("NOT COMPARED"), "{out}");
        assert_eq!(out.matches("same on").count(), 9, "{name}: {out}");
    }
    // Changes that no comparison can show are named.
    p.edit("{ () => { 1 } }", "{ () => { 2 } }");
    p.edit("elsewhere() -> u8 { 1 }", "elsewhere() -> u8 { 3 }");
    p.edit("if $a > $b", "if $a < $b");
    let (code, out) = p.yacel(&["diff"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("top ") && out.contains("DIFFERS"), "{out}");
    assert!(out.contains("NOT VERIFIED  macro spare! src/lib.rs:4 "), "{out}");
    assert!(out.contains("NOT VERIFIED  src/lib.rs:17  changed, but this code is not compiled on this machine"), "{out}");
}

#[test]
fn line_endings_are_not_changes() {
    let p = Project::new(
        "endings",
        "pub fn lines(n: u8) -> usize { include_str!(\"data.txt\").len() + n as usize }\npub fn text(n: u8) -> String { format!(\"a\nb{n}\") }\n",
    );
    p.write("src/data.txt", "one\ntwo\n");
    sh(&p.0, "git", &["add", "-A"]);
    sh(&p.0, "git", &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "data"]);
    // Now git writes files as it does on Windows by default.
    sh(&p.0, "git", &["config", "core.autocrlf", "true"]);
    let (code, out) = p.yacel(&["verify"]);
    assert!(code == 0 && out.starts_with("no Rust code changed since HEAD"), "{out}");
    let (code, out) = p.yacel(&["diff", "src/"]);
    assert_eq!((code, out.matches("same on").count()), (0, 2), "{out}");
    p.edit("a\nb{n}", "a\nc{n}");
    let (code, out) = p.yacel(&["diff"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.starts_with("text src/") && !out.contains("lines src/") && !out.contains("NOT VERIFIED"), "{out}");
}

#[test]
fn the_right_package_of_a_workspace_is_compared() {
    let p = Project::new("workspace", "pub fn f(x: u8) -> u8 { x / 2 }\n");
    std::fs::create_dir_all(p.0.join("other/src")).unwrap();
    p.write("Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\nmembers = [\"other\"]\ndefault-members = [\"other\"]\n");
    p.write("other/Cargo.toml", "[package]\nname = \"other\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    p.write("other/src/lib.rs", "pub fn g(x: u8) -> u8 { x / 3 }\n");
    sh(&p.0, "cargo", &["generate-lockfile"]);
    let (code, out) = p.yacel(&["diff", "f"]);
    assert_eq!((code, out.contains("f src/lib.rs:1\n  same on 1000 inputs")), (0, true), "{out}");
}

const LOOPS: &str = "pub fn f(x: u32) -> u32 { x + 1 }\n#[test]\nfn fine() { assert_eq!(f(1), 2) }\n#[test]\nfn never_ends() { let mut x = f(0); while x != 0 { x = std::hint::black_box(1) } }\n";

/// Programs still working in the project. Only Linux tells.
fn leftovers(p: &Project) -> Vec<String> {
    let dir = p.0.canonicalize().unwrap();
    let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    all.filter(|e| std::fs::read_link(e.path().join("cwd")).is_ok_and(|c| c.starts_with(&dir)))
        .map(|e| std::fs::read_to_string(e.path().join("cmdline")).unwrap_or_default().replace('\0', " "))
        .filter(|c| !c.is_empty())
        .collect()
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(60), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_test_that_never_ends_is_reported() {
    let p = Project::new("hang", LOOPS);
    p.edit("x + 1", "1 + x");
    let (code, out) = p.yacel(&["verify", "--hang", "3", "--budget", "3"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("TEST HANGS") && out.contains("tests 1 passed, 1 failed") && out.contains("same on 1000"), "{out}");
    assert_eq!(leftovers(&p), [""; 0]);
}

struct Client {
    server: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
}

impl Client {
    fn start(p: &Project, args: &[&str]) -> Client {
        // Started elsewhere on purpose: the project is named by the environment.
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_yacel"));
        cmd.arg("mcp").args(args).current_dir(std::env::temp_dir()).env("CLAUDE_PROJECT_DIR", &p.0).env_remove("CARGO_TARGET_DIR");
        let mut server = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        Client { to: server.stdin.take(), from: BufReader::new(server.stdout.take().unwrap()), server }
    }
    fn send(&mut self, m: Value) {
        writeln!(self.to.as_mut().unwrap(), "{m}").unwrap();
    }
    fn next(&mut self) -> Value {
        let mut l = String::new();
        self.from.read_line(&mut l).unwrap();
        serde_json::from_str(&l).unwrap_or_else(|e| panic!("{e}: {l:?}"))
    }
    fn ask(&mut self, m: Value) -> Value {
        let id = m["id"].clone();
        self.send(m);
        let r = self.next();
        assert_eq!((&r["jsonrpc"], &r["id"]), (&json!("2.0"), &id), "{r}");
        r
    }
    fn greet(&mut self) {
        let r = self.ask(json!({"jsonrpc": "2.0", "id": "hi", "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}}));
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18", "{r}");
        assert!(r["result"]["capabilities"]["tools"].is_object() && r["result"]["instructions"].as_str().unwrap().len() < 4096, "{r}");
        self.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    }
    /// Text of the answer and whether it is marked as an error.
    fn call(&mut self, tool: &str, args: Value) -> (String, bool) {
        let r = self.ask(json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": tool, "arguments": args}}));
        assert_eq!(r["result"]["content"][0]["type"], "text", "{r}");
        (r["result"]["content"][0]["text"].as_str().unwrap().to_string(), r["result"]["isError"] == true)
    }
}

#[test]
fn the_first_comparison_is_prepared_only_where_the_project_was_built() {
    let p = Project::new("warm", "pub fn half(x: u8) -> u8 { x / 2 }\n#[test]\nfn halves() { assert_eq!(half(4), 2) }\n");
    let (code, out) = p.yacel(&["warm"]);
    assert_eq!((code, p.0.join("target/yacel").exists()), (0, false), "{out}");

    let mut cmd = Command::new("cargo");
    assert!(cmd.args(["test", "--no-run"]).current_dir(&p.0).env_remove("CARGO_TARGET_DIR").output().unwrap().status.success());
    let mut c = Client::start(&p, &[]);
    c.greet();
    wait_until("nothing was prepared", || p.0.join("target/yacel/old.build").exists());
    p.edit("x / 2", "x / 3");
    let (text, failed) = c.call("verify", json!({}));
    assert!(!failed && about(&text, "half").contains("DIFFERS") && text.contains("TEST FAILED  halves"), "{text}");
}

#[test]
fn agents_can_call_it_the_older_way() {
    let p = Project::new("mcp-old", SHOP);
    p.edit("l.qty <= 0", "l.qty < 0");
    let mut c = Client::start(&p, &[]);
    c.greet();
    let r = c.ask(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
    let names: Vec<&str> = r["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(names, ["verify", "check", "diff", "strength", "outline"]);
    assert!(r["result"].get("resultType").is_none(), "newer field sent to an older client: {r}");

    let (text, failed) = c.call("verify", json!({}));
    assert!(!failed && text.contains("tests 3 passed, 0 failed") && about(&text, "total").contains("DIFFERS"), "{text}");
    let (text, failed) = c.call("diff", json!({"names": ["shipping"]}));
    assert!(!failed && about(&text, "shipping").contains("same on 1000"), "{text}");
    let (text, _) = c.call("outline", json!({"target": "Stack"}));
    assert!(text.contains("pub fn push(&mut self, x: u8) -> bool") && !text.contains("shipping"), "{text}");

    // Mistakes are explained to the model instead of ending the conversation.
    for (args, says) in [
        (json!({"names": ["--pure"]}), "cannot be"),
        (json!({"pure": "std"}), "it takes names, base, package, dir"),
        (json!({"dir": ".."}), "must be a folder inside"),
        (json!({"dir": "missing"}), "must be a folder inside"),
        (json!({"base": "nope"}), "unknown git revision `nope`"),
    ] {
        let (text, failed) = c.call("diff", args);
        assert!(failed && text.contains(says), "{text}");
    }
    let r = c.ask(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "rm"}}));
    assert_eq!(r["error"]["code"], -32602, "{r}");
    assert_eq!(c.ask(json!({"jsonrpc": "2.0", "id": 3, "method": "ping"}))["result"], json!({}));
    assert_eq!(c.ask(json!({"jsonrpc": "2.0", "id": 4, "method": "prompts/list"}))["error"]["code"], -32601);
    c.to = None;
    assert!(c.server.wait().unwrap().success());
}

#[test]
fn agents_can_call_it_the_newer_way() {
    let p = Project::new("mcp-new", SHOP);
    let mut c = Client::start(&p, &[]);
    let meta = |v: &str| json!({"io.modelcontextprotocol/protocolVersion": v, "io.modelcontextprotocol/clientCapabilities": {}});
    let r = c.ask(json!({"jsonrpc": "2.0", "id": "d", "method": "server/discover", "params": {"_meta": meta("2026-07-28")}}));
    assert_eq!(r["result"]["supportedVersions"], json!(["2026-07-28"]), "{r}");
    let r = c.ask(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {"_meta": meta("2026-07-28")}}));
    assert!(r["result"]["resultType"] == "complete" && r["result"]["ttlMs"].is_u64() && r["result"]["cacheScope"] == "public", "{r}");
    let r = c.ask(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"_meta": meta("2026-07-28"), "name": "verify", "arguments": {}}}));
    assert!(r["result"]["resultType"] == "complete" && r["result"]["isError"] == false, "{r}");
    assert!(r["result"]["content"][0]["text"].as_str().unwrap().starts_with("no Rust code changed"), "{r}");

    let r = c.ask(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list", "params": {"_meta": meta("2099-01-01")}}));
    assert_eq!((&r["error"]["code"], &r["error"]["data"]["supported"]), (&json!(-32022), &json!(["2026-07-28"])), "{r}");
    assert_eq!(c.ask(json!({"jsonrpc": "2.0", "id": 4, "method": "tools/list"}))["error"]["code"], -32602);
    writeln!(c.to.as_mut().unwrap(), "{{broken").unwrap();
    assert_eq!(c.next()["error"]["code"], -32700);
    c.to = None;
    assert!(c.server.wait().unwrap().success());
}

#[test]
fn cancelled_calls_leave_nothing_running() {
    let p = Project::new("mcp-cancel", LOOPS);
    p.edit("x + 1", "1 + x");
    let mut c = Client::start(&p, &[]);
    c.greet();
    let verify = |id: u32| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": "verify", "arguments": {}, "_meta": {"progressToken": "t"}}});
    let looping = |p: &Project| leftovers(p).iter().any(|l| l.contains("/deps/") || l.contains("/out/"));
    c.send(verify(1));
    let mut last = 0;
    for _ in 0..2 {
        let m = c.next();
        assert!(m["method"] == "notifications/progress" && m["params"]["progressToken"] == "t", "{m}");
        assert!(m["params"]["progress"].as_u64().unwrap() > last, "{m}");
        last = m["params"]["progress"].as_u64().unwrap();
    }
    if cfg!(target_os = "linux") {
        wait_until("the endless test never started", || looping(&p));
    }
    c.send(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 1}}));
    wait_until("still running after cancel", || leftovers(&p).is_empty());

    // The server still works, and the cancelled call is never answered.
    c.send(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "outline"}}));
    let m = std::iter::repeat_with(|| c.next()).find(|m| m["method"].is_null()).unwrap();
    assert!(m["id"] == 2 && m["result"]["content"][0]["text"].as_str().unwrap().contains("pub fn f"), "{m}");

    // Leaving in the middle of a call also cleans up.
    c.send(verify(3));
    if cfg!(target_os = "linux") {
        wait_until("the endless test never started", || looping(&p));
    }
    c.to = None;
    assert!(c.server.wait().unwrap().success());
    wait_until("still running after the client left", || leftovers(&p).is_empty());
}
