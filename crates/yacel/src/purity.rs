//! Finds crates that cannot affect anything outside their own process.
//!
//! Rust code reaches files, other processes or the network only through a few modules of `std`,
//! through foreign functions or through assembly. If none of these occurs in the source of a crate
//! and the same holds for everything it depends on, any of its functions may be run on random
//! input, however hard its code is to follow. Conditions that hold on this machine count only.

use crate::cfg::Cfg;
use crate::project::{cargo, slashes, Package, Repo};
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Methods of `Path` that look at the file system, and functions whose answer depends on where
/// the program runs, which differs between the old and the new copy.
const PATH_METHODS: &[&str] =
    &["exists", "try_exists", "is_file", "is_dir", "is_symlink", "metadata", "symlink_metadata", "read_dir", "read_link", "canonicalize"];
const PLACE: &[&str] = &["current_dir", "set_current_dir", "current_exe"];

struct Scan<'a> {
    cfg: &'a Cfg,
    found: Option<String>,
    names_path: bool,
    path_method: Option<String>,
    /// `std` and what the crate calls it besides.
    std: HashSet<String>,
}

/// The first thing in a crate that can reach outside, if any.
pub fn effect(entry: &Path, cfg: &Cfg) -> Option<String> {
    // Test code is never run by this tool on its own inputs.
    let cfg = cfg.without_test();
    let mut std = HashSet::from(["std".to_string()]);
    loop {
        let names = std.len();
        let mut s = Scan { cfg: &cfg, found: None, names_path: false, path_method: None, std };
        s.file(entry, entry.parent().unwrap_or(Path::new("")).to_path_buf());
        // Another name may have been used before it was introduced.
        if s.found.is_some() || s.std.len() == names {
            return s.found.or(s.path_method.filter(|_| s.names_path));
        }
        std = s.std;
    }
}

/// Is this part of `std` able to reach outside?
fn risky(path: &[String]) -> bool {
    let at = |i: usize| path.get(i).map(String::as_str).unwrap_or_default();
    match at(0) {
        "fs" | "*" | "self" | "" => true,
        "net" => !["IpAddr", "Ipv4Addr", "Ipv6Addr", "SocketAddr", "SocketAddrV4", "SocketAddrV6", "AddrParseError"].contains(&at(1)),
        "process" => !["abort", "exit", "id", "ExitCode", "Termination"].contains(&at(1)),
        "os" => at(1) != "raw" && at(2) != "ffi" && at(2) != "thread",
        "thread" => at(1) == "sleep" || at(1) == "*",
        "env" => PLACE.contains(&at(1)) || at(1) == "*",
        _ => false,
    }
}

