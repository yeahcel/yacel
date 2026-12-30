//! Writes input generators, value printers and probe tests for one crate target.
//!
//! Everything here is a syntactic guess that the compiler later confirms: code that does not
//! compile is dropped by `copy.rs` and reported as not verified, never silently ignored.

use crate::effects::{self, Literals};
use crate::index::{cfg_text, Func, Krate, Owner, Res, Shape, TypeDef};
use quote::{quote, ToTokens};
use std::collections::{HashMap, HashSet};
use syn::visit_mut::{self, VisitMut};
use syn::{Fields, FnArg, GenericArgument, GenericParam, PathArguments, ReturnType, Type, TypeParamBound};

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum Mode {
    Gen,
    Show,
}

/// Type path (or foreign type name) and what is generated for it.
pub type TypeImpl = (String, Mode);

pub struct Planner<'a> {
    k: &'a Krate,
    /// Impls that turned out not to compile.
    banned: &'a HashSet<TypeImpl>,
    memo: HashMap<TypeImpl, Result<(), String>>,
    /// Module that must contain the impl, its key and its code.
    pub impls: Vec<(usize, TypeImpl, String)>,
    pub lits: Literals,
}

const NUMBERS: &[&str] = &["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64"];
const RT: &str = "crate::__yacel";
/// Printed in place of a value that cannot be read, such as a function pointer.
pub const HIDDEN: &str = "<hidden>";

fn src(t: &impl ToTokens) -> String {
    let s = t.to_token_stream().to_string();
    let s = s.strip_prefix(":: ").map(|r| format!("::{r}")).unwrap_or(s);
    // `K : :: std` must not become `K :::std`.
    s.replace(": :: ", ": \u{1}").replace(" :: ", "::").replace('\u{1}', "::").replace(" <", "<").replace("< ", "<").replace(" >", ">").replace("& ", "&").replace(" ,", ",")
}

fn last_args(p: &syn::Path) -> Vec<&Type> {
    match p.segments.last().map(|s| &s.arguments) {
        Some(PathArguments::AngleBracketed(a)) => {
            a.args.iter().filter_map(|a| if let GenericArgument::Type(t) = a { Some(t) } else { None }).collect()
        }
        _ => vec![],
    }
}

fn item_of<'a>(bounds: impl Iterator<Item = &'a TypeParamBound>) -> Option<Type> {
    bounds.into_iter().find_map(|b| {
        let TypeParamBound::Trait(t) = b else { return None };
        let seg = t.path.segments.last()?;
        let PathArguments::AngleBracketed(a) = &seg.arguments else { return None };
        if !matches!(seg.ident.to_string().as_str(), "Iterator" | "IntoIterator" | "DoubleEndedIterator" | "ExactSizeIterator") {
            return None;
        }
        a.args.iter().find_map(|a| match a {
            GenericArgument::AssocType(t) if t.ident == "Item" => Some(t.ty.clone()),
            _ => None,
        })
    })
}

/// Replaces `Self`, generic parameters and named lifetimes by concrete ones.
#[derive(Default)]
struct Concrete {
    self_ty: Option<Type>,
    /// `Item` of parameter `A` in `A::Item`.
    assoc: HashMap<(String, String), Type>,
    map: HashMap<String, Type>,
    /// Item types of the stand-ins, still to be checked.
    inner: Vec<Type>,
}

impl VisitMut for Concrete {
    fn visit_type_mut(&mut self, t: &mut Type) {
        if let Type::Path(p) = t {
            if let Some(id) = p.path.get_ident().filter(|_| p.qself.is_none()) {
                let new = if id == "Self" { self.self_ty.clone() } else { self.map.get(&id.to_string()).cloned() };
                if let Some(new) = new {
                    *t = new;
                    return;
                }
            } else if p.path.segments.len() == 2 && p.qself.is_none() {
                let (a, b) = (&p.path.segments[0].ident, &p.path.segments[1].ident);
                if let Some(new) = self.assoc.get(&(a.to_string(), b.to_string())) {
                    *t = new.clone();
                    return;
                }
            }
        }
        visit_mut::visit_type_mut(self, t);
    }
    fn visit_expr_mut(&mut self, e: &mut syn::Expr) {
        // Array lengths: `[T; N]`
        let name = if let syn::Expr::Path(p) = &*e { p.path.get_ident().map(|i| i.to_string()) } else { None };
        match name.and_then(|n| self.map.get(&n)) {
            Some(Type::Verbatim(v)) => *e = syn::Expr::Verbatim(v.clone()),
            _ => visit_mut::visit_expr_mut(self, e),
        }
    }
    fn visit_lifetime_mut(&mut self, l: &mut syn::Lifetime) {
        if l.ident != "_" {
            *l = syn::Lifetime::new("'static", l.span());
        }
    }
}

/// `X` in `AsRef<[X]>` or `Into<Vec<X>>`.
fn view_of<'b>(bounds: impl Iterator<Item = &'b TypeParamBound>) -> Option<Type> {
    bounds.into_iter().find_map(|b| {
        let TypeParamBound::Trait(t) = b else { return None };
        if !["AsRef", "Borrow", "Into", "AsMut"].iter().any(|n| t.path.segments.last().is_some_and(|s| s.ident == n)) {
            return None;
        }
        match last_args(&t.path).into_iter().next()? {
            Type::Slice(s) => Some((*s.elem).clone()),
            Type::Path(p) if p.path.segments.last()?.ident == "Vec" => last_args(&p.path).into_iter().next().cloned(),
            _ => None,
        }
    })
}

