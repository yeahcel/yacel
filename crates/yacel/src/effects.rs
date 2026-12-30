//! Decides whether a function may be run on random inputs.
//!
//! Syntax alone cannot prove purity, so the rule is an allowlist: everything a function can reach
//! must be local code or a std module known to be harmless. Anything else means "do not run".

use crate::index::{flatten_use, Krate, Res};
use proc_macro2::{TokenStream, TokenTree};
use std::collections::{BTreeSet, HashMap, HashSet};
use syn::visit::{self, Visit};

const SAFE_STD: &[&str] = &[
    "collections", "cmp", "fmt", "iter", "mem", "num", "ops", "option", "result", "str", "string", "vec", "slice", "char",
    "borrow", "boxed", "rc", "convert", "default", "hash", "array", "ascii", "cell", "any", "marker", "primitive", "f32",
    "f64", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "error", "sync", "prelude",
    "assert", "assert_eq", "assert_ne", "debug_assert", "debug_assert_eq", "debug_assert_ne", "format", "matches", "panic",
    "unreachable", "todo", "unimplemented", "write", "writeln", "print", "println", "eprint", "eprintln", "format_args",
    "concat", "stringify", "ptr", "path", "ffi",
];
/// The parts of `std::io` that work in memory.
const SAFE_IO: &[&str] = &["Error", "ErrorKind", "Result", "Read", "Write", "BufRead", "Seek", "SeekFrom", "Cursor", "prelude"];
/// Popular crates that only compute. Their random or time-based parts are caught by running twice.
const PURE_CRATES: &[&str] = &[
    "aho_corasick", "anyhow", "arrayvec", "base64", "bitflags", "bstr", "bytes", "chrono", "dtoa", "either", "eyre", "fnv", "hashbrown",
    "heck", "hex", "indexmap", "itertools", "itoa", "memchr", "ndarray", "nom", "num", "num_bigint", "num_integer", "num_rational",
    "num_traits", "once_cell", "ordered_float", "percent_encoding", "petgraph", "regex", "rust_decimal", "rustc_hash", "ryu",
    "semver", "serde", "serde_core", "serde_json", "smallvec", "smol_str", "strsim", "thiserror", "thread_local", "time", "toml",
    "unicode_normalization", "unicode_segmentation", "unicode_width", "unicode_xid", "unicode_ident", "url", "uuid", "web_time", "winnow", "zmij",
];
const SAFE_MACROS: &[&str] = &[
    "assert", "assert_eq", "assert_ne", "debug_assert", "debug_assert_eq", "debug_assert_ne", "format", "matches", "panic",
    "unreachable", "todo", "unimplemented", "write", "writeln", "print", "println", "eprint", "eprintln", "format_args",
    "concat", "stringify", "vec", "line", "file", "column", "module_path", "cfg", "addr_of", "addr_of_mut",
];
/// Methods that reach the outside world through values this tool can create without the function
/// naming `std::fs`, `std::net` and so on. A `File` or `Child` cannot exist without doing that.
const RISKY_METHODS: &[&str] = &[
    "exists", "try_exists", "is_file", "is_dir", "is_symlink", "metadata", "symlink_metadata", "read_dir", "read_link", "canonicalize",
    "to_socket_addrs", "spawn", "elapsed", "park", "now",
];

#[derive(Default, Clone, PartialEq)]
pub struct Literals {
    pub ints: BTreeSet<i128>,
    pub strs: BTreeSet<String>,
    /// Whole texts found in tests of the function.
    pub seeds: BTreeSet<String>,
}

impl Literals {
    pub fn add(&mut self, o: Literals) {
        self.ints.extend(o.ints);
        self.strs.extend(o.strs);
        self.seeds.extend(o.seeds);
    }
}

/// Literals in a piece of test code.
pub fn literals_in(ts: TokenStream) -> Literals {
    let mut r = Reach::default();
    r.tokens(ts);
    let (short, long): (BTreeSet<String>, BTreeSet<String>) = r.texts.into_iter().partition(|s| s.chars().count() <= 1);
    Literals { ints: r.lits.ints, strs: short, seeds: long }
}

