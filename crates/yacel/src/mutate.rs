//! Finds places where a function can be broken on purpose, one small change at a time.

use crate::index::{Func, Krate};
use quote::ToTokens;
use std::collections::HashSet;
use std::ops::Range;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{BinOp, Expr, Lit, ReturnType, Stmt, UnOp};

#[derive(Clone, Debug)]
pub struct Mutant {
    pub id: u32,
    pub func: usize,
    pub at: usize,
    /// `a < b` -> `a <= b`
    pub what: String,
}

#[derive(Debug)]
pub struct Site {
    pub range: Range<usize>,
    pub kind: Kind,
    pub alts: Vec<(u32, String)>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Kind {
    Expr,
    Stmt,
    /// Leave the function at once with the given value.
    Entry,
}

struct Finder<'a> {
    text: &'a str,
    func: usize,
    next: &'a mut u32,
    sites: Vec<Site>,
    mutants: Vec<Mutant>,
}

fn short(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > 70 { s.chars().take(67).chain("...".chars()).collect() } else { s }
}

fn has_let(e: &Expr) -> bool {
    struct L(bool);
    impl Visit<'_> for L {
        fn visit_expr_let(&mut self, _: &syn::ExprLet) {
            self.0 = true;
        }
    }
    let mut l = L(false);
    l.visit_expr(e);
    l.0
}

/// Operators are swapped for the neighbour a typing mistake or misread rule would give.
fn swaps(op: &BinOp) -> &'static [&'static str] {
    match op {
        BinOp::Lt(_) => &["<=", ">="],
        BinOp::Le(_) => &["<", ">"],
        BinOp::Gt(_) => &[">=", "<="],
        BinOp::Ge(_) => &[">", "<"],
        BinOp::Eq(_) => &["!="],
        BinOp::Ne(_) => &["=="],
        BinOp::And(_) => &["||"],
        BinOp::Or(_) => &["&&"],
        BinOp::Add(_) => &["-"],
        BinOp::Sub(_) => &["+"],
        BinOp::Mul(_) => &["/"],
        BinOp::Div(_) => &["*"],
        BinOp::Rem(_) => &["/"],
        BinOp::BitAnd(_) => &["|"],
        BinOp::BitOr(_) => &["&"],
        BinOp::BitXor(_) => &["|"],
        BinOp::Shl(_) => &[">>"],
        BinOp::Shr(_) => &["<<"],
        BinOp::AddAssign(_) => &["-="],
        BinOp::SubAssign(_) => &["+="],
        BinOp::MulAssign(_) => &["/="],
        BinOp::DivAssign(_) => &["*="],
        BinOp::RemAssign(_) => &["/="],
        BinOp::BitAndAssign(_) => &["|="],
        BinOp::BitOrAssign(_) => &["&="],
        BinOp::ShlAssign(_) => &[">>="],
        BinOp::ShrAssign(_) => &["<<="],
        _ => &[],
    }
}

fn twin(method: &str) -> Option<&'static str> {
    Some(match method {
        "min" => "max",
        "max" => "min",
        "any" => "all",
        "all" => "any",
        "is_some" => "is_none",
        "is_none" => "is_some",
        "is_ok" => "is_err",
        "is_err" => "is_ok",
        "first" => "last",
        "last" => "first",
        "starts_with" => "ends_with",
        "ends_with" => "starts_with",
        "min_by_key" => "max_by_key",
        "max_by_key" => "min_by_key",
        "min_by" => "max_by",
        "max_by" => "min_by",
        "floor" => "ceil",
        "ceil" => "floor",
        "to_uppercase" => "to_lowercase",
        "to_lowercase" => "to_uppercase",
        _ => return None,
    })
}

impl<'a> Finder<'a> {
    fn src(&self, t: &impl Spanned) -> &'a str {
        &self.text[t.span().byte_range()]
    }

    fn add(&mut self, range: Range<usize>, kind: Kind, code: String, what: String) {
        // Spans from macros that syn re-parsed can be empty; those places cannot be edited.
        if range.is_empty() && kind != Kind::Entry {
            return;
        }
        let id = *self.next;
        *self.next += 1;
        self.mutants.push(Mutant { id, func: self.func, at: range.start, what });
        match self.sites.iter_mut().find(|s| s.range == range && s.kind == kind) {
            Some(s) => s.alts.push((id, code)),
            None => self.sites.push(Site { range, kind, alts: vec![(id, code)] }),
        }
    }

    fn swap(&mut self, e: &impl Spanned, code: String) {
        let what = format!("`{}` -> `{}`", short(self.src(e)), short(&code));
        self.add(e.span().byte_range(), Kind::Expr, code, what);
    }

    fn negate_condition(&mut self, cond: &Expr) {
        if matches!(cond, Expr::Path(_) | Expr::Field(_) | Expr::Call(_) | Expr::Macro(_))
            || matches!(cond, Expr::MethodCall(m) if twin(&m.method.to_string()).is_none())
        {
            self.swap(cond, format!("!({})", self.src(cond)));
        }
    }

    fn literal(&mut self, e: &Expr, l: &Lit) {
        match l {
            Lit::Int(i) => {
                if let Ok(v) = i.base10_parse::<u128>() {
                    self.swap(e, format!("{}{}", v.saturating_add(1), i.suffix()));
                }
            }
            Lit::Float(f) => {
                if let Ok(v) = f.base10_parse::<f64>() {
                    self.swap(e, format!("{:?}{}", v + 1.0, f.suffix()));
                }
            }
            Lit::Bool(b) => self.swap(e, (!b.value).to_string()),
            Lit::Char(c) => self.swap(e, if c.value() == 'x' { "'y'" } else { "'x'" }.into()),
            _ => {}
        }
    }
}