/// A concrete type that satisfies the bounds, and the type inside it that needs a generator.
fn stand_in(name: &str, bounds: &[&TypeParamBound]) -> Result<(Type, Option<Type>), String> {
    let wrap = |outer: &str, inner: Type| syn::parse_str(&format!("{RT}::{outer}<{}>", src(&inner))).map(|t| (t, Some(inner))).map_err(|e| e.to_string());
    if let Some(item) = item_of(bounds.iter().copied()) {
        return wrap("Items", item);
    }
    if let Some(item) = view_of(bounds.iter().copied()) {
        return wrap("List", item);
    }
    let has = |name: &str| bounds.iter().any(|b| matches!(b, TypeParamBound::Trait(t) if t.path.segments.last().is_some_and(|s| s.ident == name)));
    let fixed = |t: &str| syn::parse_str(t).map(|t| (t, None)).map_err(|e| e.to_string());
    if has("Write") {
        // `fmt::Write` takes text and `io::Write` bytes. The wrong guess does not compile.
        let text = bounds.iter().any(|b| src(*b).contains("fmt"));
        return fixed(&if text { format!("{RT}::Str") } else { format!("{RT}::List<u8>") });
    }
    if has("Read") || has("BufRead") {
        return fixed("&'static [u8]");
    }
    // `Into<X>` is satisfied by `X` itself.
    let target = bounds.iter().find_map(|b| match b {
        TypeParamBound::Trait(t) if t.path.segments.last()?.ident == "Into" => last_args(&t.path).into_iter().next(),
        _ => None,
    });
    if let Some(t) = target.filter(|t| !src(*t).contains("str")) {
        return Ok((t.clone(), Some(t.clone())));
    }
    let text: Vec<String> = bounds.iter().map(|b| src(*b)).collect();
    for (view, owned) in [("Path>", "PathBuf"), ("OsStr>", "OsString")] {
        if text.iter().any(|b| b.contains("AsRef<") && b.ends_with(view) && !b.trim_end_matches(view).ends_with(char::is_alphanumeric)) {
            return fixed(&format!("{RT}::{owned}"));
        }
    }
    if has("BuildHasher") {
        return fixed(&format!("{RT}::std::collections::hash_map::RandomState"));
    }
    concrete_for(name, &text.join(" + ")).map(|t| (t, None))
}

fn concrete_for(name: &str, bounds: &str) -> Result<Type, String> {
    let words: HashSet<&str> = bounds.split(|c: char| !c.is_alphanumeric()).collect();
    if ["Fn", "FnMut", "FnOnce", "Iterator", "IntoIterator", "Future", "Read", "Write", "Error"].iter().any(|w| words.contains(w)) {
        return Err(format!("no concrete type is known for `{name}: {}`", bounds.trim()));
    }
    let text = ["str", "String", "Display", "ToString"].iter().any(|w| words.contains(w));
    syn::parse_str(if text { "crate::__yacel::Str" } else { "i32" }).map_err(|e| e.to_string())
}

/// The type as it can be written anywhere in the crate.
fn qualify(k: &Krate, module: usize, t: &Type) -> Type {
    struct Q<'a>(&'a Krate, usize);
    impl VisitMut for Q<'_> {
        fn visit_path_mut(&mut self, p: &mut syn::Path) {
            visit_mut::visit_path_mut(self, p);
            let segs: Vec<String> = p.segments.iter().map(|s| s.ident.to_string()).collect();
            let full = match self.0.resolve(self.1, &segs) {
                Res::Local(l) => match self.0.find_type(&l) {
                    Some(i) => ["crate".to_string()].iter().chain(&self.0.modules[self.0.types[i].module].path).chain([&self.0.types[i].name]).cloned().collect::<Vec<_>>().join("::"),
                    None => return,
                },
                Res::Std(s) if s.len() > 1 => format!("{RT}::std::{}", s.join("::")),
                _ => return,
            };
            if let (Ok(mut new), Some(old)) = (syn::parse_str::<syn::Path>(&full), p.segments.last()) {
                if let Some(l) = new.segments.last_mut() {
                    l.arguments = old.arguments.clone();
                }
                *p = new;
            }
        }
    }
    let mut t = t.clone();
    Q(k, module).visit_type_mut(&mut t);
    t
}

/// The default of the type parameter that `name` stands for in `impl<name> Type<name>`.
fn default_of(k: &Krate, f: &Func, name: &syn::Ident) -> Option<Type> {
    let Type::Path(p) = &f.owner.as_ref()?.ty else { return None };
    let at = last_args(&p.path).iter().position(|a| matches!(a, Type::Path(p) if p.path.is_ident(name)))?;
    let segs: Vec<String> = p.path.segments.iter().map(|s| s.ident.to_string()).collect();
    let Res::Local(path) = k.resolve(f.module, &segs) else { return None };
    let t = &k.types[k.find_type(&path)?];
    let default = t.generics.type_params().nth(at)?.default.clone()?;
    Some(qualify(k, t.module, &default))
}

fn bounds_of<'a>(g: &'a syn::Generics, t: &'a syn::TypeParam) -> Vec<&'a TypeParamBound> {
    let clause = g.where_clause.iter().flat_map(|w| &w.predicates).filter_map(|w| match w {
        syn::WherePredicate::Type(w) if t.ident == src(&w.bounded_ty) => Some(&w.bounds),
        _ => None,
    });
    t.bounds.iter().chain(clause.flatten()).collect()
}

