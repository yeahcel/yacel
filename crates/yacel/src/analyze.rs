//! Behaviour differences and test strength for one package.

use crate::copy::{self, Copy, Failure, Fid, Source, Want};
use crate::cfg::Cfg;
use crate::effects;
use crate::index::Krate;
use crate::mutate::{self, Mutant};
use crate::project::{self, Exit, Kind, Package, Repo, Target};
use crate::purity;
use crate::run::{self, Compared, Example, Outcome, Trace};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

pub struct Opts {
    pub pure: HashSet<String>,
    pub names: Vec<String>,
    pub inputs: u64,
    pub jobs: usize,
    pub budget: Duration,
    pub diff: bool,
    pub strength: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Added,
    Edited,
    Signature,
    /// Unchanged itself, but uses a changed constant, type or macro.
    Uses(String),
    /// Unchanged itself, checked in place of a function that could not be.
    Calls(String),
    /// Asked for by name.
    Named,
}

#[derive(Debug)]
pub struct Differs {
    pub cmp: Compared,
    /// Inputs whose result changes from run to run, before and after the edit.
    pub unstable: (usize, usize),
}

#[derive(Debug)]
pub struct Survivor {
    pub at: (usize, usize),
    pub what: String,
    pub covered: bool,
    pub witness: Option<Example>,
}

#[derive(Debug, Default)]
pub struct Strength {
    pub total: usize,
    pub caught: usize,
    pub not_run: usize,
    /// Changes no random input could tell apart from the original.
    pub silent: usize,
    pub survivors: Vec<Survivor>,
    pub tests: usize,
}

pub struct FnReport {
    pub id: String,
    pub at: String,
    pub change: Change,
    pub diff: Option<Result<Differs, String>>,
    /// Panics on random inputs, for functions without an earlier version.
    pub panics: Option<Result<(usize, Vec<Example>), String>>,
    pub strength: Option<Result<Strength, String>>,
}

#[derive(Default)]
pub struct Report {
    pub fns: Vec<FnReport>,
    pub notes: Vec<String>,
}

/// What a build on this machine looks like. The default is not to look, which keeps all code.
#[derive(Default)]
pub struct Setting {
    cfg: Option<Cfg>,
    deps: purity::Deps,
}

impl Setting {
    fn read(repo: &Repo, pkg: &Package, base: Option<&Path>, pure: &HashSet<String>) -> Setting {
        let mut cfg = Cfg::host(&repo.root.join(&pkg.dir));
        let roots: Vec<&Path> = std::iter::once(repo.root.as_path()).chain(base).collect();
        let mut deps = purity::deps(repo, pkg, &cfg, &roots, &|name| pure.contains(name) || effects::known_pure(name));
        deps.pure.extend(pure.iter().cloned());
        cfg.features = deps.features.clone();
        // Without the list of features, conditions on them cannot be evaluated.
        Setting { cfg: deps.known.then_some(cfg), deps }
    }
}

pub fn load(root: &Path, pkg: &Package, set: &Setting) -> Result<Vec<Source>, String> {
    let mut out: Vec<Source> = vec![];
    let clean = |t: &Target| {
        let e = set.cfg.as_ref().map(|c| purity::effect(&root.join(&t.entry), c));
        if std::env::var_os("YACEL_VERBOSE").is_some() {
            eprintln!("yacel: {}: dependencies pure: {}, own code: {e:?}", t.entry, set.deps.all);
        }
        set.deps.all && e == Some(None)
    };
    let lib = pkg.targets.iter().find(|t| t.kind == Kind::Lib);
    let (lib_clean, mut pure) = (lib.is_none_or(clean), set.deps.pure.clone());
    if lib_clean {
        pure.insert(pkg.name.replace('-', "_"));
    }
    for t in pkg.targets.iter().filter(|t| root.join(&t.entry).is_file()) {
        let mut krate = Krate::load(root, &t.entry, pkg.deps.clone(), pure.clone(), set.cfg.clone())?;
        krate.contained = lib_clean && (t.kind == Kind::Lib || clean(t));
        out.push(Source { kind: t.kind.clone(), krate });
    }
    Ok(out)
}

struct Changed {
    fns: Vec<(Fid, Change)>,
    notes: Vec<String>,
}