impl<'a> Visit<'a> for Finder<'a> {
    fn visit_expr(&mut self, e: &'a Expr) {
        match e {
            Expr::Unsafe(_) | Expr::Const(_) => return,
            Expr::Lit(l) => return self.literal(e, &l.lit),
            Expr::Repeat(r) => return self.visit_expr(&r.expr),
            Expr::Binary(b) if !has_let(e) => {
                let (l, r) = (self.src(&b.left), self.src(&b.right));
                for op in swaps(&b.op) {
                    let code = format!("({l}) {op} ({r})");
                    let what = format!("`{}` -> `{}`", short(self.src(e)), short(&format!("{l} {op} {r}")));
                    self.add(e.span().byte_range(), Kind::Expr, code, what);
                }
            }
            Expr::Unary(u) => match (&u.op, &*u.expr) {
                (UnOp::Neg(_), Expr::Lit(_)) => return self.swap(e, self.src(&u.expr).into()),
                (UnOp::Neg(_), inner) => self.swap(e, format!("({})", self.src(inner))),
                (UnOp::Not(_), inner) => {
                    self.swap(e, format!("({})", self.src(inner)));
                    if let Expr::MethodCall(m) = inner {
                        // Swapping `is_some` below `!` would repeat the change just made.
                        return visit::visit_expr_method_call(self, m);
                    }
                }
                _ => {}
            },
            Expr::Range(r) => {
                if let (Some(end), syn::RangeLimits::HalfOpen(_)) = (&r.end, &r.limits) {
                    if !matches!(**end, Expr::Lit(_)) {
                        let start = r.start.as_ref().map_or("", |s| self.src(s));
                        self.swap(e, format!("{start}..({}) + 1", self.src(end)));
                    }
                }
            }
            Expr::MethodCall(m) => {
                let name = m.method.to_string();
                if let Some(t) = twin(&name) {
                    let (all, r) = (e.span().byte_range(), m.method.span().byte_range());
                    let code = format!("{}{t}{}", &self.text[all.start..r.start], &self.text[r.end..all.end]);
                    self.add(all, Kind::Expr, code, format!("`{name}` -> `{t}` in `{}`", short(self.src(e))));
                }
            }
            Expr::If(i) => self.negate_condition(&i.cond),
            _ => {}
        }
        visit::visit_expr(self, e);
    }
    fn visit_arm(&mut self, a: &'a syn::Arm) {
        if let Some((_, g)) = &a.guard {
            if !has_let(g) {
                self.negate_condition(g);
            }
        }
        if matches!(*a.body, Expr::MethodCall(_) | Expr::Assign(_)) || matches!(&*a.body, Expr::Binary(b) if swaps(&b.op).iter().any(|o| o.ends_with('=') && o.len() > 1 && !matches!(*o, "<=" | ">=" | "==" | "!="))) {
            // Only a body without a value compiles this way; the others are dropped.
            let what = format!("removed `{}`", short(self.src(&*a.body)));
            self.add(a.body.span().byte_range(), Kind::Expr, "{}".into(), what);
        }
        visit::visit_arm(self, a);
    }
    fn visit_expr_closure(&mut self, c: &'a syn::ExprClosure) {
        // Compiles for predicates such as `filter(|x| x.is_valid())` and is dropped elsewhere.
        self.negate_condition(&c.body);
        visit::visit_expr_closure(self, c);
    }
    fn visit_stmt(&mut self, s: &'a Stmt) {
        if let Stmt::Expr(e, Some(_)) = s {
            let effect = matches!(e, Expr::MethodCall(_) | Expr::Assign(_))
                || matches!(e, Expr::Call(c) if c.func.to_token_stream().to_string() != "drop")
                || matches!(e, Expr::Binary(b) if !swaps(&b.op).is_empty());
            if effect {
                let what = format!("removed `{}`", short(self.src(s)));
                self.add(s.span().byte_range(), Kind::Stmt, String::new(), what);
            }
        }
        visit::visit_stmt(self, s);
    }
    fn visit_macro(&mut self, m: &'a syn::Macro) {
        let name = m.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default();
        if !matches!(name.as_str(), "vec" | "assert" | "assert_eq" | "assert_ne" | "format" | "write" | "writeln" | "matches") {
            return;
        }
        type Args = syn::punctuated::Punctuated<Expr, syn::Token![,]>;
        // `matches!(x, Pat)` and `vec![x; n]` do not parse as expression lists and are skipped.
        if let Ok(args) = m.parse_body_with(Args::parse_terminated) {
            for a in &args {
                let mut f = Finder { text: self.text, func: self.func, next: self.next, sites: vec![], mutants: vec![] };
                f.visit_expr(if let Expr::Assign(a) = a { &a.right } else { a });
                self.sites.extend(f.sites);
                self.mutants.extend(f.mutants);
            }
        }
    }
    // Patterns, types, nested items and attributes are not values.
    fn visit_pat(&mut self, _: &'a syn::Pat) {}
    fn visit_type(&mut self, _: &'a syn::Type) {}
    fn visit_item(&mut self, _: &'a syn::Item) {}
    fn visit_attribute(&mut self, _: &'a syn::Attribute) {}
    fn visit_generic_argument(&mut self, _: &'a syn::GenericArgument) {}
}

/// Why a function is never broken on purpose, if so.
pub fn refuse(f: &Func) -> Option<&'static str> {
    if f.sig.constness.is_some() {
        Some("is a `const fn`")
    } else if f.sig.unsafety.is_some() {
        Some("is unsafe")
    } else {
        None
    }
}

pub fn find(k: &Krate, func: usize, next: &mut u32) -> (Vec<Site>, Vec<Mutant>) {
    let f = &k.funcs[func];
    let Some(block) = &f.block else { return (vec![], vec![]) };
    let mut v = Finder { text: &k.file_of(f).text, func, next, sites: vec![], mutants: vec![] };
    if let Some(first) = block.stmts.first() {
        let at = first.span().byte_range().start;
        let value = |t: &syn::Type| {
            let t = t.to_token_stream().to_string();
            match t.split([' ', '<']).next() {
                Some("Result") => "Ok(::core::default::Default::default())",
                Some("bool") => "false",
                Some("impl" | "!") => "",
                _ => "::core::default::Default::default()",
            }
        };
        let value = match &f.sig.output {
            ReturnType::Default => Some(""),
            ReturnType::Type(_, t) => Some(value(t)).filter(|v| !v.is_empty()),
        };
        // For a body that is a single literal this would repeat the literal's own change.
        let trivial = block.stmts.len() == 1 && matches!(first, Stmt::Expr(Expr::Lit(_), None));
        if let Some(value) = value.filter(|_| !trivial) {
            let what = match value {
                "" => "removed the whole body".to_string(),
                "false" => "always returns `false`".into(),
                v => format!("always returns `{}`", v.replace("::core::default::Default::default()", "Default::default()")),
            };
            v.add(at..at, Kind::Entry, value.into(), what);
        }
    }
    v.visit_block(block);
    (v.sites, v.mutants)
}

/// Rewrites `range` of `text` so that every alternative is compiled in and chosen at run time.
/// `mark` receives the output range of each alternative.
pub fn render(text: &str, range: Range<usize>, sites: &[&Site], banned: &HashSet<u32>, out: &mut String, mark: &mut dyn FnMut(Range<usize>, u32)) {
    let mut at = range.start;
    let mut i = 0;
    while i < sites.len() {
        let s = sites[i];
        let inner = sites[i + 1..].iter().take_while(|c| c.range.end <= s.range.end && c.range.start < s.range.end).count();
        let nested = &sites[i + 1..i + 1 + inner];
        i += 1 + inner;
        out.push_str(&text[at..s.range.start]);
        at = s.range.end;
        let alts: Vec<_> = s.alts.iter().filter(|a| !banned.contains(&a.0)).collect();
        let Some(first) = alts.first() else {
            render(text, s.range.clone(), nested, banned, out, mark);
            continue;
        };
        if s.kind == Kind::Entry {
            let start = out.len();
            out.push_str(&format!("if crate::__yacel::m({0}) == {0} {{ return {1}; }} ", first.0, first.1));
            mark(start..out.len(), first.0);
            continue;
        }
        if s.kind == Kind::Expr {
            out.push('(');
        }
        out.push_str(&format!("match crate::__yacel::m({}) {{ ", first.0));
        for (id, code) in &alts {
            let start = out.len();
            out.push_str(&format!("{id} => {}, ", if s.kind == Kind::Stmt { "{}" } else { code }));
            mark(start..out.len(), *id);
        }
        out.push_str("_ => ");
        if s.kind == Kind::Stmt {
            out.push_str("{ ");
        }
        render(text, s.range.clone(), nested, banned, out, mark);
        out.push_str(if s.kind == Kind::Stmt { " } } " } else { " })" });
    }
    out.push_str(&text[at..range.end]);
}

/// Order required by `render`: by start, enclosing sites first, entry points before everything.
pub fn sort(sites: &mut [&Site]) {
    sites.sort_by_key(|s| (s.range.start, s.kind != Kind::Entry, std::cmp::Reverse(s.range.end), s.kind != Kind::Stmt));
}