impl Concrete {
    fn new(plan: &mut Planner, f: &Func) -> Result<Concrete, String> {
        let mut c = Concrete::default();
        for g in f.owner.iter().map(|o| &o.generics).chain([&f.sig.generics]) {
            for p in &g.params {
                match p {
                    GenericParam::Type(t) => {
                        let bounds = bounds_of(g, t);
                        let name = t.ident.to_string();
                        if let Some(d) = default_of(plan.k, f, &t.ident) {
                            c.map.insert(name, d);
                            continue;
                        }
                        if let Some((ty, types)) = plan.implementer(f.module, &bounds) {
                            c.assoc.extend(types.into_iter().map(|(n, t)| ((name.clone(), n), t)));
                            c.map.insert(name, ty);
                            continue;
                        }
                        let (ty, inner) = stand_in(&name, &bounds)?;
                        c.inner.extend(inner);
                        c.map.insert(t.ident.to_string(), ty);
                    }
                    GenericParam::Const(p) => {
                        // Different values, since equal ones are often forbidden.
                        let n = c.map.len();
                        let value = match src(&p.ty).as_str() {
                            "bool" => "true".to_string(),
                            "char" => format!("{:?}", ['*', '?', '#', 'a', 'b'][n % 5]),
                            _ => (3 + n).to_string(),
                        };
                        let value = value.parse().map_err(|_| "has an unusual const parameter")?;
                        c.map.insert(p.ident.to_string(), Type::Verbatim(value));
                    }
                    GenericParam::Lifetime(_) => {}
                }
            }
        }
        if let Some(o) = &f.owner {
            let mut ty = o.ty.clone();
            c.visit_type_mut(&mut ty);
            c.self_ty = Some(ty);
        }
        let inner = std::mem::take(&mut c.inner);
        c.inner = inner.iter().map(|t| c.of(t)).collect();
        Ok(c)
    }
    fn of(&mut self, t: &Type) -> Type {
        let mut t = t.clone();
        self.visit_type_mut(&mut t);
        t
    }
}

enum Wrap {
    Plain,
    Opt,
    Res,
}

impl<'a> Planner<'a> {
    pub fn new(k: &'a Krate, banned: &'a HashSet<TypeImpl>) -> Self {
        Planner { k, banned, memo: HashMap::new(), impls: vec![], lits: Literals::default() }
    }

    /// A type of this crate, or a simple one, for which the crate implements the trait it asks for,
    /// and the associated types it has there.
    fn implementer(&mut self, module: usize, bounds: &[&TypeParamBound]) -> Option<(Type, Vec<(String, Type)>)> {
        let k = self.k;
        let wanted = bounds.iter().find_map(|b| {
            let TypeParamBound::Trait(t) = b else { return None };
            let segs: Vec<String> = t.path.segments.iter().map(|s| s.ident.to_string()).collect();
            matches!(k.resolve(module, &segs), Res::Local(_)).then(|| segs.last().cloned())?
        })?;
        let named = |i: &&crate::index::ImplFact| i.owner.trait_path.as_ref().and_then(|p| p.segments.last()).is_some_and(|s| s.ident == wanted);
        for i in k.impls.iter().filter(named).take(20) {
            let mut c = Concrete::default();
            for (n, p) in i.owner.generics.params.iter().enumerate() {
                match p {
                    GenericParam::Type(t) => {
                        let ty = stand_in(&t.ident.to_string(), &bounds_of(&i.owner.generics, t));
                        c.map.insert(t.ident.to_string(), ty.map_or_else(|_| syn::parse_quote!(i32), |t| t.0));
                    }
                    GenericParam::Const(p) => drop(c.map.insert(p.ident.to_string(), Type::Verbatim((3 + n).to_string().parse().ok()?))),
                    GenericParam::Lifetime(_) => {}
                }
            }
            // `impl<T: ..> Trait for T` says nothing about which types fit.
            let blanket = matches!(&i.owner.ty, Type::Path(p) if p.path.get_ident().is_some_and(|n| c.map.contains_key(&n.to_string())));
            let ty = qualify(k, i.module, &c.of(&i.owner.ty));
            let none = HashSet::new();
            if blanket || matches!(ty, Type::Reference(_)) || self.check(&ty, i.module, &none, Mode::Gen).is_err() || self.check(&ty, i.module, &none, Mode::Show).is_err() {
                continue;
            }
            return Some((ty, i.types.iter().map(|(n, t)| (n.clone(), qualify(k, i.module, &c.of(t)))).collect()));
        }
        None
    }