impl Scan<'_> {
    fn file(&mut self, file: &Path, children: PathBuf) {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        // A script line at the top is not Rust; an inner attribute is.
        let text = if text.starts_with("#!") && !text.starts_with("#![") { text.split_once('\n').map_or("", |t| t.1) } else { text };
        match text.parse::<TokenStream>() {
            Ok(ts) => self.walk(ts, file, &children),
            Err(_) => self.found = Some(format!("{} cannot be read", file.display())),
        }
    }

    fn walk(&mut self, ts: TokenStream, file: &Path, children: &Path) {
        let tt: Vec<TokenTree> = ts.into_iter().collect();
        let punct = |i: usize, c: char| matches!(tt.get(i), Some(TokenTree::Punct(p)) if p.as_char() == c);
        let ident = |i: usize| match tt.get(i) {
            Some(TokenTree::Ident(x)) => x.to_string(),
            _ => String::new(),
        };
        let brace = |i: usize| matches!(tt.get(i), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace);
        let (mut i, mut path_attr) = (0, None);
        while i < tt.len() && self.found.is_none() {
            match &tt[i] {
                // `#[cfg(..)]`, `#![cfg(..)]`, `#[path = ".."]`
                TokenTree::Punct(p) if p.as_char() == '#' => {
                    let inner = punct(i + 1, '!');
                    let at = i + 1 + inner as usize;
                    if let Some(TokenTree::Group(g)) = tt.get(at).filter(|t| matches!(t, TokenTree::Group(g) if g.delimiter() == Delimiter::Bracket)) {
                        let a: Vec<TokenTree> = g.stream().into_iter().collect();
                        let name = a.first().map(ToString::to_string).unwrap_or_default();
                        if name == "path" {
                            path_attr = a.get(2).map(|l| l.to_string().trim_matches('"').to_string());
                        }
                        let off = name == "cfg" && matches!(a.get(1), Some(TokenTree::Group(c)) if self.cfg.eval(c.stream()) == Some(false));
                        if off && inner {
                            return;
                        }
                        i = if off { skip(&tt, at + 1) } else { at + 1 };
                        continue;
                    }
                }
                TokenTree::Group(g) => self.walk(g.stream(), file, children),
                TokenTree::Ident(id) => match id.to_string().as_str() {
                    "Path" | "PathBuf" => self.names_path = true,
                    "extern" => {
                        let at = i + 1 + matches!(tt.get(i + 1), Some(TokenTree::Literal(_))) as usize;
                        if brace(at) {
                            self.found = Some("declares foreign functions".into());
                        }
                    }
                    a @ ("asm" | "global_asm" | "naked_asm") if punct(i + 1, '!') => self.found = Some(format!("uses `{a}!`")),
                    "include" if punct(i + 1, '!') => {
                        let name = match tt.get(i + 2) {
                            Some(TokenTree::Group(g)) => g.stream().to_string(),
                            _ => String::new(),
                        };
                        let here = file.parent().unwrap_or(Path::new("")).join(name.trim_matches('"'));
                        if name.starts_with('"') && here.is_file() {
                            self.file(&here, children.to_path_buf());
                        } else if !(name.contains("OUT_DIR") && harmless_script(file)) {
                            self.found = Some("includes generated code".into());
                        }
                    }
                    "mod" if !ident(i + 1).is_empty() => {
                        let name = ident(i + 1).trim_start_matches("r#").to_string();
                        if let Some(TokenTree::Group(g)) = tt.get(i + 2) {
                            self.walk(g.stream(), file, &children.join(&name));
                            i += 2;
                        } else if punct(i + 2, ';') {
                            let (flat, nested) = (children.join(format!("{name}.rs")), children.join(&name).join("mod.rs"));
                            let given = path_attr.take().map(|p| file.parent().unwrap_or(Path::new("")).join(p));
                            match given {
                                Some(p) if p.is_file() => self.file(&p, p.parent().unwrap_or(Path::new("")).to_path_buf()),
                                _ if flat.is_file() => self.file(&flat, children.join(&name)),
                                _ if nested.is_file() => self.file(&nested, children.join(&name)),
                                // Inside a macro the file may only exist under a condition.
                                _ => {}
                            }
                        }
                    }
                    s if self.std.contains(s) && punct(i + 1, ':') && punct(i + 2, ':') => {
                        let mut all = vec![];
                        tree(&tt, i + 3, vec![], &mut all);
                        if let Some(p) = all.iter().find(|p| risky(p)) {
                            self.found = Some(format!("reaches `std::{}`", p.join("::")));
                        }
                    }
                    s if self.std.contains(s) && ident(i + 1) == "as" => drop(self.std.insert(ident(i + 2))),
                    x if i > 1 && punct(i - 1, ':') && punct(i - 2, ':') => {
                        if PLACE.contains(&x) || x == "sleep" && i > 2 && ident(i - 3) == "thread" {
                            self.found = Some(format!("calls `{x}`"));
                        } else if PATH_METHODS.contains(&x) && i > 2 && ident(i - 3).starts_with("Path") {
                            self.path_method = Some(format!("calls `Path::{x}`"));
                        }
                    }
                    x if i > 0 && punct(i - 1, '.') && PATH_METHODS.contains(&x) => self.path_method = Some(format!("calls `.{x}()`")),
                    _ => {}
                },
                _ => {}
            }
            i += 1;
        }
    }
}

/// Whether what the build script of this crate writes is plain enough to be judged by the text
/// in the script itself.
fn harmless_script(file: &Path) -> bool {
    let Some(root) = file.ancestors().skip(1).find(|d| d.join("Cargo.toml").is_file()) else { return false };
    let text = std::fs::read_to_string(root.join("build.rs")).unwrap_or_default();
    let Ok(ts) = text.parse::<TokenStream>() else { return false };
    let (mut names, mut literals) = (vec![], vec![]);
    words(ts, &mut names, &mut literals);
    // Text that comes from elsewhere, a program included, cannot be judged.
    let other = ["include_str", "include", "read_to_string", "read", "copy", "File", "generate", "mod", "extern", "asm"];
    let harmful = ["std::fs", "std::process", "std::net", "std::os", "std::thread", "std::{", "extern\"", "asm!"];
    !text.is_empty() && !names.iter().any(|w| other.contains(&w.as_str())) && !literals.iter().any(|l| harmful.iter().any(|h| l.contains(h)))
}

