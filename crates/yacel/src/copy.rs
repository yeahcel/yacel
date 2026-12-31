//! Builds an instrumented copy of a package and removes generated code the compiler rejects.

use crate::diag::Diag;
use crate::effects::Literals;
use crate::gen::{self, Planner, TypeImpl};
use crate::index::Krate;
use crate::mutate::{self, Mutant, Site};
use crate::project::{self, Kind, Package, Repo, TestExe};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Target number and function number.
pub type Fid = (usize, usize);

pub struct Source {
    pub kind: Kind,
    pub krate: Krate,
}

#[derive(Default)]
pub struct Want {
    pub probe: Vec<Fid>,
    pub mutate: Vec<Fid>,
    /// Extra literals per function, so that two versions receive the same inputs.
    pub lits: HashMap<Fid, Literals>,
    /// Build the project's own tests even when nothing is mutated.
    pub tests: bool,
}

pub struct Probe {
    pub exe: PathBuf,
    pub test: String,
}

pub struct Copy {
    pub cwd: PathBuf,
    pub exes: Vec<TestExe>,
    pub probes: HashMap<Fid, Probe>,
    pub refused: HashMap<Fid, String>,
    pub mutants: Vec<(usize, Mutant)>,
    /// The id a mutant's place reports when it is reached.
    pub site_of: HashMap<u32, u32>,
    /// Integration tests that could not be built together with this tool's additions.
    pub lost: Vec<String>,
}

pub enum Failure {
    /// The code itself does not compile.
    Code(Vec<Diag>),
    Tool(String),
}

#[derive(Clone, Debug)]
enum Mark {
    Probe(Fid),
    Impl(usize, TypeImpl),
    Mutant(u32),
    Func(Fid),
}

/// Literals a probe of this function would use, or why it cannot be probed.
pub fn plan_probe(k: &Krate, func: usize) -> Result<Literals, String> {
    let none = HashSet::new();
    let mut p = Planner::new(k, &none);
    if k.duplicate_ids().contains(&k.funcs[func].id) {
        return Err("is defined more than once".into());
    }
    p.probe(func).map(|_| p.lits)
}

const RUNTIME: &str = include_str!("runtime.rs");
const CAP: &str = include_str!("alloc_cap.rs");

struct Banned {
    probes: HashMap<Fid, String>,
    impls: HashMap<usize, HashSet<TypeImpl>>,
    mutants: HashSet<u32>,
}

type Marks = HashMap<String, Vec<(Range<usize>, Mark)>>;

struct Assembled {
    files: BTreeMap<String, String>,
    marks: Marks,
    probes: Vec<(Fid, String)>,
    /// Hash of all generated files, compiled into the runtime.
    tag: String,
}

