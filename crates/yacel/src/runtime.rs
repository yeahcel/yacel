// Injected into an instrumented *copy* of the user's crate as `mod __yacel`.
// Never written to the user's own files.
pub extern crate core;
pub extern crate std;
#[allow(unused_imports)]
use std::prelude::v1::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::io::Write as _;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::{format, vec};
// Names for generated code, which must not depend on what the user shadows.
pub use std::{option::Option as Maybe, string::String as Str, vec::Vec as List};

pub use std::{ffi::OsString, path::PathBuf, vec::IntoIter as Items};

pub fn text_of(a: std::fmt::Arguments<'_>) -> String {
    let mut s = String::new();
    if std::fmt::write(&mut s, a).is_err() { s.push_str("<fmt error>") }
    s
}

pub fn fmt_with<F: Fn(&mut std::fmt::Formatter<'_>) -> std::fmt::Result>(f: F) -> Fmt<F> { Fmt(f) }

/// Turns a function that writes to a formatter into something printable.
pub struct Fmt<F>(pub F);
impl<F: Fn(&mut std::fmt::Formatter<'_>) -> std::fmt::Result> std::fmt::Display for Fmt<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { (self.0)(f) }
}

// ---------- mutant switch ----------

struct State {
    active: u32,
    trace: Option<Mutex<std::fs::File>>,
}

/// One bit per site, so that a hot loop takes the lock only the first time.
static REACHED: [AtomicU64; 1024] = [const { AtomicU64::new(0) }; 1024];

fn open(path: &str) -> std::fs::File {
    std::fs::OpenOptions::new().create(true).append(true).open(path).expect("yacel: open")
}

fn state() -> &'static State {
    static S: OnceLock<State> = OnceLock::new();
    S.get_or_init(|| State {
        active: std::env::var("YACEL_MUTANT").ok().and_then(|v| v.parse().ok()).unwrap_or(0),
        trace: std::env::var("YACEL_TRACE").ok().map(|p| Mutex::new(open(&p))),
    })
}

/// Returns the active mutant id. `first` identifies the instrumented site for reachability tracing.
pub fn m(first: u32) -> u32 {
    let s = state();
    if let Some(t) = &s.trace {
        let bit = 1u64 << (first % 64);
        // Beyond the table every visit is written down; repeats are harmless.
        let new = REACHED.get(first as usize / 64).is_none_or(|w| w.load(Relaxed) & bit == 0 && w.fetch_or(bit, Relaxed) & bit == 0);
        if new {
            let _ = t.lock().unwrap_or_else(|e| e.into_inner()).write_all(format!("{first}\n").as_bytes());
        }
    }
    s.active
}

// ---------- deterministic input generation ----------

pub struct R {
    s: u64,
    depth: u32,
    ints: &'static [i128],
    strs: &'static [&'static str],
    /// Whole example texts from the project's tests.
    seeds: &'static [&'static str],
    /// Values already used in this input. Reusing them makes arguments that relate to each other.
    texts: Vec<String>,
    nums: Vec<i128>,
}