    fn check(&mut self, t: &Type, module: usize, scope: &HashSet<String>, mode: Mode) -> Result<(), String> {
        let no = || Err(format!("no {} for type `{}`", if mode == Mode::Gen { "input generator" } else { "printer" }, src(t)));
        match t {
            Type::Paren(p) => self.check(&p.elem, module, scope, mode),
            Type::Group(p) => self.check(&p.elem, module, scope, mode),
            Type::Reference(r) if mode == Mode::Show || r.mutability.is_none() => self.check(&r.elem, module, scope, mode),
            Type::Slice(s) => self.check(&s.elem, module, scope, mode),
            Type::Array(a) => self.check(&a.elem, module, scope, mode),
            Type::Tuple(t) if t.elems.len() <= 5 => t.elems.iter().try_for_each(|t| self.check(t, module, scope, mode)),
            // The value of a const parameter.
            Type::Verbatim(_) => Ok(()),
            Type::TraitObject(o) if mode == Mode::Show && src(o).contains("Error") => Ok(()),
            Type::Path(p) if p.qself.is_none() => {
                let segs: Vec<String> = p.path.segments.iter().map(|s| s.ident.to_string()).collect();
                if segs.len() == 1 && scope.contains(&segs[0]) || src(t).starts_with("crate::__yacel") {
                    return Ok(());
                }
                let mut args = last_args(&p.path);
                let place = self.k.resolve(module, &segs);
                // An import may have renamed the type.
                let name = match &place {
                    Res::Std(p) => p.last(),
                    _ => segs.last(),
                };
                let name = name.map(String::as_str).unwrap_or_default();
                let basic = NUMBERS.contains(&name) || ["bool", "char", "str", "String", "Option", "Result", "Vec", "Box"].contains(&name);
                let known = match &place {
                    Res::Local(path) => {
                        let Some(i) = self.k.find_type(path) else { return no() };
                        self.local(i, mode)?;
                        true
                    }
                    Res::Prelude => basic,
                    // `use core::char;` names the module and the type alike.
                    Res::Std(path) if path.len() == 1 && basic => true,
                    Res::Std(path) => {
                        let both = ["HashMap", "HashSet", "BTreeMap", "BTreeSet", "VecDeque", "Rc", "Arc", "Duration", "SystemTime", "Vec", "String", "Box", "Option", "Chars", "Reverse", "Wrapping", "Range", "RangeInclusive", "PathBuf", "Path", "OsString", "Cow", "RandomState"];
                        let show = ["Ordering", "ParseIntError", "ParseFloatError", "TryFromIntError", "ParseBoolError", "ParseCharError", "Utf8Error", "FromUtf8Error", "SystemTimeError", "Infallible", "CharIndices", "Bytes", "OsStr", "ErrorKind", "StripPrefixError"];
                        let atomic = path.first().is_some_and(|m| m == "sync") && name == "Ordering";
                        let text = mode == Mode::Show && args.is_empty() && path.len() > 1 && name.ends_with("Error");
                        text && !show.contains(&name) && path[0] != "fmt" && path[0] != "io" && self.foreign(module, &format!("{RT}::std::{}", path.join("::"))).is_ok()
                            || both.contains(&name)
                            || name == "Result"
                            || name == "Iter" && path[0] == "slice"
                            || name == "IntoIter" && path[0] == "vec"
                            || mode == Mode::Show && !atomic && (show.contains(&name) || *path == ["fmt", "Error"] || *path == ["io", "Error"])
                    }
                    Res::Extern(c) if name == "Result" && (c == "anyhow" || c == "eyre") && args.len() == 1 => {
                        self.foreign(module, &format!("{c}::Error"))?;
                        true
                    }
                    Res::Extern(c) if mode == Mode::Show && !args.iter().any(|a| a.to_token_stream().to_string().split(' ').any(|w| scope.contains(w))) => {
                        self.foreign(module, &src(p).replace("'static", "'_")).map_err(|e| format!("{e} of crate `{c}`"))?;
                        return Ok(());
                    }
                    _ => false,
                };
                if !known {
                    return no();
                }
                if name == "HashMap" || name == "HashSet" {
                    args.truncate(if name == "HashMap" { 2 } else { 1 }); // the hasher is not shown
                }
                args.into_iter().try_for_each(|a| self.check(a, module, scope, mode))
            }
            _ => no(),
        }
    }

    /// Prints a type of another crate through its `Debug` text.
    fn foreign(&mut self, module: usize, path: &str) -> Result<(), String> {
        let name = if path.contains('<') { path } else { path.rsplit("::").next().unwrap_or(path) };
        let key = (format!("extern {name}"), Mode::Show);
        if self.banned.contains(&key) {
            return Err(format!("no printer for type `{path}`"));
        }
        if self.memo.insert(key.clone(), Ok(())).is_none() {
            let code = format!("impl {RT}::Show for {path} {{ fn show(&self, o: &mut {RT}::Str) {{ o.push_str(&{RT}::text_of({RT}::core::format_args!(\"{{self:?}}\"))) }} }}");
            self.impls.push((module, key, code));
        }
        Ok(())
    }

    /// Makes sure `impl Gen/Show` exists for a type of this crate.
    fn local(&mut self, i: usize, mode: Mode) -> Result<(), String> {
        let t = &self.k.types[i];
        let key = (format!("{}::{}", self.k.modules[t.module].path.join("::"), t.name), mode);
        if let Some(r) = self.memo.get(&key) {
            return r.clone();
        }
        // Assume success while looking at the fields, so that recursive types terminate.
        self.memo.insert(key.clone(), Ok(()));
        let r = if self.banned.contains(&key) {
            Err(format!("no {} for type `{}` compiles", if mode == Mode::Gen { "input generator" } else { "printer" }, t.name))
        } else if mode == Mode::Gen {
            self.gen_impl(i)
        } else {
            self.show_impl(i)
        };
        let r = r.map(|code| {
            if let Some(code) = code {
                self.impls.push((t.module, key.clone(), format!("{}{code}", t.cfg)));
            }
        });
        self.memo.insert(key, r.clone());
        r
    }

    fn scope(t: &TypeDef) -> HashSet<String> {
        let consts = t.generics.const_params().map(|p| p.ident.to_string());
        t.generics.type_params().map(|p| p.ident.to_string()).chain(consts).collect()
    }