fn words(ts: TokenStream, names: &mut Vec<String>, literals: &mut Vec<String>) {
    for t in ts {
        match t {
            TokenTree::Group(g) => words(g.stream(), names, literals),
            TokenTree::Literal(l) => literals.push(l.to_string().replace([' ', '\\'], "")),
            TokenTree::Ident(i) => names.push(i.to_string()),
            TokenTree::Punct(_) => {}
        }
    }
}

/// Position after the item, field or statement that starts at `i`.
fn skip(tt: &[TokenTree], mut i: usize) -> usize {
    let mut angles = 0;
    while let Some(t) = tt.get(i) {
        i += 1;
        match t {
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => {
                // `use a::{b};`
                return i + matches!(tt.get(i), Some(TokenTree::Punct(p)) if p.as_char() == ';') as usize;
            }
            TokenTree::Punct(p) => match p.as_char() {
                ';' => return i,
                ',' if angles <= 0 => return i,
                '<' => angles += 1,
                '>' if !matches!(tt.get(i.wrapping_sub(2)), Some(TokenTree::Punct(p)) if p.as_char() == '-' || p.as_char() == '=') => angles -= 1,
                _ => {}
            },
            _ => {}
        }
    }
    i
}

/// All paths in `a::{b, c::d}`.
fn tree(tt: &[TokenTree], i: usize, mut at: Vec<String>, out: &mut Vec<Vec<String>>) {
    let punct = |i: usize, c: char| matches!(tt.get(i), Some(TokenTree::Punct(p)) if p.as_char() == c);
    match tt.get(i) {
        Some(TokenTree::Ident(x)) => {
            at.push(x.to_string());
            if punct(i + 1, ':') && punct(i + 2, ':') && !punct(i + 3, '<') {
                return tree(tt, i + 3, at, out);
            }
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '*' => at.push("*".into()),
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            for part in inner.split(|t| matches!(t, TokenTree::Punct(p) if p.as_char() == ',')).filter(|p| !p.is_empty()) {
                tree(part, 0, at.clone(), out);
            }
            return;
        }
        _ => {}
    }
    out.push(at);
}

/// What is known about the crates a package uses.
#[derive(Default, Clone)]
pub struct Deps {
    /// Names, as the source writes them, of dependencies that cannot reach outside.
    pub pure: HashSet<String>,
    /// Whether that is true of all of them.
    pub all: bool,
    /// Whether cargo could be asked at all.
    pub known: bool,
    pub features: HashSet<String>,
}

/// Reads the sources of all dependencies. `roots` are the versions of the repository in use.
pub fn deps(repo: &Repo, pkg: &Package, cfg: &Cfg, roots: &[&Path], trusted: &dyn Fn(&str) -> bool) -> Deps {
    graph(repo, pkg, cfg, roots, trusted).unwrap_or_default()
}