impl R {
    fn next(&mut self) -> u64 {
        // splitmix64
        self.s = self.s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    pub fn nest<T>(&mut self, f: impl FnOnce(&mut R) -> T) -> T {
        self.depth += 1;
        let v = f(self);
        self.depth -= 1;
        v
    }
    /// Picks a variant index; deep inside a recursive value only `leaves` are eligible.
    pub fn variant(&mut self, all: usize, leaves: &[usize]) -> usize {
        if self.depth > 4 && !leaves.is_empty() {
            leaves[self.below(leaves.len())]
        } else {
            self.below(all)
        }
    }
    fn len(&mut self) -> usize {
        if self.depth > 4 {
            return 0;
        }
        let cap = [2, 4, 9][self.below(3)];
        self.below(cap)
    }
    fn int(&mut self, min: i128, max: i128) -> i128 {
        let v = match self.below(22) {
            20..=21 if !self.nums.is_empty() => { let i = self.below(self.nums.len()); self.nums[i] + [0, 0, 1, -1][self.below(4)] }
            0..=8 => self.below(14) as i128 - 3,
            9..=14 if !self.ints.is_empty() => {
                self.ints[self.below(self.ints.len())] + self.below(3) as i128 - 1
            }
            9..=17 | 20..=21 => self.below(240) as i128 - 20,
            18 => self.next() as i128 >> self.below(60),
            _ => return [min, max, 0][self.below(3)],
        };
        let v = if v < min || v > max { v.rem_euclid(14).clamp(min, max) } else { v };
        if self.nums.len() < 8 { self.nums.push(v) }
        v
    }
    fn word(&mut self) -> &'static str {
        if !self.strs.is_empty() && self.below(2) == 0 {
            self.strs[self.below(self.strs.len())]
        } else {
            ["a", "b", "c", "d", "A", "ab", " ", "-", "0", "x_1", "ş"][self.below(11)]
        }
    }
    /// A small typing mistake: drop, double, replace or insert something, or cut the end off.
    fn typo(&mut self, s: &str) -> String {
        let c: Vec<char> = s.chars().collect();
        let at = self.below(c.len() + 1);
        let (a, b): (String, String) = (c[..at].iter().collect(), c[at..].iter().collect());
        let rest: String = c.iter().skip(at + 1).collect();
        match self.below(7) {
            0 => a + &rest,
            5 => {
                let next: String = c.get(at + 1).into_iter().chain(c.get(at)).collect();
                a + &next + &c.iter().skip(at + 2).collect::<String>()
            }
            1 => a + &c.get(at).map(|c| format!("{c}{c}")).unwrap_or_default() + &rest,
            2 => a + self.word() + &rest,
            3 => a + self.word() + &b,
            4 => { let n = self.below(10); a + &format!("{n}") + &rest }
            _ => a,
        }
    }
    fn text(&mut self) -> String {
        let old = !self.texts.is_empty() && self.below(4) == 0;
        let seed = !old && !self.seeds.is_empty() && self.below(2) == 0;
        let s = if old || seed {
            let i = self.below(if old { self.texts.len() } else { self.seeds.len() });
            let s: String = if old { self.texts[i].clone() } else { self.seeds[i].into() };
            match self.below(4) {
                0 | 1 => s,
                2 => self.typo(&s),
                _ => { let s = self.typo(&s); self.typo(&s) }
            }
        } else {
            self.fresh()
        };
        if self.texts.len() < 8 { self.texts.push(s.clone()) }
        s
    }
    fn fresh(&mut self) -> String {
        match self.below(10) {
            0 => String::new(),
            1..=4 => self.word().into(),
            _ => {
                let mut s = String::new();
                for _ in 0..1 + self.below(6) {
                    if self.below(3) == 0 {
                        s.push_str(&format!("{}", self.below(120)));
                    } else {
                        s.push_str(self.word());
                    }
                }
                s
            }
        }
    }
}

pub trait Gen {
    fn make(r: &mut R) -> Self;
    /// A list of values. Bytes and characters override this to form readable text.
    fn many(r: &mut R) -> Vec<Self> where Self: Sized {
        let n = r.len();
        r.nest(|r| (0..n).map(|_| Self::make(r)).collect())
    }
}

macro_rules! ints { ($($t:ty)*) => { $(
    impl Gen for $t { fn make(r: &mut R) -> Self { r.int(<$t>::MIN as i128, <$t>::MAX as i128) as $t } }
    impl Show for $t { fn show(&self, o: &mut String) { o.push_str(&format!("{self}")) } }
)* } }
ints!(i8 i16 i32 i64 isize u16 u32 u64 usize);
impl Show for u8 { fn show(&self, o: &mut String) { o.push_str(&format!("{self}")) } }
impl Gen for u8 {
    fn make(r: &mut R) -> Self { r.int(0, 255) as u8 }
    fn many(r: &mut R) -> Vec<u8> {
        if r.below(3) > 0 { return r.text().into_bytes() }
        let n = r.len();
        (0..n).map(|_| u8::make(r)).collect()
    }
}