fn assemble(src: &[Source], want: &Want, sites: &[(Fid, Vec<Site>)], tests: bool, ban: &mut Banned) -> Assembled {
    let mut a = Assembled { files: BTreeMap::new(), marks: HashMap::new(), probes: vec![], tag: String::new() };
    for (t, s) in src.iter().enumerate() {
        let k = &s.krate;
        let mut inserts: Vec<(usize, Range<usize>, String, Vec<Mark>)> = vec![]; // file, text to replace, code, marks
        let mut touched = sites.iter().any(|(f, s)| f.0 == t && !s.is_empty());
        let empty = HashSet::new();
        let banned_impls = ban.impls.get(&t).unwrap_or(&empty);
        let mut planner = Planner::new(k, banned_impls);
        for &fid in want.probe.iter().filter(|f| f.0 == t) {
            if ban.probes.contains_key(&fid) {
                continue;
            }
            let f = &k.funcs[fid.1];
            planner.lits = want.lits.get(&fid).cloned().unwrap_or_default();
            let body = match planner.probe(fid.1) {
                Ok(b) => b,
                Err(e) => {
                    ban.probes.insert(fid, e);
                    continue;
                }
            };
            let m = &k.modules[f.module];
            let name = format!("__yacel_p{}", fid.1);
            let lits = gen::literals(&planner.lits);
            let code = format!("{}#[cfg(test)] #[test] #[allow(warnings)] fn {name}() {{ crate::__yacel::drive({lits}, |r, t| {{\n{body}}}) }}\n", f.cfg);
            inserts.push((m.file, m.insert_at..m.insert_at, code, vec![Mark::Probe(fid)]));
            let path: Vec<&str> = m.path.iter().map(String::as_str).chain([name.as_str()]).collect();
            a.probes.push((fid, path.join("::")));
            touched = true;
        }
        if !touched {
            continue;
        }
        for (module, ti, code) in planner.impls {
            let m = &k.modules[module];
            inserts.push((m.file, m.insert_at..m.insert_at, format!("#[cfg(test)] #[allow(warnings)] {code}\n"), vec![Mark::Impl(t, ti)]));
        }
        let cap = if k.files.iter().any(|f| f.text.contains("global_allocator")) {
            String::new()
        } else {
            format!("#[cfg(test)] #[allow(warnings)] mod __yacel_cap {{\n{CAP}\n}}\n")
        };
        let rt = format!("#[doc(hidden)] #[allow(warnings)] pub mod __yacel {{\n{RUNTIME}\n}}\n{cap}");
        let top = k.modules[0].insert_at;
        inserts.push((k.modules[0].file, top..top, rt, vec![]));
        for (file, place) in k.test_mods.iter().filter(|_| !tests) {
            let text = &k.files[*file].text[place.clone()];
            // Lines keep their numbers.
            let code = if text == ";" { "{}".into() } else { "\n".repeat(text.matches('\n').count()) };
            inserts.push((*file, place.clone(), code, vec![]));
        }

        for (n, file) in k.files.iter().enumerate() {
            let mut here: Vec<_> = inserts.iter().filter(|i| i.0 == n).collect();
            let mut funcs: Vec<_> = sites.iter().filter(|(f, _)| f.0 == t && k.modules[k.funcs[f.1].module].file == n).collect();
            if (here.is_empty() && funcs.is_empty()) || a.files.contains_key(&file.rel) {
                continue;
            }
            here.sort_by_key(|i| i.1.start);
            funcs.sort_by_key(|(f, _)| k.funcs[f.1].start);
            let (mut out, mut at) = (String::new(), 0);
            let marks = a.marks.entry(file.rel.clone()).or_default();
            let mut fi = funcs.into_iter().peekable();
            let mut ii = here.into_iter().peekable();
            loop {
                // Inserts sit between functions, so taking the earlier position first is enough.
                let next_f = fi.peek().map(|(f, _)| k.funcs[f.1].start);
                let next_i = ii.peek().map(|i| i.1.start);
                if let (Some(f), true) = (next_f, next_i.is_none_or(|i| next_f.is_some_and(|f| f < i))) {
                    let Some((fid, sites)) = fi.next() else { break };
                    if f < at {
                        continue; // nested function, already copied with its parent
                    }
                    let end = k.funcs[fid.1].end;
                    out.push_str(&file.text[at..f]);
                    let start = out.len();
                    let mut order: Vec<&Site> = sites.iter().collect();
                    mutate::sort(&mut order);
                    mutate::render(&file.text, f..end, &order, &ban.mutants, &mut out, &mut |r, id| marks.push((r, Mark::Mutant(id))));
                    marks.push((start..out.len(), Mark::Func(*fid)));
                    at = end;
                } else if let Some((_, pos, code, owner)) = ii.next() {
                    out.push_str(&file.text[at..pos.start]);
                    at = pos.end;
                    if pos.is_empty() {
                        // The file may end in a comment without a line break.
                        out.push('\n');
                    }
                    let start = out.len();
                    out.push_str(code);
                    owner.iter().for_each(|m| marks.push((start..out.len(), m.clone())));
                } else {
                    break;
                }
            }
            out.push_str(&file.text[at..]);
            a.files.insert(file.rel.clone(), out);
        }
    }
    let mut h = DefaultHasher::new();
    a.files.hash(&mut h);
    a.tag = format!("{:016x}", h.finish());
    a.files.values_mut().for_each(|f| *f = f.replace("@TAG@", &a.tag));
    a
}

/// Removes generated code responsible for the errors. False when the user's own code is at fault.
fn ban_culprits(errors: &[Diag], marks: &Marks, sites: &[(Fid, Vec<Site>)], ban: &mut Banned) -> bool {
    let mut progress = false;
    for d in errors {
        let found = |primary: bool| {
            d.spans.iter().filter(|s| s.primary == primary).find_map(|s| {
                let hits = marks.get(&s.file)?.iter().filter(|(r, _)| r.start <= s.start && s.start < r.end.max(r.start + 1));
                hits.min_by_key(|(r, _)| r.len()).map(|m| m.1.clone())
            })
        };
        let hit = match (found(true), found(false)) {
            // Prefer the precise culprit over "somewhere in this function".
            (Some(Mark::Func(_)) | None, Some(m)) => Some(m),
            (m, _) => m,
        };
        progress |= match hit {
            Some(Mark::Probe(f)) => ban.probes.insert(f, format!("generated check does not compile: {}", d.message)).is_none(),
            Some(Mark::Impl(t, i)) => ban.impls.entry(t).or_default().insert(i),
            Some(Mark::Mutant(id)) => ban.mutants.insert(id),
            Some(Mark::Func(f)) => {
                let before = ban.mutants.len();
                ban.mutants.extend(sites.iter().filter(|s| s.0 == f).flat_map(|s| &s.1).flat_map(|s| &s.alts).map(|a| a.0));
                ban.mutants.len() > before
            }
            None => false,
        };
    }
    progress
}

