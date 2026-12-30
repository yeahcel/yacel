//! Runs probes on random inputs and compares what they observed.

use crate::copy::{Copy, Fid, Probe};
use crate::project::{self, Exit};
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Value(String),
    Panic(String),
    Hang,
    Abort,
    /// Not a result: making the input already ran forever or ended the process.
    Unbuilt,
}

#[derive(Clone, Debug)]
pub struct Seen {
    pub input: String,
    pub outcome: Outcome,
}

/// Results by input number. Inputs that could not be built are missing.
pub type Trace = BTreeMap<u64, Seen>;

impl Outcome {
    pub fn show(&self) -> String {
        match self {
            Outcome::Value(v) => cut(v, 200),
            Outcome::Panic(m) => format!("panic: {}", cut(m, 150)),
            Outcome::Unbuilt => "no input".into(),
            Outcome::Hang => "no result (runs forever or very slowly)".into(),
            Outcome::Abort => "process abort (stack overflow or over 1 GiB of memory)".into(),
        }
    }
    fn ends_process(&self) -> bool {
        matches!(self, Outcome::Hang | Outcome::Abort | Outcome::Unbuilt)
    }
    /// Panic texts often contain incidental details, so two panics count as the same behaviour.
    pub fn same(&self, o: &Outcome) -> bool {
        matches!((self, o), (Outcome::Panic(_), Outcome::Panic(_))) || self == o
    }
}

pub fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { s.chars().take(n).chain("...".chars()).collect() }
}

/// Applies `f` to all items on several threads, keeping the order of results.
pub fn parallel<T: Sync, U: Send>(items: &[T], jobs: usize, f: impl Fn(&T) -> U + Sync) -> Vec<U> {
    let next = AtomicUsize::new(0);
    let out: Vec<Mutex<Option<U>>> = items.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..jobs.clamp(1, items.len().max(1)) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(i) else { break };
                let r = f(item);
                if let Ok(mut slot) = out[i].lock() {
                    *slot = Some(r);
                }
            });
        }
    });
    out.into_iter().filter_map(|m| m.into_inner().ok().flatten()).collect()
}

const STALL: Duration = Duration::from_secs(2);
/// Time for all inputs of one function in one run. Most need a few milliseconds.
const PER_RUN: Duration = Duration::from_secs(2);
/// How long an input may take that only one version finished in time.
const SECOND_CHANCE: Duration = Duration::from_secs(10);
/// After this many hangs or aborts the remaining inputs are left untested.
const MAX_BAD: usize = 2;

/// Runs one probe on inputs `0..n`, except those that ended the process in `known`.
/// `scratch` must be unique among concurrent calls.
pub fn probe(c: &Copy, fid: Fid, n: u64, mutant: Option<u32>, known: Option<&Trace>, scratch: &Path) -> Trace {
    let mut trace = Trace::new();
    let Some(p) = c.probes.get(&fid) else { return trace };
    let bad: Vec<(&u64, &Seen)> = known.iter().flat_map(|t| t.iter()).filter(|(_, s)| s.outcome.ends_process()).collect();
    let skip: Vec<String> = bad.iter().map(|b| b.0.to_string()).collect();
    // Input numbers after the last tested one were never reached the first time either.
    let n = if bad.len() >= MAX_BAD { bad.iter().map(|b| b.0 + 1).max().unwrap_or(n) } else { n };
    // Where one version finishes, `confirm` later gives the other more time.
    let stall = if mutant.is_some() { STALL } else { STALL / 2 };
    let once = |from: u64, to: u64, dry: bool| start(c, p, from..to, dry, mutant, &skip.join(","), if dry { STALL / 2 } else { stall }, scratch);
    let mut from = 0;
    // A hang or abort ends the process; go on after the input that caused it. For a deliberate
    // fault the first one is proof enough.
    for _ in 0..if mutant.is_some() { 1 } else { MAX_BAD } {
        let (exit, text) = once(from, n, false);
        let (last, done) = parse(&text, &mut trace);
        let Some(bad) = last.filter(|_| !done) else { break };
        let called = text.lines().last() == Some("C");
        let dry = if called { once(bad, bad + 1, true).1 } else { String::new() };
        let input = dry.lines().find_map(|l| l.strip_prefix("G\t")).and_then(|l| l.split('\t').nth(1));
        let outcome = match exit {
            _ if input.is_none() => Outcome::Unbuilt,
            Exit::TimedOut => Outcome::Hang,
            _ => Outcome::Abort,
        };
        trace.insert(bad, Seen { input: input.unwrap_or_default().into(), outcome });
        from = bad + 1;
    }
    let _ = std::fs::remove_file(scratch);
    trace.extend(bad.into_iter().map(|(i, s)| (*i, s.clone())));
    trace
}