    fn fields(&mut self, f: &Fields, module: usize, scope: &HashSet<String>, mode: Mode) -> Result<(), String> {
        f.iter().try_for_each(|f| self.check(&f.ty, module, scope, mode))
    }

    fn show_impl(&mut self, i: usize) -> Result<Option<String>, String> {
        let t = &self.k.types[i];
        let scope = Self::scope(t);
        // Fields without a printer, such as closures, are shown as hidden and counted in the report.
        let secret = |s: &mut Self, f: &Fields| -> Vec<bool> { f.iter().map(|f| s.check(&f.ty, t.module, &scope, Mode::Show).is_err()).collect() };
        let body = |head: &str, f: &Fields, secret: &[bool], place: &dyn Fn(usize, &syn::Field) -> String| {
            let mut s = format!("o.push_str({head:?});");
            let (open, close) = if matches!(f, Fields::Named(_)) { (" { ", " }") } else { ("(", ")") };
            for (n, field) in f.iter().enumerate() {
                let name = field.ident.as_ref().map(|i| format!("{i}: ")).unwrap_or_default();
                let sep = if n == 0 { open } else { ", " };
                if secret[n] {
                    s += &format!("{}{{ o.push_str({:?}); }}", cfg_text(&field.attrs), format!("{sep}{name}{HIDDEN}"));
                    continue;
                }
                s += &format!("{}{{ o.push_str({:?}); {RT}::Show::show({}, o); }}", cfg_text(&field.attrs), format!("{sep}{name}"), place(n, field));
            }
            if !f.is_empty() {
                s += &format!("o.push_str({close:?});");
            }
            s
        };
        let code = match &t.shape {
            Shape::Alias(a) => return self.check(a, t.module, &scope, Mode::Show).map(|_| None),
            Shape::Other => return Err(format!("type `{}` cannot be read field by field", t.name)),
            Shape::Struct(f) => {
                let secret = secret(self, f);
                if !secret.is_empty() && secret.iter().all(|s| *s) {
                    self.fields(f, t.module, &scope, Mode::Show)?;
                }
                body(&t.name, f, &secret, &|n, f| f.ident.as_ref().map_or(format!("&self.{n}"), |i| format!("&self.{i}")))
            }
            Shape::Enum(vs) => {
                let mut arms = String::new();
                for v in vs {
                    let cfg = cfg_text(&v.attrs);
                    if self.fields(&v.fields, t.module, &scope, Mode::Show).is_err() {
                        let rest = if matches!(v.fields, Fields::Named(_)) { "{ .. }" } else { "(..)" };
                        arms += &format!("{cfg}Self::{} {rest} => o.push_str({:?}),\n", v.ident, format!("{}({HIDDEN})", v.ident));
                        continue;
                    }
                    let names: Vec<String> = (0..v.fields.len()).map(|n| format!("f{n}")).collect();
                    let pat = match &v.fields {
                        Fields::Unit => String::new(),
                        Fields::Unnamed(_) => format!("({})", names.join(", ")),
                        Fields::Named(f) => {
                            let l: Vec<String> = f.named.iter().zip(&names).map(|(f, n)| format!("{}{}: {n}", cfg_text(&f.attrs), src(&f.ident))).collect();
                            format!(" {{ {} }}", l.join(", "))
                        }
                    };
                    arms += &format!("{cfg}Self::{}{pat} => {{ {} }}\n", v.ident, body(&v.ident.to_string(), &v.fields, &vec![false; v.fields.len()], &|n, _| format!("f{n}")));
                }
                if vs.is_empty() { "match *self {}".into() } else { format!("match self {{ {arms} }}") }
            }
        };
        let mut g = t.generics.clone();
        g.type_params_mut().for_each(|p| p.bounds.push(syn::parse_quote!(crate::__yacel::Show)));
        let (head, args, wh) = g.split_for_impl();
        let (head, args, wh) = (src(&head), src(&args), src(&wh));
        Ok(Some(format!("impl{head} {RT}::Show for {}{args} {wh} {{ fn show(&self, o: &mut {RT}::Str) {{ {code} }} }}", t.name)))
    }

    /// Inherent functions of the type that can be called with generated arguments.
    fn methods(&self, i: usize) -> Vec<(usize, bool)> {
        let t = &self.k.types[i];
        let mut out = vec![];
        for n in 0..self.k.funcs.len() {
            let f = &self.k.funcs[n];
            let Some(o) = &f.owner else { continue };
            let default = f.trait_.as_deref() == Some("Default");
            let name = [t.name.clone()];
            let same = f.self_ty.as_ref() == Some(&t.name)
                && matches!(self.k.resolve(f.module, &name), Res::Local(p) if self.k.find_type(&p) == Some(i));
            if !same || f.gated && f.cfg != t.cfg || f.is_test || (o.trait_path.is_some() && !default) || f.sig.generics.type_params().next().is_some() {
                continue;
            }
            out.push((n, f.is_pub || default));
        }
        if t.is_pub && out.iter().any(|m| m.1) {
            out.retain(|m| m.1);
        }
        out
    }