/// Compares two versions of the source without running anything.
fn changed(new: &[Source], old: &[Source]) -> Changed {
    let mut c = Changed { fns: vec![], notes: vec![] };
    let empty = Krate::default();
    for (t, s) in new.iter().enumerate() {
        let (n, o) = (&s.krate, old.iter().find(|o| o.kind == s.kind).map_or(&empty, |o| &o.krate));
        let twice: BTreeSet<String> = n.duplicate_ids().union(&o.duplicate_ids()).cloned().collect();
        let mut names: HashSet<&str> = HashSet::new();
        let before: HashMap<&str, &str> = o.values.iter().map(|v| (v.id.as_str(), v.norm.as_str())).collect();
        for v in &n.values {
            if before.get(v.id.as_str()) == Some(&v.norm.as_str()) || o.modules.is_empty() {
                continue;
            }
            if v.name.is_empty() {
                let f = &n.files[n.modules[v.module].file];
                c.notes.push(format!("NOT VERIFIED  {} {}:{}  code made by a macro call changed", v.head, f.rel, f.pos(v.at).0));
            } else {
                names.insert(&v.name);
            }
        }
        for ty in &n.types {
            let path = &n.modules[ty.module].path;
            if o.types.iter().any(|p| p.name == ty.name && o.modules[p.module].path == *path && p.norm != ty.norm) {
                names.insert(&ty.name);
            }
        }
        let old_fns: HashMap<&str, usize> = o.funcs.iter().enumerate().map(|(i, f)| (f.id.as_str(), i)).collect();
        for (i, f) in n.funcs.iter().enumerate().filter(|(_, f)| !f.is_test) {
            if twice.contains(&f.id) {
                if !o.funcs.iter().any(|p| p.id == f.id && p.norm == f.norm) {
                    c.notes.push(format!("NOT VERIFIED  {} {}  is defined more than once", f.id, n.at(f)));
                }
                continue;
            }
            let change = match old_fns.get(f.id.as_str()).map(|&p| &o.funcs[p]) {
                None => Change::Added,
                Some(p) if p.sig_norm != f.sig_norm => Change::Signature,
                Some(p) if p.norm != f.norm => Change::Edited,
                Some(_) => match f.mentions.iter().filter(|m| names.contains(m.as_str())).min() {
                    Some(m) => Change::Uses(m.clone()),
                    None => continue,
                },
            };
            c.fns.push(((t, i), change));
        }
        // A change must never go unmentioned, even where no function here can show its effect.
        for v in n.values.iter().filter(|v| names.contains(v.name.as_str()) && before.get(v.id.as_str()) != Some(&v.norm.as_str())) {
            if !o.modules.is_empty() && !n.funcs.iter().any(|f| !f.is_test && f.mentions.contains(&v.name)) {
                let f = &n.files[n.modules[v.module].file];
                c.notes.push(format!("NOT VERIFIED  {} {}:{}  changed, but no function here uses it", v.head, f.rel, f.pos(v.at).0));
            }
        }
        let known: HashSet<&str> = o.skipped.iter().map(|s| s.1.as_str()).collect();
        for (at, _) in n.skipped.iter().filter(|s| !o.modules.is_empty() && !known.contains(s.1.as_str())) {
            c.notes.push(format!("NOT VERIFIED  {at}  changed, but this code is not compiled on this machine"));
        }
        let ids: HashSet<&str> = n.funcs.iter().map(|f| f.id.as_str()).collect();
        for f in o.funcs.iter().filter(|f| !f.is_test && !ids.contains(f.id.as_str())) {
            c.notes.push(format!("REMOVED  {}{}", f.id, if f.is_pub { "  (was public)" } else { "" }));
        }
    }
    c
}

struct TestFn {
    /// False for helpers next to tests.
    is_test: bool,
    code: proc_macro2::TokenStream,
}