/// Runs the test of one probe on some of its inputs, until it writes nothing for `stall`.
#[allow(clippy::too_many_arguments)]
fn start(c: &Copy, p: &Probe, inputs: Range<u64>, dry: bool, mutant: Option<u32>, skip: &str, stall: Duration, scratch: &Path) -> (Exit, String) {
    let _ = std::fs::remove_file(scratch);
    let mut env = vec![
        ("YACEL_OUT", project::slashes(scratch)),
        ("YACEL_FROM", inputs.start.to_string()),
        ("YACEL_N", inputs.end.to_string()),
        ("YACEL_DRY", (dry as u8).to_string()),
        ("YACEL_SKIP", skip.to_string()),
        ("YACEL_MS", PER_RUN.as_millis().to_string()),
    ];
    env.extend(mutant.map(|m| ("YACEL_MUTANT", m.to_string())));
    let (mut size, mut moved) = (0, Instant::now());
    let exit = project::run(&p.exe, &c.cwd, &["--exact", &p.test, "--test-threads=1"], &env, None, |_| {
        let now = std::fs::metadata(scratch).map_or(0, |m| m.len());
        if now != size {
            (size, moved) = (now, Instant::now());
        }
        moved.elapsed() < stall
    });
    (exit, std::fs::read(scratch).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default())
}

/// Adds the results in `text`. Returns the last input started and whether all were done.
fn parse(text: &str, trace: &mut Trace) -> (Option<u64>, bool) {
    let (mut last, mut done) = (None, false);
    for l in text.lines() {
        let f: Vec<&str> = l.splitn(4, '\t').collect();
        match f[..] {
            ["S", i] => last = i.parse().ok(),
            ["E"] => done = true,
            [k @ ("O" | "P"), i, input, output] => {
                let outcome = if k == "O" { Outcome::Value(output.into()) } else { Outcome::Panic(output.into()) };
                if let Ok(i) = i.parse() {
                    trace.insert(i, Seen { input: input.into(), outcome });
                }
            }
            _ => {}
        }
    }
    (last, done)
}

/// Gives inputs more time that `trace` calls endless although the other version finished them.
/// Otherwise a merely slow function would look changed whenever the machine is busy.
pub fn confirm(c: &Copy, fid: Fid, trace: &mut Trace, other: &Trace, scratch: &Path) {
    let Some(p) = c.probes.get(&fid) else { return };
    let ends = |t: &Trace, i: &u64| t.get(i).is_some_and(|s| !matches!(s.outcome, Outcome::Hang | Outcome::Unbuilt));
    let doubt: Vec<u64> = trace.iter().filter(|(i, s)| s.outcome == Outcome::Hang && ends(other, i)).map(|(i, _)| *i).collect();
    for i in doubt {
        let (_, text) = start(c, p, i..i + 1, false, None, "", SECOND_CHANCE, scratch);
        parse(&text, trace);
    }
    let _ = std::fs::remove_file(scratch);
}

#[derive(Debug, Clone)]
pub struct Example {
    pub input: String,
    pub was: Outcome,
    pub now: Outcome,
}

#[derive(Debug)]
pub struct Compared {
    pub inputs: usize,
    pub differ: usize,
    /// Results that contain a part no printer exists for.
    pub hidden: usize,
    /// One short example per kind of difference, with how many inputs show it.
    pub examples: Vec<(usize, Example)>,
}

fn built(s: &Seen) -> bool {
    s.outcome != Outcome::Unbuilt
}

/// No input could be made.
pub fn is_empty(t: &Trace) -> bool {
    !t.values().any(built)
}

/// The inputs that cannot be made, so that no further run waits for them.
pub fn unbuilt(t: &Trace) -> Trace {
    t.iter().filter(|(_, s)| !built(s)).map(|(i, s)| (*i, s.clone())).collect()
}

/// Keeps the inputs that gave the same result in two separate runs, and counts the others.
pub fn settle(a: Trace, b: &Trace) -> (Trace, usize) {
    // The second run may have been too slow to get as far.
    let both: Trace = a.into_iter().filter(|(i, _)| b.contains_key(i)).collect();
    let all = both.len();
    let keep: Trace = both.into_iter().filter(|(i, x)| b.get(i).is_some_and(|y| y.input == x.input && y.outcome.same(&x.outcome))).collect();
    let lost = all - keep.len();
    (keep, lost)
}

pub fn compare(a: &Trace, b: &Trace) -> Compared {
    let mut kinds: BTreeMap<(u8, u8), Vec<Example>> = BTreeMap::new();
    let (mut inputs, mut differ, mut hidden) = (0, 0, 0);
    let class = |o: &Outcome| match o {
        Outcome::Value(v) => 1 + v.starts_with("Err(") as u8 + 2 * (v == "None") as u8,
        Outcome::Panic(_) => 5,
        Outcome::Hang => 6,
        Outcome::Abort | Outcome::Unbuilt => 7,
    };
    for (i, x) in a {
        let Some(y) = b.get(i).filter(|y| y.input == x.input && built(x) && built(y)) else { continue };
        inputs += 1;
        hidden += matches!(&y.outcome, Outcome::Value(v) if v.contains(crate::gen::HIDDEN)) as usize;
        if !x.outcome.same(&y.outcome) {
            differ += 1;
            let e = Example { input: x.input.clone(), was: x.outcome.clone(), now: y.outcome.clone() };
            kinds.entry((class(&x.outcome), class(&y.outcome))).or_default().push(e);
        }
    }
    let mut examples: Vec<(usize, Example)> = kinds
        .into_values()
        .filter_map(|v| Some((v.len(), v.into_iter().min_by_key(|e| (e.input.len(), e.was.show().len()))?)))
        .collect();
    examples.sort_by_key(|e| std::cmp::Reverse(e.0));
    Compared { inputs, differ, hidden, examples }
}