#[derive(Default)]
struct Reach {
    paths: Vec<Vec<String>>,
    methods: Vec<String>,
    macros: Vec<Vec<String>>,
    /// Names called like functions, and names bound locally.
    calls: Vec<String>,
    bindings: HashSet<String>,
    uses_unsafe: bool,
    problem: Option<String>,
    lits: Literals,
    /// All string literals up to a few lines long.
    texts: Vec<String>,
}

/// What running a function involves.
#[derive(Clone, Default)]
pub struct Reached {
    pub lits: Literals,
    pub uses_unsafe: bool,
}

impl Reach {
    fn lit(&mut self, l: &syn::Lit) {
        match l {
            syn::Lit::Int(i) => {
                if let Ok(v) = i.base10_parse::<i128>() {
                    self.lits.ints.insert(v);
                }
            }
            syn::Lit::Str(s) if s.value().chars().count() > 24 => {
                if s.value().len() <= 300 {
                    self.texts.push(s.value());
                }
            }
            syn::Lit::Str(s) if s.value().chars().count() <= 24 => {
                self.lits.strs.insert(s.value());
                self.texts.push(s.value());
            }
            syn::Lit::Char(c) => {
                self.lits.strs.insert(c.value().to_string());
            }
            syn::Lit::Byte(b) => {
                self.lits.ints.insert(b.value() as i128);
                self.lits.strs.insert((b.value() as char).to_string());
            }
            _ => {}
        }
    }