/// All tests of a package and the helper functions in test-only files and modules.
fn test_fns(root: &Path, pkg: &Package) -> BTreeMap<String, TestFn> {
    fn walk(items: &[syn::Item], at: &str, out: &mut BTreeMap<String, TestFn>) {
        for i in items {
            match i {
                syn::Item::Fn(f) => {
                    let is_test = f.attrs.iter().any(|a| a.path().segments.last().is_some_and(|s| s.ident == "test"));
                    if is_test || at.contains("test") {
                        let mut f = f.clone();
                        f.attrs.retain(|a| !a.path().is_ident("doc"));
                        out.insert(format!("{at}::{}", f.sig.ident), TestFn { is_test, code: quote::quote!(#f) });
                    }
                }
                syn::Item::Mod(m) => {
                    if let Some((_, items)) = &m.content {
                        walk(items, &format!("{at}::{}", m.ident), out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeMap::new();
    for file in rust_files(root, pkg) {
        if let Some(ast) = std::fs::read_to_string(root.join(&file)).ok().and_then(|t| syn::parse_file(&t.replace("\r\n", "\n")).ok()) {
            walk(&ast.items, &file, &mut out);
        }
    }
    out
}

/// All Rust files that belong to a package, relative to `root`.
pub fn rust_files(root: &Path, pkg: &Package) -> BTreeSet<String> {
    let (mut out, mut stack) = (BTreeSet::new(), vec![root.join(&pkg.dir)]);
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let (p, name) = (e.path(), e.file_name());
            if p.is_dir() {
                if name != "target" && !name.to_string_lossy().starts_with('.') && !p.join("Cargo.toml").exists() {
                    stack.push(p);
                }
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.insert(project::slashes(p.strip_prefix(root).unwrap_or(&p)));
            }
        }
    }
    out
}

/// Files of the package that no visible `mod` leads to, apart from tests and the like.
pub fn unseen(root: &Path, pkg: &Package, src: &[Source]) -> Vec<String> {
    let seen: HashSet<&str> = src.iter().flat_map(|s| &s.krate.files).map(|f| f.rel.as_str()).collect();
    let side = |f: &str| {
        let f = f.strip_prefix(&pkg.dir).unwrap_or(f).trim_start_matches('/');
        f.contains("test") || f.starts_with("benches/") || f.starts_with("examples/") || f == "build.rs"
    };
    rust_files(root, pkg).into_iter().filter(|f| !seen.contains(f.as_str()) && !side(f)).collect()
}

/// Tests that were edited or removed: a change there can hide a broken rule.
fn test_changes(new: &BTreeMap<String, TestFn>, old: &BTreeMap<String, TestFn>) -> Vec<String> {
    old.iter()
        .filter(|(_, t)| t.is_test)
        .filter_map(|(id, t)| match new.get(id) {
            None => Some(format!("TEST REMOVED  {id}")),
            Some(n) if n.code.to_string() != t.code.to_string() => Some(format!("TEST EDITED  {id}")),
            _ => None,
        })
        .collect()
}

/// Builds both copies from the earlier version, so that a later comparison only has to compile
/// what was edited in between.
pub fn warm(repo: &Repo, pkg: &Package, base: &Path, pure: &HashSet<String>) -> Result<(), Failure> {
    let src = load(base, pkg, &Setting::read(repo, pkg, Some(base), pure)).map_err(Failure::Tool)?;
    copy::build(repo, base, "new", pkg, &src, &Want { tests: true, ..Want::default() })?;
    copy::build(repo, base, "old", pkg, &src, &Want::default())?;
    Ok(())
}

pub fn analyze(repo: &Repo, pkg: &Package, base: Option<&Path>, o: &Opts) -> Result<Report, Failure> {
    let tool = Failure::Tool;
    let set = Setting::read(repo, pkg, base, &o.pure);
    let new = load(&repo.root, pkg, &set).map_err(tool)?;
    let old = base.map_or(Ok(vec![]), |b| load(b, pkg, &set)).map_err(tool)?;
    let mut report = Report::default();
    report.notes.extend(new.iter().flat_map(|s| &s.krate.warnings).map(|w| format!("NOT VERIFIED  {w}")));

    let tests = test_fns(&repo.root, pkg);
    // Example values from tests make far better inputs than chance alone, for dates for instance.
    let docs = new.iter().flat_map(|s| &s.krate.funcs).map(|f| &f.examples).filter(|e| !e.is_empty());
    let examples: Vec<(HashSet<String>, effects::Literals)> =
        tests.values().map(|t| &t.code).chain(docs).map(|c| (crate::index::words(c.clone()), effects::literals_in(c.clone()))).collect();
    let seeds = |name: &str| {
        let mut l = effects::Literals::default();
        examples.iter().filter(|(w, _)| w.contains(name)).for_each(|(_, x)| l.add(x.clone()));
        if l.seeds.is_empty() {
            examples.iter().for_each(|(_, x)| l.seeds.extend(x.seeds.iter().cloned()));
        }
        l
    };

    // 1. Which functions are concerned?
    let mut todo: Vec<(Fid, Change)> = vec![];
    if o.names.is_empty() {
        let c = changed(&new, &old);
        todo = c.fns;
        report.notes.extend(c.notes);
        if let Some(b) = base {
            report.notes.extend(test_changes(&tests, &test_fns(b, pkg)));
            for f in unseen(&repo.root, pkg, &new) {
                if !project::same_file(&repo.root.join(&f), &b.join(&f)) {
                    report.notes.push(format!("NOT VERIFIED  {f}  changed, but no visible `mod` declaration leads to it"));
                }
            }
            for f in [project::join(&pkg.dir, "Cargo.toml"), project::join(&repo.ws, "Cargo.lock"), project::join(&pkg.dir, "build.rs")] {
                if b.join(&f).is_file() && !project::same_file(&repo.root.join(&f), &b.join(&f)) {
                    report.notes.push(format!("NOT VERIFIED  {f}  changed; its effect is not compared"));
                }
            }
        }
    } else {
        for q in &o.names {
            // A plain word may name a function as well as a folder. The function comes first.
            let path = format!("/{}/", q.replace('\\', "/").trim_start_matches("./").trim_matches('/'));
            let is_path = q.contains(['/', '\\']) || q.ends_with(".rs") || new.iter().all(|s| s.krate.find_funcs(q).is_empty());
            for (t, s) in new.iter().enumerate() {
                let k = &s.krate;
                let in_file = |rel: &str| is_path && format!("/{rel}/").contains(&path);
                let by_file = (0..k.funcs.len()).filter(|&i| in_file(&k.file_of(&k.funcs[i]).rel));
                for i in k.find_funcs(q).into_iter().chain(by_file).filter(|&i| !k.funcs[i].is_test) {
                    if !todo.iter().any(|x| x.0 == (t, i)) {
                        todo.push(((t, i), Change::Named));
                    }
                }
            }
        }
    }

    // 2. Plan the comparison. Both versions must accept the same generated inputs.
    let twin = |f: Fid| -> Option<Fid> {
        let t = old.iter().position(|s| s.kind == new[f.0].kind)?;
        let id = &new[f.0].krate.funcs[f.1].id;
        old[t].krate.funcs.iter().position(|p| p.id == *id).map(|i| (t, i))
    };
    let (mut want_new, mut want_old) = (Want::default(), Want::default());
    let mut why: HashMap<Fid, String> = HashMap::new();
    let mut pairs: HashMap<Fid, Fid> = HashMap::new();
    let mut plan = |f: Fid, compare: bool, want_new: &mut Want, want_old: &mut Want| -> Result<(), String> {
        let mut lits = copy::plan_probe(&new[f.0].krate, f.1)?;
        if compare {
            let p = twin(f).ok_or("has no earlier version")?;
            let l = copy::plan_probe(&old[p.0].krate, p.1).map_err(|e| format!("{e} (earlier version)"))?;
            lits.add(l);
            lits.add(seeds(&new[f.0].krate.funcs[f.1].name));
            want_old.lits.insert(p, lits.clone());
            want_old.probe.push(p);
            pairs.insert(f, p);
        } else {
            lits.add(seeds(&new[f.0].krate.funcs[f.1].name));
        }
        want_new.lits.insert(f, lits);
        want_new.probe.push(f);
        Ok(())
    };
    let same_sig = |f: Fid| twin(f).is_some_and(|p| old[p.0].krate.funcs[p.1].sig_norm == new[f.0].krate.funcs[f.1].sig_norm);
    let compares = |f: Fid, c: &Change| match c {
        Change::Edited | Change::Uses(_) | Change::Calls(_) => o.diff,
        Change::Named => o.diff && same_sig(f),
        _ => false,
    };
    let mut queue: Vec<(Fid, String, usize)> = vec![];
    for (f, c) in &todo {
        if let Err(e) = plan(*f, compares(*f, c), &mut want_new, &mut want_old) {
            why.insert(*f, e);
        } else if *c != Change::Signature {
            continue;
        }
        queue.push((*f, new[f.0].krate.funcs[f.1].id.clone(), 0));
    }
    // A function that cannot be compared directly may still be visible through its callers.
    let mut seen: HashSet<Fid> = todo.iter().map(|t| t.0).collect();
    while let Some((f, origin, depth)) = queue.pop().filter(|_| o.diff && base.is_some()) {
        let k = &new[f.0].krate;
        for i in 0..k.funcs.len() {
            let g = &k.funcs[i];
            if depth >= 3 || g.is_test || !g.mentions.contains(&k.funcs[f.1].name) || !seen.insert((f.0, i)) || seen.len() > 200 {
                continue;
            }
            let c = Change::Calls(origin.clone());
            match () {
                _ if same_sig((f.0, i)) && plan((f.0, i), true, &mut want_new, &mut want_old).is_ok() => todo.push(((f.0, i), c)),
                _ => queue.push(((f.0, i), origin.clone(), depth + 1)),
            }
        }
    }
    let mut no_break: HashMap<Fid, String> = HashMap::new();
    if o.strength {
        for (f, _) in todo.iter().filter(|t| !matches!(t.1, Change::Calls(_))) {
            let k = &new[f.0].krate;
            // Broken code must never get near files, processes or the network.
            let no = mutate::refuse(&k.funcs[f.1]).map(str::to_string).or_else(|| match effects::runnable(k, f.1) {
                Ok(r) if r.uses_unsafe => Some("uses `unsafe`".into()),
                r => r.err(),
            });
            match no {
                Some(e) => drop(no_break.insert(*f, e)),
                None => want_new.mutate.push(*f),
            }
        }
    }
    if todo.is_empty() {
        return Ok(report);
    }

    // 3. Build and observe.
    let has_work = !want_new.probe.is_empty() || !want_new.mutate.is_empty();
    let build = |from: &Path, name: &str, src: &[Source], w: &Want| copy::build(repo, from, name, pkg, src, w);
    let now = if has_work { Some(build(&repo.root, "new", &new, &want_new)?) } else { None };
    let was = match base.filter(|_| !want_old.probe.is_empty()) {
        Some(b) => match build(b, "old", &old, &want_old) {
            Ok(c) => Ok(Some(c)),
            Err(Failure::Tool(e)) => return Err(Failure::Tool(e)),
            Err(Failure::Code(e)) => {
                let why = e.first().map(|d| d.render().lines().next().unwrap_or_default().to_string()).unwrap_or_default();
                Err(format!("the earlier version does not compile: {}", run::cut(&why, 200)))
            }
        },
        None => Ok(None),
    };
    let serial = AtomicU32::new(0);
    let scratch = || -> PathBuf { repo.work.join(format!("out.{}", serial.fetch_add(1, Ordering::Relaxed))) };
    let observe = |c: &Copy, f: Fid, known: Option<&Trace>| {
        let one = run::probe(c, f, o.inputs, None, known, &scratch());
        let two = run::probe(c, f, o.inputs, None, Some(&one), &scratch());
        run::settle(one, &two)
    };
    let probed: Vec<Fid> = now.iter().flat_map(|c| c.probes.keys().copied()).collect();
    let mut traces: HashMap<Fid, (Trace, usize)> = match &now {
        Some(c) => probed.iter().copied().zip(run::parallel(&probed, o.jobs, |f| observe(c, *f, None))).collect(),
        None => HashMap::new(),
    };
    let both: Vec<(Fid, Fid)> = pairs.iter().map(|(a, b)| (*a, *b)).collect();
    let mut earlier: HashMap<Fid, (Trace, usize)> = match &was {
        Ok(Some(c)) => both.iter().map(|p| p.0).zip(run::parallel(&both, o.jobs, |p| observe(c, p.1, traces.get(&p.0).map(|t| run::unbuilt(&t.0)).as_ref()))).collect(),
        _ => HashMap::new(),
    };
    if let (Some(n), Ok(Some(w))) = (&now, &was) {
        let sure = run::parallel(&both, o.jobs, |(f, p)| {
            let (Some(a), Some(b)) = (earlier.get(f), traces.get(f)) else { return None };
            let (mut a, mut b) = (a.clone(), b.clone());
            let (first, second) = (a.0.clone(), b.0.clone());
            run::confirm(w, *p, &mut a.0, &second, &scratch());
            run::confirm(n, *f, &mut b.0, &first, &scratch());
            Some((*f, a, b))
        });
        for (f, a, b) in sure.into_iter().flatten() {
            earlier.insert(f, a);
            traces.insert(f, b);
        }
    }
    let mut strong = match &now {
        Some(c) if !want_new.mutate.is_empty() => strength(c, &new, &want_new.mutate, &traces, o, &scratch, &mut report.notes),
        _ => HashMap::new(),
    };

    // 4. Report.
    for (f, c) in todo {
        let k = &new[f.0].krate;
        let refused = |c: Option<&Copy>, f: Fid| c.and_then(|c| c.refused.get(&f).cloned());
        let reason = why.get(&f).cloned().or_else(|| refused(now.as_ref(), f));
        let compared = compares(f, &c);
        let diff = compared.then(|| {
            if let Some(e) = &reason {
                return Err(e.clone());
            }
            let old_copy = was.as_ref().map_err(String::clone)?;
            if let Some(e) = pairs.get(&f).and_then(|p| refused(old_copy.as_ref(), *p)) {
                return Err(format!("{e} (earlier version)"));
            }
            let (Some(a), Some(b)) = (earlier.get(&f), traces.get(&f)) else { return Err("was not run".into()) };
            let d = Differs { cmp: run::compare(&a.0, &b.0), unstable: (a.1, b.1) };
            if d.cmp.inputs == 0 {
                return Err(match () {
                    _ if d.unstable != (0, 0) => "gives a different result on every run".into(),
                    _ if run::is_empty(&a.0) && run::is_empty(&b.0) => "no valid input could be generated".to_string(),
                    _ => "the versions build different inputs, because a type or constructor changed".into(),
                });
            }
            Ok(d)
        });
        let panics = (!compared && matches!(c, Change::Added | Change::Signature | Change::Named)).then(|| {
            if let Some(e) = &reason {
                return Err(e.clone());
            }
            let t = traces.get(&f).map(|t| &t.0).filter(|t| !run::is_empty(t)).ok_or("no valid input could be generated")?;
            let bad = |s: &&run::Seen| !matches!(s.outcome, Outcome::Value(_) | Outcome::Unbuilt);
            let mut kinds: BTreeMap<String, Vec<&run::Seen>> = BTreeMap::new();
            t.values().filter(bad).for_each(|s| kinds.entry(s.outcome.show().chars().filter(|c| !c.is_numeric()).collect()).or_default().push(s));
            let ex = kinds.into_values().filter_map(|v| v.into_iter().min_by_key(|s| s.input.len()));
            Ok((t.len() - run::unbuilt(t).len(), ex.map(|s| Example { input: s.input.clone(), was: s.outcome.clone(), now: s.outcome.clone() }).collect()))
        });
        let strength = match (no_break.remove(&f), strong.remove(&f)) {
            (Some(e), _) => Some(Err(e)),
            (_, s) => s.map(Ok),
        };
        let func = &k.funcs[f.1];
        report.fns.push(FnReport { id: func.id.clone(), at: k.at(func), change: c, diff, panics, strength });
    }
    Ok(report)
}

struct TestRun {
    exe: usize,
    /// Empty means every test of the executable.
    names: Vec<String>,
    reached: HashSet<u32>,
    time: Duration,
}

fn run_tests(c: &Copy, exe: usize, names: &[String], env: &[(&str, String)], limit: Duration) -> Exit {
    let mut args = vec!["--test-threads=1", "--skip", "__yacel"];
    if !names.is_empty() {
        args.push("--exact");
        args.extend(names.iter().map(String::as_str));
    }
    project::run(&c.exes[exe].path, &c.cwd, &args, env, None, |t| t < limit)
}

fn strength(
    c: &Copy,
    src: &[Source],
    funcs: &[Fid],
    traces: &HashMap<Fid, (Trace, usize)>,
    o: &Opts,
    scratch: &(dyn Fn() -> PathBuf + Sync),
    notes: &mut Vec<String>,
) -> HashMap<Fid, Strength> {
    // Learn which test reaches which place, so that each change runs only the tests that matter.
    if !c.lost.is_empty() {
        notes.push(format!("NOT USED to measure strength, because it cannot be built with yacel's additions: {}", c.lost.join(", ")));
    }
    let mut units: Vec<(usize, Vec<String>)> = vec![];
    for (i, e) in c.exes.iter().enumerate() {
        let tests: Vec<String> = copy::list_tests(&e.path, &c.cwd).into_iter().filter(|t| !t.contains("__yacel")).collect();
        units.extend(tests.into_iter().map(|t| (i, vec![t])));
    }
    let tests = units.len();
    if tests > 400 {
        let exes: BTreeSet<usize> = units.iter().map(|u| u.0).collect();
        units = exes.into_iter().map(|e| (e, vec![])).collect();
    }
    let runs = run::parallel(&units, o.jobs, |(exe, names)| {
        let file = scratch();
        let start = Instant::now();
        let exit = run_tests(c, *exe, names, &[("YACEL_TRACE", project::slashes(&file))], o.budget.max(Duration::from_secs(5)));
        let time = start.elapsed();
        let reached = std::fs::read_to_string(&file).unwrap_or_default().lines().filter_map(|l| l.parse().ok()).collect();
        let _ = std::fs::remove_file(&file);
        (exit, TestRun { exe: *exe, names: names.clone(), reached, time })
    });
    for (exit, text) in [(Exit::Failed, "FAILING TESTS, ignored when measuring strength"), (Exit::TimedOut, "SLOW TESTS, not used to measure strength")] {
        let names: Vec<&str> = runs.iter().filter(|r| r.0 == exit).flat_map(|r| &r.1.names).map(String::as_str).collect();
        if !names.is_empty() {
            notes.push(format!("{text}: {}", run::cut(&names.join(", "), 300)));
        }
    }
    let runs: Vec<TestRun> = runs.into_iter().filter(|r| r.0 == Exit::Ok).map(|r| r.1).collect();

    let mut order: Vec<&(usize, Mutant)> = c.mutants.iter().collect();
    // If time runs out, what was tried should be spread over all functions.
    order.sort_by_key(|(_, m)| m.id.wrapping_mul(2_654_435_761));
    let start = Instant::now();
    enum Fate {
        NotRun,
        Caught,
        Missed { covered: bool, witness: Option<Example>, silent: bool },
    }
    let fates = run::parallel(&order, o.jobs, |(t, m)| {
        if start.elapsed() > o.budget {
            return Fate::NotRun;
        }
        let site = c.site_of.get(&m.id).copied().unwrap_or(m.id);
        // Quick tests first: they catch most faults, and slow ones are then not needed.
        let mut by_exe: BTreeMap<(bool, usize), (Vec<String>, Duration)> = BTreeMap::new();
        for r in runs.iter().filter(|r| r.reached.contains(&site)) {
            let e = by_exe.entry((r.time > Duration::from_millis(500), r.exe)).or_default();
            e.0.extend(r.names.iter().cloned());
            e.1 += r.time;
        }
        let mut exes: Vec<_> = by_exe.iter().collect();
        exes.sort_by_key(|e| (e.0 .0, e.1 .1));
        for ((_, exe), (names, time)) in &exes {
            let left = o.budget.saturating_sub(start.elapsed());
            let limit = *time * 10 + Duration::from_secs(1);
            match run_tests(c, *exe, names, &[("YACEL_MUTANT", m.id.to_string())], limit.min(left)) {
                Exit::Ok => {}
                // Stopped by the budget, not by the fault.
                Exit::TimedOut if left < limit => return Fate::NotRun,
                _ => return Fate::Caught,
            }
        }
        let f = (*t, m.func);
        let normal = traces.get(&f).filter(|t| !run::is_empty(&t.0));
        let d = normal.map(|n| run::compare(&n.0, &run::probe(c, f, o.inputs, Some(m.id), Some(&n.0), &scratch())));
        let silent = d.as_ref().is_some_and(|d| d.differ == 0 && d.inputs >= 100);
        let witness = d.and_then(|d| d.examples.into_iter().map(|e| e.1).min_by_key(|e| e.input.len()));
        Fate::Missed { covered: !exes.is_empty(), witness, silent }
    });
    let mut out: HashMap<Fid, Strength> = funcs.iter().map(|f| (*f, Strength { tests, ..Strength::default() })).collect();
    for ((t, m), fate) in order.into_iter().zip(fates) {
        let Some(s) = out.get_mut(&(*t, m.func)) else { continue };
        s.total += 1;
        match fate {
            Fate::NotRun => s.not_run += 1,
            Fate::Caught => s.caught += 1,
            Fate::Missed { silent: true, .. } => s.silent += 1,
            Fate::Missed { covered, witness, .. } => {
                let k = &src[*t].krate;
                let at = k.file_of(&k.funcs[m.func]).pos(m.at);
                s.survivors.push(Survivor { at, what: m.what.clone(), covered, witness });
            }
        }
    }
    out.values_mut().for_each(|s| s.survivors.sort_by_key(|s| s.at));
    out
}