impl Gen for i128 { fn make(r: &mut R) -> Self { r.int(i64::MIN as i128, i64::MAX as i128) } }
impl Gen for u128 { fn make(r: &mut R) -> Self { r.int(0, u64::MAX as i128) as u128 } }
impl Gen for bool { fn make(r: &mut R) -> Self { r.below(2) == 0 } }
impl Gen for () { fn make(_: &mut R) -> Self {} }
impl Gen for f64 {
    fn make(r: &mut R) -> Self {
        match r.below(12) {
            0 => [0.0, -0.0, f64::MAX, f64::MIN_POSITIVE, f64::INFINITY, f64::NAN][r.below(6)],
            1..=5 => r.int(-1000, 1000) as f64,
            _ => r.int(-100_000, 100_000) as f64 / [2.0, 10.0, 7.0][r.below(3)],
        }
    }
}
impl Gen for f32 { fn make(r: &mut R) -> Self { f64::make(r) as f32 } }
impl Gen for char {
    fn many(r: &mut R) -> Vec<char> { r.text().chars().collect() }
    fn make(r: &mut R) -> Self {
        r.text().chars().next().unwrap_or(['a', 'Z', '0', ' ', '\n', 'ı'][r.below(6)])
    }
}
impl Gen for std::path::PathBuf {
    fn make(r: &mut R) -> Self {
        let mut p = std::path::PathBuf::new();
        for _ in 0..r.below(4) { p.push(r.text()) }
        p
    }
}
impl Gen for &'static std::path::Path { fn make(r: &mut R) -> Self { Box::leak(std::path::PathBuf::make(r).into_boxed_path()) } }
impl Gen for std::ffi::OsString { fn make(r: &mut R) -> Self { r.text().into() } }
impl Gen for String { fn make(r: &mut R) -> Self { r.text() } }
impl Gen for &'static str { fn make(r: &mut R) -> Self { Box::leak(r.text().into_boxed_str()) } }
impl<T: Gen + 'static> Gen for &'static T { fn make(r: &mut R) -> Self { Box::leak(Box::new(T::make(r))) } }
impl<T: Gen + 'static> Gen for &'static [T] { fn make(r: &mut R) -> Self { Box::leak(Vec::<T>::make(r).into_boxed_slice()) } }
impl<T: Gen> Gen for Option<T> {
    fn make(r: &mut R) -> Self { if r.depth > 4 || r.below(3) == 0 { None } else { Some(r.nest(T::make)) } }
}
impl<T: Gen, E: Gen> Gen for Result<T, E> {
    fn make(r: &mut R) -> Self { if r.below(3) == 0 { Err(E::make(r)) } else { Ok(T::make(r)) } }
}
impl<T: Gen> Gen for Vec<T> {
    fn make(r: &mut R) -> Self { T::many(r) }
}
impl<T: Gen, const N: usize> Gen for [T; N] {
    fn make(r: &mut R) -> Self { std::array::from_fn(|_| T::make(r)) }
}
impl<T: Gen> Gen for Box<T> { fn make(r: &mut R) -> Self { Box::new(r.nest(T::make)) } }
impl<T: Gen> Gen for std::rc::Rc<T> { fn make(r: &mut R) -> Self { std::rc::Rc::new(r.nest(T::make)) } }
impl<T: Gen> Gen for std::sync::Arc<T> { fn make(r: &mut R) -> Self { std::sync::Arc::new(r.nest(T::make)) } }
impl<T: Gen> Gen for VecDeque<T> { fn make(r: &mut R) -> Self { Vec::<T>::make(r).into() } }
impl<T: Gen + Ord> Gen for BTreeSet<T> { fn make(r: &mut R) -> Self { Vec::<T>::make(r).into_iter().collect() } }
impl<T: Gen + Eq + std::hash::Hash> Gen for HashSet<T> { fn make(r: &mut R) -> Self { Vec::<T>::make(r).into_iter().collect() } }
impl<K: Gen + Ord, V: Gen> Gen for BTreeMap<K, V> { fn make(r: &mut R) -> Self { Vec::<(K, V)>::make(r).into_iter().collect() } }
impl<K: Gen + Eq + std::hash::Hash, V: Gen> Gen for HashMap<K, V> { fn make(r: &mut R) -> Self { Vec::<(K, V)>::make(r).into_iter().collect() } }
impl<T: Gen> Gen for Items<T> { fn make(r: &mut R) -> Self { Vec::<T>::make(r).into_iter() } }
impl Gen for std::str::Chars<'static> { fn make(r: &mut R) -> Self { <&'static str>::make(r).chars() } }
impl<T: Gen + 'static> Gen for std::slice::Iter<'static, T> { fn make(r: &mut R) -> Self { <&'static [T]>::make(r).iter() } }
impl<T: Gen> Gen for std::ops::Range<T> { fn make(r: &mut R) -> Self { T::make(r)..T::make(r) } }
impl<T: Gen> Gen for std::ops::RangeInclusive<T> { fn make(r: &mut R) -> Self { T::make(r)..=T::make(r) } }
impl<T: Gen> Gen for std::cmp::Reverse<T> { fn make(r: &mut R) -> Self { std::cmp::Reverse(T::make(r)) } }
impl<T: Gen> Gen for std::num::Wrapping<T> { fn make(r: &mut R) -> Self { std::num::Wrapping(T::make(r)) } }
impl<T: ToOwned + ?Sized + 'static> Gen for std::borrow::Cow<'static, T> where T::Owned: Gen { fn make(r: &mut R) -> Self { std::borrow::Cow::Owned(Gen::make(r)) } }
impl Gen for std::collections::hash_map::RandomState { fn make(_: &mut R) -> Self { Default::default() } }
impl Gen for std::time::SystemTime {
    fn make(r: &mut R) -> Self { std::time::UNIX_EPOCH + std::time::Duration::from_secs(r.int(0, 1 << 36) as u64) + std::time::Duration::make(r) }
}
impl Gen for std::time::Duration {
    fn make(r: &mut R) -> Self {
        let n = r.int(0, 10_000_000) as u64;
        match r.below(3) {
            0 => std::time::Duration::from_millis(n),
            1 => std::time::Duration::from_secs(n),
            _ => std::time::Duration::from_nanos(r.next() >> r.below(50)),
        }
    }
}

// ---------- canonical rendering (hash containers are sorted) ----------

pub trait Show {
    fn show(&self, o: &mut String);
}

fn text<T: Show + ?Sized>(v: &T) -> String {
    let mut s = String::new();
    v.show(&mut s);
    s
}
fn seq(o: &mut String, open: char, close: char, items: impl Iterator<Item = String>) {
    o.push(open);
    for (i, s) in items.enumerate() {
        if i > 0 { o.push_str(", ") }
        o.push_str(&s);
    }
    o.push(close);
}
macro_rules! by_debug { ($($t:ty)*) => { $( impl Show for $t { fn show(&self, o: &mut String) { o.push_str(&format!("{self:?}")) } } )* } }
by_debug!(() i128 u128 bool char f32 f64 str String std::cmp::Ordering std::time::Duration std::num::ParseIntError
    std::num::ParseFloatError std::num::TryFromIntError std::str::ParseBoolError std::char::ParseCharError
    std::str::Utf8Error std::string::FromUtf8Error std::fmt::Error std::time::SystemTime std::time::SystemTimeError
    std::convert::Infallible std::path::Path std::path::PathBuf std::ffi::OsStr std::ffi::OsString std::io::Error
    std::io::ErrorKind std::path::StripPrefixError);
impl Show for std::str::Chars<'_> { fn show(&self, o: &mut String) { self.as_str().show(o) } }
impl Show for std::str::CharIndices<'_> { fn show(&self, o: &mut String) { self.as_str().show(o) } }
impl Show for std::str::Bytes<'_> { fn show(&self, o: &mut String) { self.clone().collect::<Vec<u8>>().show(o) } }
impl<T: Show> Show for std::slice::Iter<'_, T> { fn show(&self, o: &mut String) { self.as_slice().show(o) } }
impl<T: Show> Show for Items<T> { fn show(&self, o: &mut String) { self.as_slice().show(o) } }
impl<T: Show> Show for std::ops::Range<T> { fn show(&self, o: &mut String) { self.start.show(o); o.push_str(".."); self.end.show(o) } }
impl<T: Show> Show for std::ops::RangeInclusive<T> { fn show(&self, o: &mut String) { self.start().show(o); o.push_str("..="); self.end().show(o) } }
impl<T: Show> Show for std::cmp::Reverse<T> { fn show(&self, o: &mut String) { self.0.show(o) } }
impl<T: Show> Show for std::num::Wrapping<T> { fn show(&self, o: &mut String) { self.0.show(o) } }

impl Show for dyn std::error::Error { fn show(&self, o: &mut String) { o.push_str(&format!("{:?}", format!("{self}"))) } }
impl Show for dyn std::error::Error + Send + Sync { fn show(&self, o: &mut String) { o.push_str(&format!("{:?}", format!("{self}"))) } }
impl Show for std::collections::hash_map::RandomState { fn show(&self, o: &mut String) { o.push_str("RandomState") } }
impl<T: Show + ?Sized> Show for &T { fn show(&self, o: &mut String) { (**self).show(o) } }
impl<T: Show + ?Sized> Show for &mut T { fn show(&self, o: &mut String) { (**self).show(o) } }
impl<T: Show + ?Sized> Show for Box<T> { fn show(&self, o: &mut String) { (**self).show(o) } }
impl<T: Show + ?Sized> Show for std::rc::Rc<T> { fn show(&self, o: &mut String) { (**self).show(o) } }
impl<T: Show + ?Sized> Show for std::sync::Arc<T> { fn show(&self, o: &mut String) { (**self).show(o) } }
impl<T: Show + ToOwned + ?Sized> Show for std::borrow::Cow<'_, T> { fn show(&self, o: &mut String) { (**self).show(o) } }
impl<T: Show> Show for Option<T> {
    fn show(&self, o: &mut String) {
        match self { None => o.push_str("None"), Some(v) => { o.push_str("Some("); v.show(o); o.push(')') } }
    }
}
impl<T: Show, E: Show> Show for Result<T, E> {
    fn show(&self, o: &mut String) {
        match self {
            Ok(v) => { o.push_str("Ok("); v.show(o) }
            Err(e) => { o.push_str("Err("); e.show(o) }
        }
        o.push(')')
    }
}
impl<T: Show> Show for [T] { fn show(&self, o: &mut String) { seq(o, '[', ']', self.iter().map(text)) } }
impl<T: Show> Show for Vec<T> { fn show(&self, o: &mut String) { self.as_slice().show(o) } }
impl<T: Show, const N: usize> Show for [T; N] { fn show(&self, o: &mut String) { self.as_slice().show(o) } }
impl<T: Show> Show for VecDeque<T> { fn show(&self, o: &mut String) { seq(o, '[', ']', self.iter().map(text)) } }
impl<T: Show> Show for BTreeSet<T> { fn show(&self, o: &mut String) { seq(o, '{', '}', self.iter().map(text)) } }
impl<T: Show, S> Show for HashSet<T, S> {
    fn show(&self, o: &mut String) { let mut v: Vec<_> = self.iter().map(text).collect(); v.sort(); seq(o, '{', '}', v.into_iter()) }
}
impl<K: Show, V: Show> Show for BTreeMap<K, V> {
    fn show(&self, o: &mut String) { seq(o, '{', '}', self.iter().map(|(k, v)| format!("{}: {}", text(k), text(v)))) }
}
impl<K: Show, V: Show, S> Show for HashMap<K, V, S> {
    fn show(&self, o: &mut String) {
        let mut v: Vec<_> = self.iter().map(|(k, v)| format!("{}: {}", text(k), text(v))).collect();
        v.sort();
        seq(o, '{', '}', v.into_iter())
    }
}
macro_rules! tuples { ($(($($t:ident $i:tt)+))*) => { $(
    impl<$($t: Gen),+> Gen for ($($t,)+) { fn make(r: &mut R) -> Self { ($($t::make(r),)+) } }
    impl<$($t: Show),+> Show for ($($t,)+) { fn show(&self, o: &mut String) { seq(o, '(', ')', vec![$(text(&self.$i)),+].into_iter()) } }
)* } }
tuples!((A 0) (A 0 B 1) (A 0 B 1 C 2) (A 0 B 1 C 2 D 3) (A 0 B 1 C 2 D 3 E 4));

/// Identifies the exact source this program was built from.
#[cfg(test)]
#[test]
fn tag() {
    if let Ok(p) = std::env::var("YACEL_OUT") {
        let _ = open(&p).write_all(b"@TAG@");
    }
}

// ---------- probe driver ----------

#[derive(Default)]
pub struct T {
    input: String,
    output: String,
    called: bool,
    dry: bool,
    out: Option<std::fs::File>,
}
impl T {
    pub fn input(&mut self, name: &str, v: &(impl Show + ?Sized)) {
        if !self.input.is_empty() { self.input.push_str(", ") }
        self.input.push_str(name);
        self.input.push('=');
        v.show(&mut self.input);
    }
    pub fn call(&mut self) {
        // A dry run only reports which input made an earlier run hang or abort.
        if self.dry { std::panic!() }
        // Tells slow code under test from input that takes forever to make.
        if let Some(o) = &mut self.out { let _ = o.write_all(b"C\n"); }
        self.called = true
    }
    pub fn output(&mut self, v: &(impl Show + ?Sized)) { v.show(&mut self.output) }
    pub fn after(&mut self, name: &str, v: &(impl Show + ?Sized)) {
        self.output.push_str(&format!("; {name}="));
        v.show(&mut self.output);
    }
}

fn line(s: &str) -> String {
    // Long values are cut for display but stay comparable through their hash.
    let mut out: String = s.chars().take(1500).collect();
    out = out.replace('\n', "\\n").replace('\t', "\\t").replace('\r', "\\r");
    if s.chars().nth(1500).is_some() {
        let h = s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        out.push_str(&format!("...#{h:x}"));
    }
    out
}

pub fn drive(ints: &'static [i128], strs: &'static [&'static str], seeds: &'static [&'static str], f: impl Fn(&mut R, &mut T)) {
    let Ok(path) = std::env::var("YACEL_OUT") else { return };
    let num = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let dry = num("YACEL_DRY", 0) == 1;
    let mut out = open(&path);
    std::panic::set_hook(Box::new(|_| {}));
    let skip = std::env::var("YACEL_SKIP").unwrap_or_default();
    let skip: Vec<u64> = skip.split(',').filter_map(|s| s.parse().ok()).collect();
    // Slow functions get fewer inputs. The report says how many.
    let (start, limit) = (std::time::Instant::now(), std::time::Duration::from_millis(num("YACEL_MS", u64::MAX)));
    for i in num("YACEL_FROM", 0)..num("YACEL_N", 1000) {
        if skip.contains(&i) { continue }
        if start.elapsed() > limit { break }
        let _ = out.write_all(format!("S\t{i}\n").as_bytes());
        let mut r = R { s: i.wrapping_mul(0xD134_2543_DE82_EF95), depth: 0, ints, strs, seeds, texts: Vec::new(), nums: Vec::new() };
        let mut t = T { dry, out: out.try_clone().ok(), ..T::default() };
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&mut r, &mut t)));
        let kind = match res {
            Ok(()) => 'O',
            Err(p) => {
                t.output = p.downcast_ref::<String>().cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| String::from(*s)))
                    .unwrap_or_default();
                if t.called { 'P' } else { 'G' }
            }
        };
        let _ = out.write_all(format!("{kind}\t{i}\t{}\t{}\n", line(&t.input), line(&t.output)).as_bytes());
    }
    let _ = out.write_all(b"E\n");
}