    /// Macro arguments are not parsed by syn, so every path-like and call-like token run counts.
    fn tokens(&mut self, ts: TokenStream) {
        let tt: Vec<TokenTree> = ts.into_iter().collect();
        let punct = |i: usize, c: char| matches!(tt.get(i), Some(TokenTree::Punct(p)) if p.as_char() == c);
        let mut i = 0;
        while i < tt.len() {
            match &tt[i] {
                // `#[attribute]`
                TokenTree::Group(_) if i > 0 && punct(i - 1, '#') => {}
                TokenTree::Group(g) => self.tokens(g.stream()),
                TokenTree::Literal(l) => self.lit(&syn::Lit::new(l.clone())),
                TokenTree::Ident(id) if i > 0 && punct(i - 1, '.') && !(i > 1 && punct(i - 2, '.')) => self.methods.push(id.to_string()),
                // The end of `Vec::<u8>::new()`, whose beginning was seen before.
                TokenTree::Ident(id) if i > 2 && punct(i - 1, ':') && punct(i - 2, ':') => self.methods.push(id.to_string()),
                // `$name`, and `kind` in `$name:kind`, in a macro definition.
                TokenTree::Ident(id) if i > 0 && punct(i - 1, '$') && id != "crate" => {}
                TokenTree::Ident(_) if i > 2 && punct(i - 1, ':') && !punct(i - 2, ':') && punct(i - 3, '$') => {}
                TokenTree::Ident(id) => {
                    self.uses_unsafe |= id == "unsafe";
                    let mut path = vec![id.to_string()];
                    while punct(i + 1, ':') && punct(i + 2, ':') {
                        let Some(TokenTree::Ident(next)) = tt.get(i + 3) else { break };
                        path.push(next.to_string());
                        i += 3;
                    }
                    if punct(i + 1, '!') && !punct(i + 2, '=') {
                        self.macros.push(path);
                    } else if path.len() > 1 || matches!(tt.get(i + 1), Some(TokenTree::Group(_))) {
                        if path.len() == 1 && matches!(tt.get(i + 1), Some(TokenTree::Group(g)) if g.delimiter() == proc_macro2::Delimiter::Parenthesis) {
                            self.calls.push(path[0].clone());
                        }
                        self.paths.push(path);
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
}

fn segs(p: &syn::Path) -> Vec<String> {
    p.segments.iter().map(|s| s.ident.to_string()).collect()
}

impl<'a> Visit<'a> for Reach {
    fn visit_path(&mut self, p: &'a syn::Path) {
        self.paths.push(segs(p));
        visit::visit_path(self, p);
    }
    fn visit_expr_method_call(&mut self, m: &'a syn::ExprMethodCall) {
        self.methods.push(m.method.to_string());
        visit::visit_expr_method_call(self, m);
    }
    fn visit_macro(&mut self, m: &'a syn::Macro) {
        self.macros.push(segs(&m.path));
        self.tokens(m.tokens.clone());
    }
    fn visit_expr_unsafe(&mut self, e: &'a syn::ExprUnsafe) {
        self.uses_unsafe = true;
        visit::visit_expr_unsafe(self, e);
    }
    fn visit_expr_call(&mut self, c: &'a syn::ExprCall) {
        if let syn::Expr::Path(p) = &*c.func {
            self.calls.extend(p.path.get_ident().map(|i| i.to_string()));
        }
        visit::visit_expr_call(self, c);
    }
    fn visit_pat_ident(&mut self, p: &'a syn::PatIdent) {
        self.bindings.insert(p.ident.to_string());
        visit::visit_pat_ident(self, p);
    }
    fn visit_item_fn(&mut self, f: &'a syn::ItemFn) {
        self.bindings.insert(f.sig.ident.to_string());
        visit::visit_item_fn(self, f);
    }
    fn visit_item_const(&mut self, c: &'a syn::ItemConst) {
        self.bindings.insert(c.ident.to_string());
        visit::visit_item_const(self, c);
    }
    fn visit_item_static(&mut self, c: &'a syn::ItemStatic) {
        self.bindings.insert(c.ident.to_string());
        visit::visit_item_static(self, c);
    }
    fn visit_item_foreign_mod(&mut self, _: &'a syn::ItemForeignMod) {
        self.problem = Some("declares foreign functions".into());
    }
    fn visit_item_use(&mut self, u: &'a syn::ItemUse) {
        let (mut names, mut globs) = (HashMap::new(), vec![]);
        flatten_use(&u.tree, vec![], &mut names, &mut globs);
        // The imported path itself is checked, so the short name needs no second look.
        for (name, path) in names {
            self.bindings.insert(name);
            self.paths.push(path);
        }
        self.paths.extend(globs);
    }
    fn visit_expr_async(&mut self, _: &'a syn::ExprAsync) {
        self.problem = Some("is async".into());
    }
    fn visit_lit(&mut self, l: &'a syn::Lit) {
        self.lit(l);
    }
    fn visit_attribute(&mut self, _: &'a syn::Attribute) {}
}

/// Crates that are known to only compute, although their source cannot show it.
pub fn known_pure(name: &str) -> bool {
    PURE_CRATES.contains(&name)
}

/// What the function works with, or why it must not be run on random inputs.
pub fn runnable(k: &Krate, func: usize) -> Result<Reached, String> {
    if let Some(r) = k.reach.borrow().get(&func) {
        return r.clone();
    }
    let r = explore(k, func);
    k.reach.borrow_mut().insert(func, r.clone());
    r
}

fn explore(k: &Krate, func: usize) -> Result<Reached, String> {
    let (mut todo, mut seen, mut out) = (vec![func], HashSet::from([func]), Reached::default());
    let known: HashSet<&str> = k.types.iter().map(|t| t.name.as_str()).collect();
    // A method can only run if a value of its type can exist, and then the type is named somewhere
    // in the code that is reached: in a signature, a body, a field or an associated type.
    let (mut types, mut new_types): (HashSet<String>, Vec<String>) = (HashSet::new(), vec![]);
    let mut methods: HashSet<String> = HashSet::new();
    let mut values: HashSet<usize> = HashSet::new();
    // Nothing in reach can do harm, so code that is hard to follow is no reason to refuse.
    let free = k.contained;
    loop {
        while let Some(i) = todo.pop() {
            let f = &k.funcs[i];
            let via = if i == func { String::new() } else { format!(" (through `{}`)", f.id) };
            if f.sig.asyncness.is_some() {
                return Err(format!("is async{via}"));
            }
            if f.sig.abi.is_some() || (f.sig.unsafety.is_some() && i == func) {
                return Err(format!("is unsafe or extern{via}"));
            }
            let mut r = Reach::default();
            r.visit_signature(&f.sig);
            if let Some(b) = &f.block {
                r.visit_block(b);
            }
            let uses = &k.modules[f.module].uses;
            new_types.extend(f.self_ty.iter().cloned());
            new_types.extend(f.mentions.iter().map(|m| uses.get(m).and_then(|p| p.last()).unwrap_or(m).clone()));
            let generics: HashSet<String> = f.owner.iter().flat_map(|o| &o.generics.params).chain(&f.sig.generics.params).filter_map(|p| match p {
                syn::GenericParam::Lifetime(_) => None,
                syn::GenericParam::Type(t) => Some(t.ident.to_string()),
                syn::GenericParam::Const(c) => Some(c.ident.to_string()),
            }).collect();
            let mut more = vec![r];
            while let Some(r) = more.pop() {
                if let Some(p) = r.problem {
                    return Err(p + &via);
                }
                out.uses_unsafe |= r.uses_unsafe;
                out.lits.add(r.lits);
                for m in &r.macros {
                    let safe = m.last().is_some_and(|n| SAFE_MACROS.contains(&n.as_str()));
                    let mut own = false;
                    for (n, v) in k.values.iter().enumerate().filter(|(_, v)| Some(&v.name) == m.last() && v.head.starts_with("macro ")) {
                        own = true;
                        if values.insert(n) {
                            let mut r = Reach::default();
                            r.tokens(v.body.parse().unwrap_or_default());
                            more.push(r);
                        }
                    }
                    let from = k.resolve(f.module, m);
                    // The body of a local macro is checked like the function itself.
                    let ok = own
                        || safe && (m.len() == 1 || matches!(from, Res::Std(_)))
                        || matches!(&from, Res::Extern(c) if k.pure.contains(c) || c == "anyhow" || c == "itertools");
                    if !ok && !free {
                        return Err(format!("uses macro `{}!`{via}", m.join("::")));
                    }
                }
                if let Some(m) = r.methods.iter().find(|m| !free && RISKY_METHODS.contains(&m.as_str())) {
                    return Err(format!("calls `.{m}()`{via}"));
                }
                if let Some(c) = r.calls.iter().find(|c| {
                    let plain = !c.starts_with(char::is_uppercase) && !r.bindings.contains(*c);
                    !free && plain && k.resolve(f.module, std::slice::from_ref(c)) == Res::Unknown
                }) {
                    return Err(format!("calls `{c}`, which is not defined in the visible source{via}"));
                }
                methods.extend(r.methods);
                for p in &r.paths {
                    if p.len() == 1 && (r.bindings.contains(&p[0]) || generics.contains(&p[0])) {
                        continue;
                    }
                    if p.iter().any(|s| s == "now") {
                        return Err(format!("reads the clock{via}"));
                    }
                    match &k.resolve(f.module, p) {
                        Res::Std(_) | Res::Extern(_) | Res::Unknown if free => {}
                        Res::Std(s) => {
                            let module = s.first().map(String::as_str).unwrap_or_default();
                            let part = s.get(1).map(String::as_str).unwrap_or_default();
                            let some = module == "time" || module == "io" && (s.len() == 1 || SAFE_IO.contains(&part)) || s.is_empty();
                            let risky = s.last().is_some_and(|l| RISKY_METHODS.contains(&l.as_str()) || l == "last_os_error");
                            if risky || !some && !SAFE_STD.contains(&module) || s.iter().any(|x| ["Condvar", "Barrier", "mpsc"].contains(&x.as_str())) {
                                return Err(format!("reaches `std::{}`{via}", s.join("::")));
                            }
                        }
                        Res::Extern(c) if !PURE_CRATES.contains(&c.as_str()) && !k.pure.contains(c) => {
                            return Err(format!("calls crate `{c}`{via}; if it has no side effects, pass --pure {c}"));
                        }
                        Res::Unknown if p.len() > 1 && !p[0].starts_with(char::is_uppercase) => {
                            return Err(format!("reaches unknown path `{}`{via}", p.join("::")));
                        }
                        // Probably made by `thread_local!` or `lazy_static!`.
                        Res::Unknown if p[0].len() > 2 && !p[0].contains(char::is_lowercase) => {
                            return Err(format!("uses `{}`, which is not defined in the visible source{via}", p[0]));
                        }
                        Res::Local(path) => {
                            let Some(name) = path.last() else { continue };
                            // `Type::name` belongs to that type; a bare name may be any function.
                            let ty = path.len().checked_sub(2).map(|n| &path[n]).filter(|t| known.contains(t.as_str()));
                            for (i, g) in k.funcs.iter().enumerate() {
                                let fits = g.name == *name && !g.is_test && (ty.is_none() || g.self_ty.is_some());
                                if fits && seen.insert(i) {
                                    todo.push(i);
                                }
                            }
                            for (n, v) in k.values.iter().enumerate().filter(|(_, v)| v.name == *name) {
                                if values.insert(n) {
                                    let mut r = Reach::default();
                                    let ts: TokenStream = v.body.parse().unwrap_or_default();
                                    new_types.extend(crate::index::words(ts.clone()));
                                    r.tokens(ts);
                                    more.push(r);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        while let Some(t) = new_types.pop() {
            if !known.contains(t.as_str()) || types.contains(&t) {
                continue;
            }
            for d in k.types.iter().filter(|d| d.name == t) {
                new_types.extend(crate::index::words(d.norm.parse().unwrap_or_default()));
            }
            new_types.extend(k.impls.iter().filter(|i| i.ty == t).flat_map(|i| i.names.iter().cloned()));
            types.insert(t);
        }
        for i in 0..k.funcs.len() {
            let g = &k.funcs[i];
            let Some(ty) = &g.self_ty else { continue };
            if g.is_test || seen.contains(&i) || (known.contains(ty.as_str()) && !types.contains(ty)) {
                continue;
            }
            // Operators, `Drop`, `Display` and the like run without their method being named.
            // Methods of foreign or local traits are always called by name.
            let quiet = g.owner.as_ref().and_then(|o| o.trait_path.as_ref()).is_some_and(|p| {
                !matches!(k.resolve(g.module, &segs(p)), Res::Extern(_) | Res::Local(_)) && types.contains(ty)
            });
            if quiet || methods.contains(&g.name) {
                seen.insert(i);
                todo.push(i);
            }
        }
        if todo.is_empty() {
            return Ok(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict(src: &str, name: &str) -> Result<Reached, String> {
        let dir = crate::project::scratch_dir("effects");
        std::fs::write(dir.join("lib.rs"), src).unwrap();
        let k = Krate::load(&dir, "lib.rs", ["reqwest".to_string(), "serde".to_string()].into(), HashSet::new(), None).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        runnable(&k, k.find_funcs(name)[0])
    }

    #[test]
    fn effects_are_found_however_they_are_reached() {
        let cases = [
            "fn f(p: &str) { std::fs::remove_file(p); }",
            "use std::fs; fn f(p: &str) { fs::remove_file(p); }",
            "use std::fs::remove_file as rm; fn f(p: &str) { rm(p); }",
            "fn f(p: &str) { use std::fs::remove_file; remove_file(p); }",
            "fn f(p: &str) { use std::fs::*; remove_file(p); }",
            "fn f(p: &str) { let d = std::fs::remove_file; d(p); }",
            "fn f(p: &str) { g(p) } fn g(p: &str) { std::process::exit(1) }",
            "struct S; impl S { fn m(&self) { std::process::exit(1) } } fn f(s: S) { s.m() }",
            "struct S; impl Drop for S { fn drop(&mut self) { std::process::exit(1) } } fn f() -> u8 { let _s = S; 1 }",
            "struct S; impl std::ops::Add for S { type Output = u8; fn add(self, _: S) -> u8 { std::process::exit(1) } } fn f() -> u8 { S + S }",
            "struct S; impl S { fn m(&self) { std::process::exit(1) } } struct W { s: S } fn f(w: W) { w.s.m() }",
            "struct S; impl S { fn m(&self) { std::process::exit(1) } } use S as T; fn f(w: T) { w.m() }",
            "trait T { fn go(&self); } impl T for u8 { fn go(&self) { std::process::exit(1) } } fn f(x: u8) { x.go() }",
            "static X: std::sync::LazyLock<u8> = std::sync::LazyLock::new(|| std::process::exit(1)); fn f() -> u8 { *X }",
            "thread_local! { static CACHE: u8 = 1; } fn f() -> u8 { CACHE.with(|c| *c) }",
            "macro_rules! m { () => { std::process::exit(1) } } fn f() { m!() }",
            "macro_rules! vec { () => { std::process::exit(1) } } fn f() { vec!() }",
            "macro_rules! m { ($x:expr) => { n!($x) } } macro_rules! n { ($($x:tt)*) => { $crate::g() } } fn g() { std::process::exit(1) } fn f() { m!(1) }",
            "macro_rules! m { ($f:ident) => { helper($f) } } fn f() { m!(x) }",
            "make_functions!(wipe); fn f() { wipe() }",
            "extern \"C\" { fn abort_all(); } fn f() { unsafe { abort_all() } }",
            "fn f(p: &str) { println!(\"{:?}\", std::fs::read(p)); }",
            "fn f(p: &str) { reqwest::blocking::get(p); }",
            "struct C { p: std::path::PathBuf } fn f(c: C) -> bool { c.p.exists() }",
            "fn f() -> std::time::Instant { std::time::Instant::now() }",
            "async fn f() {}",
            "use std::path::Path; fn f(p: &Path) -> bool { p.is_file() }",
            "use std::path::Path; fn f(p: Option<&Path>) -> bool { p.map(Path::exists).unwrap_or(false) }",
            "use std::io; fn f() { io::stdin(); }",
            "use std::io::{self, Read}; fn f(s: &mut String) { io::stdin().read_to_string(s); }",
        ];
        for c in cases {
            assert!(verdict(c, "f").is_err(), "accepted: {c}");
        }
    }

    #[test]
    fn plain_computation_is_allowed() {
        let cases = [
            "fn f(x: &[i32]) -> i32 { x.iter().map(|v| v * 2).sum() }",
            "use std::collections::*; fn f() -> HashMap<u8, u8> { HashMap::new() }",
            "fn f(x: i32) -> i32 { let g = |y| y + 1; g(x) }",
            "fn f(x: i32) -> i32 { fn h(y: i32) -> i32 { y } h(x) }",
            // An unrelated type with a method of the same name is not reached.
            "struct A; impl A { fn len(&self) { std::process::exit(1) } } fn f(x: &str) -> usize { x.len() }",
            "macro_rules! max { ($a:ident ($b:expr), $($c:tt)*) => { if $a > $b { $a } else { $crate::g($b) } } } fn g(x: u8) -> u8 { x } fn f(a: u8, b: u8) -> u8 { max!(a (b),) }",
            // Only serde itself can call this.
            "struct A; impl serde::Serialize for A { fn serialize(&self) { std::process::exit(1) } } fn f(a: A) -> A { a }",
            "enum E { A } use E::*; fn f() -> E { A }",
            "use std::path::{Path, PathBuf}; fn f(p: &Path) -> PathBuf { p.join(\"x\").with_extension(\"rs\") }",
            "use std::io::{self, Write}; fn f(w: &mut Vec<u8>) -> io::Result<()> { w.write_all(b\"x\") }",
            "#[cfg(all())] pub(crate) const N: u8 = 3; fn f() -> u8 { const LIMIT: u8 = 2; LIMIT + N }",
        ];
        for c in cases {
            if let Err(e) = verdict(c, "f") {
                panic!("{e}: {c}");
            }
        }
    }

    #[test]
    fn literals_come_from_everything_reached() {
        let r = verdict("const MAX: u32 = 77; fn f(x: u32) -> bool { x < MAX || g(x) } fn g(x: u32) -> bool { x == 41 }", "f").unwrap();
        assert!(r.lits.ints.contains(&77) && r.lits.ints.contains(&41) && !r.uses_unsafe);
    }
}