    /// `name(Gen::make(r), ...)` for a method of the type, if all arguments can be generated.
    fn call(&mut self, func: usize) -> Option<(String, bool)> {
        let f = &self.k.funcs[func];
        let lits = effects::runnable(self.k, func).ok()?.lits;
        let owner = f.owner.as_ref()?;
        let scope: HashSet<String> = owner.generics.type_params().map(|p| p.ident.to_string()).collect();
        let (mut args, mut leaf) = (vec![], true);
        for a in &f.sig.inputs {
            match a {
                FnArg::Receiver(r) if r.colon_token.is_some() => return None,
                FnArg::Receiver(r) => args.push(if r.reference.is_some() { "&mut v" } else { "v" }.to_string()),
                FnArg::Typed(t) => {
                    let ty = Concrete { self_ty: Some(owner.ty.clone()), ..Default::default() }.of(&t.ty);
                    self.check(&ty, f.module, &scope, Mode::Gen).ok()?;
                    leaf &= !self.names_local(&ty);
                    args.push(format!("{RT}::Gen::make(r)"));
                }
            }
        }
        self.lits.add(lits);
        Some((format!("Self::{}({})", f.sig.ident, args.join(", ")), leaf))
    }

    fn names_local(&self, t: &impl ToTokens) -> bool {
        let text = t.to_token_stream().to_string();
        text.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w == "Self" || self.k.types.iter().any(|t| t.name == w))
    }

    fn gen_impl(&mut self, i: usize) -> Result<Option<String>, String> {
        let t = &self.k.types[i];
        let scope = Self::scope(t);
        if let Shape::Alias(a) = &t.shape {
            return self.check(a, t.module, &scope, Mode::Gen).map(|_| None);
        }
        let make = |f: &Fields| match f {
            Fields::Unit => String::new(),
            Fields::Unnamed(f) => format!("({})", vec![format!("{RT}::Gen::make(r)"); f.unnamed.len()].join(", ")),
            Fields::Named(f) => {
                let l: Vec<String> = f.named.iter().map(|f| format!("{}{}: {RT}::Gen::make(r)", cfg_text(&f.attrs), src(&f.ident))).collect();
                format!(" {{ {} }}", l.join(", "))
            }
        };
        // Private fields usually hide a rule. Going through the type's own constructors keeps it.
        let hidden = matches!(&t.shape, Shape::Struct(f) if f.iter().any(|f| matches!(f.vis, syn::Visibility::Inherited)));
        let hidden = hidden || matches!(t.shape, Shape::Other);
        let code = match self.built(i).filter(|_| hidden) {
            Some(code) => code,
            None => match &t.shape {
                Shape::Struct(f) => {
                    self.fields(f, t.module, &scope, Mode::Gen)?;
                    format!("r.nest(|r| Self{})", make(f))
                }
                Shape::Enum(vs) if !vs.is_empty() => {
                    let (mut arms, mut leaves) = (String::new(), vec![]);
                    // Variants that hold closures and the like are left out.
                    let mut usable = vec![];
                    let mut last = String::new();
                    for v in vs.iter().filter(|v| cfg_text(&v.attrs).is_empty()) {
                        match self.fields(&v.fields, t.module, &scope, Mode::Gen) {
                            Ok(()) => usable.push(v),
                            Err(e) => last = e,
                        }
                    }
                    if usable.is_empty() {
                        return Err(last);
                    }
                    for (n, v) in usable.iter().enumerate() {
                        if !self.names_local(&v.fields) {
                            leaves.push(n);
                        }
                        arms += &format!("{} => Self::{}{},\n", if n + 1 == usable.len() { "_".into() } else { n.to_string() }, v.ident, make(&v.fields));
                    }
                    format!("let n = r.variant({}, &{leaves:?}); r.nest(|r| match n {{ {arms} }})", usable.len())
                }
                _ => return Err(format!("no way to build a value of type `{}`", t.name)),
            },
        };
        let mut fix = Concrete::default();
        let mut g = t.generics.clone();
        // Constructors usually exist for the default only, such as the standard hasher.
        let default = |p: &GenericParam| if let GenericParam::Type(t) = p { t.default.clone() } else { None };
        g.params = g.params.into_iter().filter(|p| !matches!(p, GenericParam::Lifetime(_)) && default(p).is_none()).collect();
        let needs = self.needs(i);
        g.type_params_mut().for_each(|p| p.bounds.extend(needs.iter().filter(|n| p.ident == n.0).map(|n| n.1.clone())));
        g.type_params_mut().for_each(|p| p.bounds.push(syn::parse_quote!(crate::__yacel::Gen)));
        g.type_params_mut().for_each(|p| p.bounds.push(syn::parse_quote!('static)));
        fix.visit_generics_mut(&mut g);
        let (head, _, wh) = g.split_for_impl();
        let args: Vec<String> = t.generics.params.iter().map(|p| match p {
            GenericParam::Type(p) => p.default.as_ref().map_or(p.ident.to_string(), |d| src(&qualify(self.k, t.module, d))),
            GenericParam::Const(c) => c.ident.to_string(),
            GenericParam::Lifetime(_) => "'static".into(),
        }).collect();
        let args = if args.is_empty() { String::new() } else { format!("<{}>", args.join(", ")) };
        Ok(Some(format!("impl{} {RT}::Gen for {}{args} {} {{ fn make(r: &mut {RT}::R) -> Self {{ {code} }} }}", src(&head), t.name, src(&wh))))
    }

    /// What the type's own functions ask of its parameters, such as `K: Hash + Eq`.
    fn needs(&self, i: usize) -> Vec<(String, TypeParamBound)> {
        let (k, t) = (self.k, &self.k.types[i]);
        let mut out: Vec<(String, TypeParamBound)> = vec![];
        for (n, _) in self.methods(i) {
            let f = &k.funcs[n];
            let Some(Owner { generics, ty: Type::Path(p), .. }) = &f.owner else { continue };
            for (arg, own) in last_args(&p.path).into_iter().zip(t.generics.type_params()) {
                let Some(p) = generics.type_params().find(|p| p.ident == src(arg)) else { continue };
                for b in bounds_of(generics, p) {
                    let TypeParamBound::Trait(b) = b else { continue };
                    // A bound that names other parameters would need them renamed too.
                    let segs: Vec<String> = b.path.segments.iter().map(|s| s.ident.to_string()).collect();
                    let path = match k.resolve(f.module, &segs) {
                        Res::Std(s) if s.len() > 1 => format!("{RT}::std::{}", s.join("::")),
                        Res::Prelude => segs.join("::"),
                        _ => continue,
                    };
                    let known = out.iter().any(|(n, o)| own.ident == n && src(o) == path);
                    if let (false, false, Ok(b)) = (known, src(b).contains(['<', '?']), syn::parse_str(&path)) {
                        out.push((own.ident.to_string(), b));
                    }
                }
            }
        }
        out
    }

    /// Builds a value with a constructor followed by a few random mutating calls.
    fn built(&mut self, i: usize) -> Option<String> {
        let name = self.k.types[i].name.clone();
        let (mut makers, mut leaves, mut steps) = (vec![], vec![], vec![]);
        for (n, _) in self.methods(i) {
            let f = &self.k.funcs[n];
            let recv = f.sig.inputs.first().and_then(|a| if let FnArg::Receiver(r) = a { Some(r) } else { None });
            let returns = match &f.sig.output {
                ReturnType::Type(_, t) => self_wrap(t, &name),
                _ => None,
            };
            match (recv, returns) {
                (None, Some(w)) => {
                    let Some((call, leaf)) = self.call(n) else { continue };
                    if leaf {
                        leaves.push(makers.len());
                    }
                    makers.push(match w {
                        Wrap::Plain => format!("{RT}::Maybe::Some({call})"),
                        Wrap::Opt => call,
                        Wrap::Res => format!("{call}.ok()"),
                    });
                }
                (Some(r), _) if r.reference.is_some() && r.mutability.is_some() && steps.len() < 12 => {
                    if let Some((call, _)) = self.call(n) {
                        steps.push(format!("{{ let _ = {call}; }}"));
                    }
                }
                (Some(r), Some(Wrap::Plain)) if r.reference.is_none() && steps.len() < 12 => {
                    if let Some((call, _)) = self.call(n) {
                        steps.push(format!("{{ v = {call}; }}"));
                    }
                }
                _ => {}
            }
        }
        if makers.is_empty() {
            return None;
        }
        let arms = |l: &[String]| -> String {
            l.iter().enumerate().map(|(n, c)| if n + 1 == l.len() { format!("_ => {c},\n") } else { format!("{n} => {c},\n") }).collect()
        };
        let change = match steps.len() {
            0 => String::new(),
            n => format!("for _ in 0..r.below(6) {{ match r.below({n}) {{ {} }} }}", arms(&steps)),
        };
        Some(format!(
            "r.nest(|r| {{ for _ in 0..30 {{ let v: {RT}::Maybe<Self> = match r.variant({}, &{leaves:?}) {{ {} }};
            if let {RT}::Maybe::Some(mut v) = v {{ {change} return v; }} }} panic!(\"every constructor call was rejected\") }})",
            makers.len(),
            arms(&makers)
        ))
    }

    /// The body of a probe: generate arguments, call the function, record what is visible outside.
    pub fn probe(&mut self, func: usize) -> Result<String, String> {
        let f = &self.k.funcs[func];
        if f.name == "main" && f.self_ty.is_none() {
            return Err("is the program entry point".into());
        }
        if f.self_ty.is_some() && f.owner.is_none() {
            return Err("is a default trait method".into());
        }
        let lits = effects::runnable(self.k, func)?.lits;
        self.lits.add(lits);
        let none = HashSet::new();
        let mut fix = Concrete::new(self, f)?;
        for t in std::mem::take(&mut fix.inner) {
            self.check(&t, f.module, &none, Mode::Gen)?;
            self.check(&t, f.module, &none, Mode::Show)?;
        }
        let (mut pre, mut args, mut after) = (String::new(), vec![], String::new());
        let mut input = |n: usize, name: &str, ty: &str, pass: String, mutable: bool| {
            if ty.is_empty() {
                args.push(pass);
                return String::new();
            }
            pre += &format!("let mut a{n}: {ty} = {RT}::Gen::make(r);\n");
            args.push(pass);
            if mutable {
                after += &format!("t.after({name:?}, &a{n});\n");
            }
            format!("t.input({name:?}, &a{n});\n")
        };
        let mut shown = String::new();
        let is_formatter = |t: &Type| matches!(t, Type::Reference(r) if r.mutability.is_some() && matches!(&*r.elem, Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "Formatter")));
        let mut fmt = false;
        // Unsized types are generated in their owned form and passed by reference.
        let k = self.k;
        let owned_text = |t: &Type| match t {
            Type::Slice(s) => format!("{RT}::List<{}>", src(&s.elem)),
            Type::Path(p) if p.path.is_ident("str") => format!("{RT}::Str"),
            Type::Path(p) => {
                let segs: Vec<String> = p.path.segments.iter().map(|s| s.ident.to_string()).collect();
                match k.resolve(f.module, &segs) {
                    Res::Std(s) if s == ["path", "Path"] => format!("{RT}::PathBuf"),
                    Res::Std(s) if s == ["ffi", "OsStr"] => format!("{RT}::OsString"),
                    _ => src(t),
                }
            }
            t => src(t),
        };
        for (n, a) in f.sig.inputs.iter().enumerate() {
            match a {
                FnArg::Receiver(r) => {
                    if r.colon_token.is_some() {
                        return Err("has an unusual `self` type".into());
                    }
                    let ty = fix.self_ty.clone().ok_or("has no known `Self`")?;
                    let owned = if let Type::Reference(r) = &ty { (*r.elem).clone() } else { ty };
                    self.check(&owned, f.module, &none, Mode::Gen)?;
                    self.check(&owned, f.module, &none, Mode::Show)?;
                    let by = match (&r.reference, &r.mutability) {
                        (Some(_), Some(_)) => "&mut ",
                        (Some(_), None) => "&",
                        _ => "",
                    };
                    shown += &input(n, "self", &owned_text(&owned), format!("{by}a{n}"), by == "&mut ");
                }
                FnArg::Typed(p) if is_formatter(&p.ty) => {
                    fmt = true;
                    input(n, "", "", "f".into(), false);
                }
                FnArg::Typed(p) => {
                    let name = if let syn::Pat::Ident(i) = &*p.pat { i.ident.to_string() } else { format!("arg{n}") };
                    let ty = fix.of(&p.ty);
                    let (mut owned, by, mutable) = match &ty {
                        Type::Reference(r) => ((*r.elem).clone(), if r.mutability.is_some() { "&mut " } else { "&" }, r.mutability.is_some()),
                        t => (t.clone(), "", false),
                    };
                    if let Type::ImplTrait(i) = &owned {
                        let (ty, inner) = stand_in(&name, &i.bounds.iter().collect::<Vec<_>>())?;
                        if let Some(t) = inner {
                            self.check(&t, f.module, &none, Mode::Gen)?;
                            self.check(&t, f.module, &none, Mode::Show)?;
                        }
                        owned = ty;
                    }
                    self.check(&owned, f.module, &none, Mode::Gen)?;
                    self.check(&owned, f.module, &none, Mode::Show)?;
                    shown += &input(n, &name, &owned_text(&owned), format!("{by}a{n}"), mutable);
                }
            }
        }
        let args = args.join(", ");
        let call = match (&f.owner, &fix.self_ty.clone()) {
            (Some(o), Some(ty)) => match &o.trait_path {
                Some(p) => {
                    let mut p = p.clone();
                    fix.visit_path_mut(&mut p);
                    format!("<{} as {}>::{}({args})", src(ty), src(&p), f.sig.ident).replace("'static", "'_")
                }
                None => format!("<{}>::{}({args})", src(ty), f.sig.ident).replace("'static", "'_"),
            },
            _ => format!("{}({args})", f.sig.ident),
        };
        // Whatever is written to a formatter is the result.
        let call = if fmt { format!("{RT}::text_of({RT}::core::format_args!(\"{{}}\", {RT}::fmt_with(|f| {call})))") } else { call };
        let out = match &f.sig.output {
            _ if fmt => "t.output(&out);\n".into(),
            ReturnType::Default if after.is_empty() => return Err("returns nothing and changes none of its arguments".into()),
            ReturnType::Default => String::new(),
            ReturnType::Type(_, t) => {
                let t = fix.of(t);
                let bounds = match &t {
                    Type::ImplTrait(i) => Some(&i.bounds),
                    Type::Path(p) => last_args(&p.path).into_iter().find_map(|a| if let Type::TraitObject(o) = a { Some(&o.bounds) } else { None }),
                    _ => None,
                };
                match bounds.and_then(|b| item_of(b.iter())) {
                    Some(item) => {
                        self.check(&item, f.module, &none, Mode::Show)?;
                        format!("let out: {RT}::List<_> = out.take(1000).collect(); t.output(&out);\n")
                    }
                    None => {
                        // `Self::Item` and the like need type resolution; let the compiler decide.
                        let assoc = src(&f.sig.output).contains("Self::");
                        if !assoc {
                            self.check(&t, f.module, &none, Mode::Show)?;
                        }
                        "t.output(&out);\n".into()
                    }
                }
            }
        };
        Ok(format!("{pre}{shown}t.call();\nlet out = {call};\n{out}{after}"))
    }
}

fn self_wrap(t: &Type, name: &str) -> Option<Wrap> {
    let Type::Path(p) = t else { return None };
    let is_self = |t: &Type| matches!(t, Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "Self" || s.ident == name));
    if is_self(t) {
        return Some(Wrap::Plain);
    }
    let first = last_args(&p.path).into_iter().next().filter(|t| is_self(t));
    match p.path.segments.last()?.ident.to_string().as_str() {
        "Option" => first.map(|_| Wrap::Opt),
        "Result" => first.map(|_| Wrap::Res),
        _ => None,
    }
}

pub fn literals(l: &Literals) -> String {
    // Keep the generated source small even for table-heavy functions.
    let ints = l.ints.iter().take(200);
    let strs = l.strs.iter().take(200);
    let seeds = l.seeds.iter().take(200);
    quote!(&[#(#ints),*], &[#(#strs),*], &[#(#seeds),*]).to_string()
}
