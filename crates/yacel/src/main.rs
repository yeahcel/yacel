//! `yacel`: tells a coding agent (or a person) what an edit to Rust code really changed.

mod analyze;
mod copy;
mod diag;
mod effects;
mod gen;
mod index;
mod mutate;
mod outline;
mod project;
mod run;

use analyze::{Change, FnReport, Opts, Report};
use copy::Failure;
use diag::Diag;
use project::{Package, Repo};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

const HELP: &str = "\
yacel: what did this edit really change, and would the tests notice?

  yacel verify  [--base REV]            compile, test, compare behaviour, measure the tests
  yacel check   [--fix]                 compiler errors, compact; --fix applies rustc's certain fixes
  yacel diff    [--base REV] [FN..]     old and new version of each changed function on the same random inputs
  yacel strength [--base REV] [FN..]    break changed functions on purpose; list what no test notices
  yacel outline [PATH|NAME] [--pub]     signatures and types without bodies

FN is `total`, `Cart::total`, `pricing::Cart::total`, `src/pricing.rs` or `src/`. Without FN: everything changed since REV.

  --base REV     git revision to compare with (default HEAD)
  -p NAME        only this package
  -n N           random inputs per function (default 1000)
  -j N           parallel test processes (default: number of cores)
  --pure CRATE   trust this dependency to have no side effects; repeatable
  --budget SEC   stop trying further changes after this time (default 120)

Exit code: 0 nothing found, 1 something found, 2 yacel could not do its work.
`verify` returns 1 only for compile errors and failing tests; the rest is for you to judge.
Your files are never modified, except by `check --fix`. Copies are built in target/yacel.
Functions that may touch files, processes, the network or `unsafe` are never run on random input.";

struct Args {
    cmd: String,
    names: Vec<String>,
    base: String,
    package: Option<String>,
    pure: std::collections::HashSet<String>,
    inputs: u64,
    jobs: usize,
    budget: u64,
    fix: bool,
    public: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let jobs = std::thread::available_parallelism().map_or(2, |n| n.get());
    let mut a = Args {
        cmd: it.next().unwrap_or_default(),
        names: vec![],
        base: "HEAD".into(),
        package: None,
        pure: Default::default(),
        inputs: 1000,
        jobs,
        budget: 120,
        fix: false,
        public: false,
    };
    while let Some(x) = it.next() {
        let mut value = || it.next().ok_or(format!("{x} needs a value"));
        let number = |v: String| v.parse::<u64>().map_err(|_| format!("`{v}` is not a number"));
        match x.as_str() {
            "--base" => a.base = value()?,
            "-p" => a.package = Some(value()?),
            "-n" => a.inputs = number(value()?)?.max(1),
            "-j" => a.jobs = number(value()?)?.max(1) as usize,
            "--budget" => a.budget = number(value()?)?,
            "--pure" => drop(a.pure.insert(value()?.replace('-', "_"))),
            "--fix" => a.fix = true,
            "--pub" => a.public = true,
            "-h" | "--help" => a.cmd = "help".into(),
            f if f.starts_with('-') => return Err(format!("unknown option {f}")),
            _ => a.names.push(x),
        }
    }
    Ok(a)
}

fn print_diags(diags: &[Diag]) {
    let errors = diags.iter().filter(|d| d.is_error()).count();
    // Warnings only matter once the code compiles.
    let show: Vec<&Diag> = diags.iter().filter(|d| errors == 0 || d.is_error()).collect();
    for d in show.iter().take(20) {
        println!("{}", d.render());
    }
    if show.len() > 20 {
        println!("... {} more", show.len() - 20);
    }
}

fn check(repo: &Repo, pkgs: &[Package], fix: bool) -> Result<Vec<Diag>, String> {
    let mut fixed = 0;
    loop {
        let mut cmd = project::cargo();
        cmd.args(["check", "--all-targets", "--message-format=json"]).current_dir(repo.root.join(&repo.ws));
        pkgs.iter().for_each(|p| {
        cmd.args(["-p", &p.spec]);
    });
        let out = cmd.output().map_err(|e| format!("cannot run cargo: {e}"))?;
        let mut diags = diag::parse(&out.stdout, &repo.ws);
        if !out.status.success() && !diags.iter().any(Diag::is_error) {
            diags.push(Diag::plain(String::from_utf8_lossy(&out.stderr).trim().to_string()));
        }
        let n = if fix && fixed < 100 { diag::apply(&repo.root, &diags)? } else { 0 };
        if n == 0 {
            if fixed > 0 {
                println!("fixed {fixed}");
            }
            return Ok(diags);
        }
        fixed += n;
    }
}

