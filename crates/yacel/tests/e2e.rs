//! Runs the real program on small crates with known faults.

use std::path::{Path, PathBuf};
use std::process::Command;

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
    assert_eq!((code, out.as_str()), (0, "no Rust code changed since HEAD\n"));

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
#[cfg(not(windows))] pub fn os(x: i32) -> i32 { x + 1 }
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