/// Errors that appear only when a generic is filled in point at the user's code. The concrete
/// types were this tool's choice, so give up on the checks that made one.
fn ban_generic(src: &[Source], want: &Want, errors: &[Diag], ban: &mut Banned) -> bool {
    let why = errors.first().map(|e| e.message.clone()).unwrap_or_default();
    let mut progress = false;
    for f in &want.probe {
        let func = &src[f.0].krate.funcs[f.1];
        let mut params = func.owner.iter().flat_map(|o| &o.generics.params).chain(&func.sig.generics.params);
        if params.any(|p| !matches!(p, syn::GenericParam::Lifetime(_))) && !ban.probes.contains_key(f) {
            ban.probes.insert(*f, format!("no fitting concrete type was found: {why}"));
            progress = true;
        }
    }
    progress
}

pub fn list_tests(exe: &Path, cwd: &Path) -> Vec<String> {
    let out = Command::new(exe).args(["--list", "--format", "terse"]).current_dir(cwd).env_remove("YACEL_OUT").output();
    let out = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    out.lines().filter_map(|l| l.strip_suffix(": test")).map(str::to_string).collect()
}

pub fn build(repo: &Repo, from: &Path, name: &str, pkg: &Package, src: &[Source], want: &Want) -> Result<Copy, Failure> {
    repo.seed(name, if name == "new" { "old" } else { "new" }).map_err(Failure::Tool)?;
    let mut next = 1;
    let (mut sites, mut mutants) = (vec![], vec![]);
    for &(t, f) in &want.mutate {
        let (s, m) = mutate::find(&src[t].krate, f, &mut next);
        sites.push(((t, f), s));
        mutants.extend(m.into_iter().map(|m| (t, m)));
    }
    let mut ban = Banned { probes: HashMap::new(), impls: HashMap::new(), mutants: HashSet::new() };
    let mut round = 0;
    // The project's own tests are needed only to judge them. Compiling them can take longer than
    // everything else.
    let all = want.tests || !want.mutate.is_empty();
    let mut tests = all;
    let (dest, exes, lost, planned, tag) = loop {
        let a = assemble(src, want, &sites, tests, &mut ban);
        let dest = repo.materialize(from, name, &a.files).map_err(Failure::Tool)?;
        match repo.build_tests(&dest, pkg, all) {
            Ok((exes, lost)) => break (dest, exes, lost, a.probes, a.tag),
            Err(errors) => {
                let culprits = ban_culprits(&errors, &a.marks, &sites, &mut ban);
                if !culprits && !tests {
                    // Something outside the test modules uses them.
                    tests = true;
                    continue;
                }
                if round >= 12 || !(culprits || ban_generic(src, want, &errors, &mut ban)) {
                    return Err(Failure::Code(errors));
                }
                round += 1;
                if std::env::var_os("YACEL_VERBOSE").is_some() {
                    eprintln!("yacel: {name} round {round}: {} errors in generated code", errors.len());
                    errors.iter().for_each(|e| eprintln!("{}", e.render()));
                }
            }
        }
    };
    let cwd = dest.join(&pkg.dir);
    let mut probes = HashMap::new();
    for exe in &exes {
        let Some(t) = src.iter().position(|s| Some(&s.kind) == exe.kind.as_ref()) else { continue };
        let names: HashSet<String> = list_tests(&exe.path, &cwd).into_iter().collect();
        if names.contains("__yacel::tag") {
            let file = repo.work.join("out.tag");
            let _ = std::fs::remove_file(&file);
            let env = [("YACEL_OUT", project::slashes(&file))];
            project::run(&exe.path, &cwd, &["--exact", "__yacel::tag"], &env, None, |t| t.as_secs() < 60);
            if std::fs::read_to_string(&file).ok().as_ref() != Some(&tag) {
                return Err(Failure::Tool(format!("internal error: {} was not built from the expected source", exe.path.display())));
            }
        } else if planned.iter().any(|p| p.0 .0 == t) {
            return Err(Failure::Tool(format!("internal error: {} has no version tag", exe.path.display())));
        }
        for (fid, test) in planned.iter().filter(|p| p.0 .0 == t && names.contains(&p.1)) {
            probes.insert(*fid, Probe { exe: exe.path.clone(), test: test.clone() });
        }
    }
    for (fid, _) in &planned {
        if !probes.contains_key(fid) {
            ban.probes.insert(*fid, "is not compiled in this configuration".into());
        }
    }
    mutants.retain(|(_, m)| !ban.mutants.contains(&m.id));
    // Only a probe that exists proves that conditional code was compiled at all.
    mutants.retain(|(t, m)| !src[*t].krate.funcs[m.func].gated || probes.contains_key(&(*t, m.func)));
    let mut site_of = HashMap::new();
    for s in sites.iter().flat_map(|s| &s.1) {
        let mut ids = s.alts.iter().map(|a| a.0).filter(|id| !ban.mutants.contains(id)).peekable();
        let Some(&first) = ids.peek() else { continue };
        site_of.extend(ids.map(|id| (id, first)));
    }
    Ok(Copy { cwd, exes, probes, refused: ban.probes, mutants, site_of, lost })
}