/// Runs the project's own tests in place and returns the failures.
fn test(repo: &Repo, pkgs: &[Package]) -> Result<(usize, Vec<String>), String> {
    let mut cmd = project::cargo();
    cmd.args(["test", "--no-fail-fast"]).current_dir(repo.root.join(&repo.ws));
    pkgs.iter().for_each(|p| {
        cmd.args(["-p", &p.spec]);
    });
    let out = cmd.output().map_err(|e| format!("cannot run cargo: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let (mut passed, mut failed) = (0, vec![]);
    for l in text.lines().filter_map(|l| l.strip_prefix("test ")) {
        if l.ends_with("... ok") {
            passed += 1;
        } else if let Some(name) = l.strip_suffix(" ... FAILED") {
            // The panic text of the test, without the backtrace hint.
            let head = format!("---- {name} stdout ----\n");
            let why = text.split(&head).nth(1).unwrap_or_default().split("\n\n").next().unwrap_or_default();
            let why: Vec<&str> = why.lines().filter(|l| !l.trim().is_empty() && !l.starts_with("note:")).collect();
            failed.push(format!("{name}\n  {}", run::cut(&why.join("\n  "), 600)));
        }
    }
    if !out.status.success() && failed.is_empty() {
        failed.push(run::cut(String::from_utf8_lossy(&out.stderr).trim(), 2000));
    }
    Ok((passed, failed))
}

struct Shown {
    diff: bool,
    strength: bool,
}

/// Prints one function. Returns true when there is something to look at.
fn print_fn(f: &FnReport, inputs: u64, show: &Shown) -> bool {
    let mut lines: Vec<String> = vec![];
    let (mut facts, mut found): (Vec<String>, bool) = (vec![], false);
    let origin = match &f.change {
        Change::Uses(x) => format!("  (uses changed `{x}`)"),
        Change::Calls(x) => format!("  (calls changed `{x}`)"),
        Change::Signature => "  (signature changed)".into(),
        Change::Added => "  (new)".into(),
        _ => String::new(),
    };
    match &f.diff {
        Some(Ok(d)) if d.cmp.differ > 0 => {
            found = true;
            facts.push(format!("DIFFERS on {} of {} inputs", d.cmp.differ, d.cmp.inputs));
            for (n, e) in d.cmp.examples.iter().take(5) {
                lines.push(format!("  {n} inputs, e.g. {}\n    was {}\n    now {}", run::cut(&e.input, 300), e.was.show(), e.now.show()));
            }
        }
        Some(Ok(d)) => facts.push(format!("same on {} inputs", d.cmp.inputs)),
        Some(Err(e)) => facts.push(format!("behaviour NOT COMPARED: {e}")),
        None => {}
    }
    if let Some(Ok(d)) = &f.diff {
        if d.unstable.1 > d.unstable.0 {
            found = true;
            lines.push(format!("  {} inputs now give a different result on every run", d.unstable.1));
        }
        if d.cmp.hidden > 0 {
            lines.push(format!("  {} results contain a part that cannot be compared", d.cmp.hidden));
        }
        if d.cmp.inputs * 4 < inputs as usize && d.unstable == (0, 0) {
            lines.push("  few inputs were usable, so this is weak evidence".into());
        }
    }
    if show.diff {
        match &f.panics {
            Some(Ok((n, ex))) if ex.is_empty() => facts.push(format!("no panic on {n} inputs")),
            Some(Ok((n, ex))) => {
                found = true;
                facts.push(format!("PANICS on some of {n} inputs"));
                ex.iter().take(3).for_each(|e| lines.push(format!("  e.g. {}\n    {}", run::cut(&e.input, 300), e.now.show())));
            }
            Some(Err(e)) => facts.push(format!("NOT RUN: {e}")),
            None => {}
        }
    }
    match &f.strength {
        Some(Err(e)) if show.strength => facts.push(format!("tests NOT MEASURED: {e}")),
        Some(Ok(s)) if s.total == 0 => facts.push("nothing to break".into()),
        Some(Ok(s)) => {
            let tried = s.total - s.not_run;
            facts.push(format!("tests catch {} of {tried} deliberate faults", s.caught));
            if s.not_run > 0 {
                facts.push(format!("{} not tried, out of time", s.not_run));
            }
            if s.silent > 0 {
                facts.push(format!("{} made no difference on random inputs", s.silent));
            }
            let missed: Vec<_> = s.survivors.iter().collect();
            found |= !missed.is_empty();
            if !missed.is_empty() && missed.iter().all(|m| !m.covered) && s.caught == 0 {
                lines.push(if s.tests == 0 { "  the package has no tests".into() } else { "  no test runs this function".into() });
            }
            // Faults with a concrete input are the easiest to turn into a test.
            let mut order = missed;
            order.sort_by_key(|m| (m.witness.is_none(), !m.covered));
            for m in order.iter().take(8) {
                lines.push(format!("  {}:{} {}{}", m.at.0, m.at.1, m.what, if m.covered { "" } else { "  (never reached by a test)" }));
                if let Some(w) = &m.witness {
                    lines.push(format!("    unnoticed, e.g. {}\n      current {}\n      faulty  {}", run::cut(&w.input, 200), w.was.show(), w.now.show()));
                }
            }
            if order.len() > 8 {
                lines.push(format!("  ... {} more", order.len() - 8));
            }
        }
        _ => {}
    }
    println!("{} {}{origin}\n  {}", f.id, f.at, facts.join(" | "));
    lines.iter().for_each(|l| println!("{l}"));
    found
}

fn print_report(r: &Report, a: &Args, show: &Shown) -> bool {
    let mut found = false;
    for f in &r.fns {
        let empty = !show.diff && f.strength.is_none();
        found |= !empty && print_fn(f, a.inputs, show);
    }
    r.notes.iter().for_each(|n| println!("{n}"));
    found || r.notes.iter().any(|n| n.starts_with("REMOVED") || n.starts_with("FAILING"))
}

fn real_main() -> Result<bool, String> {
    let a = parse_args()?;
    if matches!(a.cmd.as_str(), "" | "help" | "-h" | "--help") {
        println!("{HELP}");
        return Ok(false);
    }
    if !["verify", "check", "diff", "strength", "outline"].contains(&a.cmd.as_str()) {
        return Err(format!("unknown command `{}`; see `yacel help`", a.cmd));
    }
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let (repo, mut pkgs) = Repo::open(&cwd)?;
    if let Some(p) = &a.package {
        pkgs.retain(|x| x.name == *p);
        if pkgs.is_empty() {
            return Err(format!("no package `{p}` in this workspace"));
        }
    }
    if a.cmd == "outline" {
        for p in &pkgs {
            let src = analyze::load(&repo.root, p, &a.pure)?;
            print!("{}", outline::render(&src, a.names.first().map(String::as_str), a.public));
            let unseen = analyze::unseen(&repo.root, p, &src);
            if !unseen.is_empty() && a.names.is_empty() {
                println!("not shown, because no visible `mod` declaration leads there: {}", run::cut(&unseen.join(" "), 600));
            }
        }
        return Ok(false);
    }
    if a.cmd == "check" {
        let diags = check(&repo, if a.package.is_some() { &pkgs } else { &[] }, a.fix)?;
        print_diags(&diags);
        if diags.is_empty() {
            println!("ok");
        }
        return Ok(diags.iter().any(Diag::is_error));
    }

    let _lock = repo.lock()?;
    let show = Shown { diff: a.cmd != "strength", strength: a.cmd != "diff" };
    // `strength FN` needs no earlier version, so it also works outside git.
    let base: Option<PathBuf> = match repo.checkout(&a.base) {
        Ok(d) => Some(d),
        Err(_) if a.cmd == "strength" && !a.names.is_empty() => None,
        Err(e) => return Err(e),
    };
    if a.package.is_none() {
        if let Some(b) = &base {
            let changed = pkgs.iter().filter(|p| a.names.is_empty() && !same_files(&repo, p, b)).cloned().collect::<Vec<_>>();
            if a.names.is_empty() {
                pkgs = changed;
            }
        }
    }
    if pkgs.is_empty() {
        println!("no Rust code changed since {}", a.base);
        return Ok(false);
    }
    if a.cmd == "verify" {
        let diags = check(&repo, &pkgs, false)?;
        print_diags(&diags);
        if diags.iter().any(Diag::is_error) {
            return Ok(true);
        }
        println!("compile ok");
    }
    let mut bad = false;
    if a.cmd == "verify" {
        let (passed, failed) = test(&repo, &pkgs)?;
        failed.iter().for_each(|f| println!("TEST FAILED  {f}"));
        println!("tests {passed} passed, {} failed", failed.len());
        bad = !failed.is_empty();
    }
    let opts = Opts {
        pure: a.pure.clone(),
        names: a.names.clone(),
        inputs: a.inputs,
        jobs: a.jobs,
        budget: Duration::from_secs(a.budget),
        diff: show.diff,
        strength: show.strength,
    };
    let (mut found, mut any) = (false, false);
    for p in &pkgs {
        match analyze::analyze(&repo, p, base.as_deref(), &opts) {
            Ok(r) => {
                any |= !r.fns.is_empty() || !r.notes.is_empty();
                found |= print_report(&r, &a, &show);
            }
            Err(Failure::Tool(e)) => return Err(e),
            Err(Failure::Code(errors)) => {
                // Show the user's own errors, not those of the instrumented copy.
                let own = check(&repo, std::slice::from_ref(p), false)?;
                if own.iter().any(Diag::is_error) {
                    print_diags(&own);
                    return Ok(true);
                }
                print_diags(&errors);
                return Err(format!("package {} compiles, but yacel's instrumented copy does not", p.name));
            }
        }
    }
    if !any {
        println!("{}", if a.names.is_empty() { "no function changed" } else { "no function with that name" });
    }
    Ok(if a.cmd == "verify" { bad } else { found })
}

fn same_files(repo: &Repo, p: &Package, base: &Path) -> bool {
    let files = |root: &Path| {
        let mut f = analyze::rust_files(root, p);
        f.insert(project::join(&p.dir, "Cargo.toml"));
        f
    };
    let new = files(&repo.root);
    new == files(base) && new.iter().all(|f| std::fs::read(repo.root.join(f)).ok() == std::fs::read(base.join(f)).ok())
}

fn main() -> ExitCode {
    match real_main() {
        Ok(false) => ExitCode::SUCCESS,
        Ok(true) => ExitCode::from(1),
        Err(e) => {
            eprintln!("yacel: {e}");
            ExitCode::from(2)
        }
    }
}