fn graph(repo: &Repo, pkg: &Package, cfg: &Cfg, roots: &[&Path], trusted: &dyn Fn(&str) -> bool) -> Option<Deps> {
    let dir = repo.root.join(&pkg.dir);
    let host = std::process::Command::new("rustc").arg("-vV").current_dir(&dir).output().ok()?;
    let host = String::from_utf8_lossy(&host.stdout).lines().find_map(|l| l.strip_prefix("host: ").map(str::to_string))?;
    let mut cmd = cargo();
    // `--locked`: asking must not write a lock file into the user's project.
    let out = cmd.args(["metadata", "--format-version", "1", "--locked", "--filter-platform", &host]).current_dir(&dir).output().ok()?;
    let meta: Value = serde_json::from_slice(&out.stdout).ok()?;
    let packages: HashMap<&str, &Value> = meta["packages"].as_array()?.iter().filter_map(|p| Some((p["id"].as_str()?, p))).collect();
    let nodes: HashMap<&str, &Value> = meta["resolve"]["nodes"].as_array()?.iter().filter_map(|p| Some((p["id"].as_str()?, p))).collect();
    let store = repo.work.join("pure.json");
    let mut known: BTreeMap<String, bool> = std::fs::read(&store).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let before = known.len();

    let normal = |id: &str| -> Vec<(String, &str)> {
        let list = nodes.get(id).and_then(|n| n["deps"].as_array());
        list.into_iter().flatten().filter(|d| d["dep_kinds"].as_array().is_none_or(|k| k.iter().any(|k| k["kind"].is_null())))
            .filter_map(|d| Some((d["name"].as_str()?.to_string(), d["pkg"].as_str()?))).collect()
    };
    let features = |id: &str| -> HashSet<String> {
        let list = nodes.get(id).and_then(|n| n["features"].as_array());
        list.into_iter().flatten().filter_map(|f| f.as_str().map(str::to_string)).collect()
    };
    let quiet = std::env::var_os("YACEL_VERBOSE").is_none();
    let effect = |entry: &Path, c: &Cfg| {
        let e = effect(entry, c);
        if let Some(e) = e.as_ref().filter(|_| !quiet) {
            eprintln!("yacel: not pure: {} {e}", entry.display());
        }
        e
    };
    let mut clean = |id: &str| -> bool {
        let Some(p) = packages.get(id) else { return false };
        let lib = |t: &&Value| t["kind"].as_array().is_some_and(|k| k.iter().any(|k| k.as_str().is_some_and(|k| k.ends_with("lib") || k == "proc-macro")));
        let Some(entry) = p["targets"].as_array().into_iter().flatten().find(lib).and_then(|t| t["src_path"].as_str()) else { return false };
        let mut c = cfg.clone();
        c.features = features(id);
        // Published versions never change, so they are read once.
        if !p["source"].is_null() {
            let mut f: Vec<&String> = c.features.iter().collect();
            f.sort();
            return *known.entry(format!("{id} {f:?}")).or_insert_with(|| effect(Path::new(entry), &c).is_none());
        }
        match crate::project::canon(Path::new(entry)).strip_prefix(&repo.root) {
            Ok(rel) => roots.iter().all(|r| !r.join(slashes(rel)).is_file() || effect(&r.join(slashes(rel)), &c).is_none()),
            Err(_) => effect(Path::new(entry), &c).is_none(),
        }
    };
    let macros = |id: &str| packages.get(id).is_some_and(|p| p["targets"].as_array().into_iter().flatten().any(|t| t["kind"][0] == "proc-macro"));

    let me = packages.iter().find(|(id, p)| **id == pkg.spec || p["source"].is_null() && pkg.spec == format!("{}@{}", pkg.name, p["version"].as_str().unwrap_or("?")))?.0;
    let mut memo: HashMap<&str, bool> = HashMap::new();
    let mut out = Deps { features: features(me), all: true, known: true, ..Deps::default() };
    for (name, id) in normal(me) {
        // Everything below this crate must be clean; what a macro crate itself uses does not matter.
        let (mut todo, mut seen, mut ok) = (vec![(name.clone(), id)], HashSet::new(), true);
        while let Some((name, id)) = todo.pop().filter(|_| ok) {
            if !seen.insert(id) || trusted(&name) {
                continue;
            }
            ok = *memo.entry(id).or_insert_with(|| clean(id));
            if !macros(id) {
                todo.extend(normal(id));
            }
        }
        out.all &= ok;
        if ok {
            out.pure.insert(name);
        }
    }
    if known.len() > before {
        let _ = std::fs::create_dir_all(&repo.work);
        let _ = std::fs::write(&store, serde_json::to_vec(&known).unwrap_or_default());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(files: &[(&str, &str)]) -> Option<String> {
        let dir = crate::project::scratch_dir("purity");
        for (name, text) in files {
            std::fs::create_dir_all(dir.join(name).parent().unwrap()).unwrap();
            std::fs::write(dir.join(name), text).unwrap();
        }
        let r = effect(&dir.join("lib.rs"), &Cfg::host(&dir));
        let _ = std::fs::remove_dir_all(&dir);
        r
    }

    #[test]
    fn every_way_out_is_found() {
        for src in [
            "use std::fs; fn f() { fs::read(\"x\"); }",
            "use std::{fmt, fs::{self, File}};",
            "use std::{fmt::{self, Write}, process::{abort, Command}};",
            "fn f() { ::std::process::Command::new(\"x\"); }",
            "macro_rules! m { () => { $crate::__private::std::net::TcpStream::connect(\"x\") } }",
            "use std::*;",
            "use std as s; fn f() { s::fs::read(\"x\"); }",
            "fn f() { alloc::fs::read(\"x\"); } extern crate std as alloc;",
            "use std::{self as s};",
            "extern \"C\" { fn system(x: *const u8); }",
            "unsafe extern { fn system(x: *const u8); }",
            "fn f() { unsafe { core::arch::asm!(\"syscall\") } }",
            "use std::path::Path; fn f(p: &Path) -> bool { p.exists() }",
            "fn f(p: std::path::PathBuf) { p.read_dir(); }",
            "fn f() { std::env::set_current_dir(\"/\"); }",
            "use std::env; fn f() { env::current_dir(); }",
            "use std::os::unix::net::UnixStream;",
            "include!(concat!(env!(\"OUT_DIR\"), \"/x.rs\"));",
            "#[cfg(not(windows))] mod a { use std::fs; } #[cfg(windows)] mod a { use std::fs; }",
            "#[cfg(unheard_of)] use std::fs;",
            "#[cfg(target_os = \"none\")] fn f<A, B>(a: A) -> B { x } use std::fs;",
            "#[cfg(target_os = \"none\")] use a::{b}; use std::fs;",
            "cfg_if! { if #[cfg(windows)] { mod w; } else { use std::fs; } }",
        ] {
            assert!(scan(&[("lib.rs", src)]).is_some(), "{src}");
        }
        assert!(scan(&[("lib.rs", "mod a;"), ("a.rs", "mod b;"), ("a/b.rs", "use std::fs;")]).is_some());
        assert!(scan(&[("lib.rs", "mod a;"), ("a/mod.rs", "mod b;"), ("a/b.rs", "use std::fs;")]).is_some());
        assert!(scan(&[("lib.rs", "#[path = \"x/y.rs\"] mod a;"), ("x/y.rs", "mod b;"), ("x/b.rs", "use std::fs;")]).is_some());
        assert!(scan(&[("lib.rs", "mod a { mod b; }"), ("a/b.rs", "use std::fs;")]).is_some());
        assert!(scan(&[("lib.rs", "include!(\"t.in\");"), ("t.in", "use std::fs;")]).is_some());
        let include = "include!(concat!(env!(\"OUT_DIR\"), \"/x.rs\"));";
        let script = |text: &str| scan(&[("lib.rs", include), ("Cargo.toml", ""), ("build.rs", text)]);
        assert!(script("fn main() { std::fs::write(out, \"pub mod private { }\") }").is_none());
        for text in ["fn main() { std::fs::write(out, \"use std::fs;\") }", "fn main() { std::fs::copy(\"x.rs\", out) }", "mod gen; fn main() { gen::run() }", ""] {
            assert!(script(text).is_some(), "{text}");
        }
    }

    #[test]
    fn computing_is_not_an_effect() {
        for src in [
            "use std::{fmt, collections::HashMap, io::{self, Write}, net::IpAddr, os::raw::c_int, process::abort};",
            "extern crate std as core; use std::{fmt, cmp::{Ord, Ordering,},}; extern \"C\" fn callback() {} fn f(x: extern \"C\" fn()) {}",
            "struct Set; impl Set { fn exists(&self) -> bool { true } } fn f(s: Set) { s.exists(); }",
            "use std::path::Path; fn f(p: &Path) -> bool { p.is_absolute() }",
            "#[cfg(test)] mod tests { use std::fs; } #[cfg(target_os = \"none\")] use std::fs; #[cfg(miri)] fn f<A, B>() -> u8 { std::fs::read() }",
            "#[cfg(test)] mod tests; struct S { #[cfg(target_os = \"none\")] file: std::fs::File, x: u8 }",
            "/// use std::fs;\nfn f() -> &'static str { \"std::fs::read\" }",
        ] {
            assert_eq!(scan(&[("lib.rs", src), ("tests.rs", "use std::fs;")]), None, "{src}");
        }
    }
}
