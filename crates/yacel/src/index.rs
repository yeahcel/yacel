//! Source index: every function, type and module of one crate target, with byte ranges
//! into the original text so later stages can splice instead of re-printing code.

use crate::cfg::Cfg;
use quote::ToTokens;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use syn::spanned::Spanned;
use syn::{Attribute, Fields, ImplItem, Item, TraitItem, Type, UseTree, Visibility};

pub struct File {
    /// Path relative to the repository root, `/`-separated.
    pub rel: String,
    pub text: String,
    line_starts: Vec<usize>,
}

impl File {
    fn new(rel: String, text: String) -> File {
        let line_starts = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
        File { rel, text, line_starts }
    }
    /// 1-based line and column (in characters) of a byte offset.
    pub fn pos(&self, at: usize) -> (usize, usize) {
        let line = self.line_starts.partition_point(|&s| s <= at) - 1;
        (line + 1, self.text[self.line_starts[line]..at].chars().count() + 1)
    }
}

pub struct Module {
    pub path: Vec<String>,
    pub file: usize,
    /// Where extra items may be inserted so that they belong to this module.
    pub insert_at: usize,
    pub uses: HashMap<String, Vec<String>>,
    pub globs: Vec<Vec<String>>,
    pub items: HashSet<String>,
    pub gated: bool,
}

/// What an `impl` block says about a type besides its functions: the trait and associated types.
pub struct ImplFact {
    pub ty: String,
    pub names: Vec<String>,
    pub module: usize,
    pub owner: Owner,
    /// Associated types.
    pub types: Vec<(String, Type)>,
}

pub struct Func {
    /// Path without the crate name, e.g. `pricing::Cart::total`.
    pub id: String,
    pub name: String,
    pub module: usize,
    pub self_ty: Option<String>,
    pub trait_: Option<String>,
    pub owner: Option<Owner>,
    pub sig: syn::Signature,
    pub block: Option<syn::Block>,
    pub is_pub: bool,
    /// `cfg` attributes of the function and its `impl`, to be repeated on generated code.
    pub cfg: String,
    /// May not be compiled at all: behind `cfg` itself or inside a module that is.
    pub gated: bool,
    /// Code examples in the documentation.
    pub examples: proc_macro2::TokenStream,
    /// Identifiers in the signature and body.
    pub mentions: HashSet<String>,
    pub is_test: bool,
    pub start: usize,
    pub sig_range: Range<usize>,
    pub end: usize,
    /// Signature and full text as tokens, without doc comments; used to detect real changes.
    pub sig_norm: String,
    pub norm: String,
}

/// The `impl` block a method belongs to.
#[derive(Clone)]
pub struct Owner {
    pub generics: syn::Generics,
    pub ty: Type,
    pub trait_path: Option<syn::Path>,
}

/// A constant, static or macro: no function text changes when it does, but behaviour may.
pub struct Value {
    pub id: String,
    /// Empty for a macro call that defines items this index cannot see.
    pub name: String,
    pub norm: String,
    /// Type and initial value, or the macro definition.
    pub body: String,
    pub module: usize,
    pub at: usize,
    /// `pub const LIMIT: u32`
    pub head: String,
}

pub enum Shape {
    Struct(Fields),
    Enum(Vec<syn::Variant>),
    Alias(Box<Type>),
    Other,
}

pub struct TypeDef {
    pub name: String,
    pub module: usize,
    pub shape: Shape,
    pub cfg: String,
    pub generics: syn::Generics,
    pub range: Range<usize>,
    pub is_pub: bool,
    pub norm: String,
    /// The definition without function bodies.
    pub head: String,
}

#[derive(Default)]
pub struct Krate {
    pub files: Vec<File>,
    pub modules: Vec<Module>,
    pub funcs: Vec<Func>,
    pub types: Vec<TypeDef>,
    pub values: Vec<Value>,
    pub impls: Vec<ImplFact>,
    /// Crates known to be free of side effects.
    pub pure: HashSet<String>,
    /// Neither this crate nor anything it uses can reach outside the process.
    pub contained: bool,
    /// Conditions to evaluate. Without it, all code is kept and conditional code counts as uncertain.
    pub cfg: Option<Cfg>,
    /// Place and text of items that are not compiled here.
    pub skipped: Vec<(String, String)>,
    /// File and place of the content of test modules: a braced body, or the `;` of `mod tests;`.
    pub test_mods: Vec<(usize, std::ops::Range<usize>)>,
    pub reach: std::cell::RefCell<HashMap<usize, Result<crate::effects::Reached, String>>>,
    pub deps: HashSet<String>,
    pub warnings: Vec<String>,
}

/// What a path in the source refers to, as far as syntax alone can tell.
#[derive(Debug, PartialEq)]
pub enum Res {
    Local(Vec<String>),
    Std(Vec<String>),
    Extern(String),
    Prelude,
    Unknown,
}

pub fn has_attr(attrs: &[Attribute], name: &str) -> bool {
    attrs.iter().any(|a| a.path().is_ident(name))
}

fn attrs_of(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => &[],
    }
}

fn is_test_only(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().segments.last().is_some_and(|s| s.ident == "test" || s.ident == "bench")
            || (a.path().is_ident("cfg")
                && a.to_token_stream().to_string().split(|c: char| !c.is_alphanumeric()).any(|w| w == "test"))
    })
}

fn tokens_without_docs(attrs: &[Attribute], rest: impl ToTokens) -> String {
    let mut s = String::new();
    for a in attrs.iter().filter(|a| !a.path().is_ident("doc")) {
        s.push_str(&a.to_token_stream().to_string());
        s.push(' ');
    }
    s + &rest.to_token_stream().to_string()
}

fn examples(attrs: &[Attribute]) -> proc_macro2::TokenStream {
    let mut out = proc_macro2::TokenStream::new();
    let mut inside = false;
    for a in attrs.iter().filter(|a| a.path().is_ident("doc")) {
        let syn::Meta::NameValue(syn::MetaNameValue { value: syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }), .. }) = &a.meta else { continue };
        for l in s.value().lines() {
            if l.trim_start().starts_with("```") {
                inside = !inside;
            } else if inside {
                // Line by line, so that one odd line does not lose the rest.
                out.extend(l.parse::<proc_macro2::TokenStream>().unwrap_or_default());
            }
        }
    }
    out
}

pub fn cfg_text(attrs: &[Attribute]) -> String {
    attrs.iter().filter(|a| a.path().is_ident("cfg")).map(|a| a.to_token_stream().to_string() + " ").collect()
}

/// All identifiers in a piece of code.
pub fn words(ts: proc_macro2::TokenStream) -> HashSet<String> {
    fn walk(ts: proc_macro2::TokenStream, out: &mut HashSet<String>) {
        for t in ts {
            match t {
                proc_macro2::TokenTree::Ident(i) => {
                    out.insert(i.to_string());
                }
                proc_macro2::TokenTree::Group(g) => walk(g.stream(), out),
                _ => {}
            }
        }
    }
    let mut out = HashSet::new();
    walk(ts, &mut out);
    out
}

fn idents(sig: &syn::Signature, body: &syn::Block) -> HashSet<String> {
    words(quote::quote!(#sig #body))
}

pub fn type_name(t: &Type) -> Option<String> {
    match t {
        Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        Type::Reference(r) => type_name(&r.elem),
        _ => None,
    }
}

const PRELUDE: &[&str] = &[
    "Option", "Some", "None", "Result", "Ok", "Err", "Vec", "String", "Box", "ToString", "ToOwned", "Into", "From",
    "TryFrom", "TryInto", "AsRef", "AsMut", "Default", "Iterator", "IntoIterator", "Extend", "DoubleEndedIterator",
    "ExactSizeIterator", "Clone", "Copy", "PartialEq", "Eq", "PartialOrd", "Ord", "Drop", "Fn", "FnMut", "FnOnce", "Send",
    "Sync", "Sized", "FromIterator", "drop", "bool", "char", "str", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16",
    "u32", "u64", "u128", "usize", "f32", "f64",
];

impl Krate {
    /// Loads a crate target from `root`, following `mod` declarations.
    pub fn load(root: &Path, entry: &str, deps: HashSet<String>, pure: HashSet<String>, cfg: Option<Cfg>) -> Result<Krate, String> {
        let mut k = Krate { deps, pure, cfg, ..Krate::default() };
        k.load_file(root, entry, vec![], true, false)?;
        Ok(k)
    }

    /// Whether code with these attributes may be left out of a build.
    fn unsure(&self, attrs: &[Attribute]) -> bool {
        has_attr(attrs, "cfg") && self.cfg.as_ref().is_none_or(|c| c.attrs(attrs).is_none())
    }

    fn is_test_only(&self, attrs: &[Attribute]) -> bool {
        let marked = attrs.iter().any(|a| a.path().segments.last().is_some_and(|s| s.ident == "test" || s.ident == "bench"));
        marked || match &self.cfg {
            Some(c) => c.attrs(attrs) != Some(false) && c.without_test().attrs(attrs) == Some(false),
            None => is_test_only(attrs),
        }
    }

    /// Notes and leaves out code that no build on this machine contains.
    fn skip(&mut self, module: usize, attrs: &[Attribute], item: &dyn ToTokens) -> bool {
        let off = self.cfg.as_ref().is_some_and(|c| c.attrs(attrs) == Some(false));
        if off {
            let text = item.to_token_stream();
            let file = &self.files[self.modules[module].file];
            let at = text.clone().into_iter().next().map_or(0, |t| t.span().byte_range().start);
            self.skipped.push((format!("{}:{}", file.rel, file.pos(at).0), text.to_string()));
        }
        off
    }

    fn load_file(&mut self, root: &Path, rel: &str, path: Vec<String>, is_dir_owner: bool, gated: bool) -> Result<(), String> {
        // Git may write the earlier version with other line endings. The compiler ignores them too.
        let text = std::fs::read_to_string(root.join(rel)).map_err(|e| format!("{rel}: {e}"))?.replace("\r\n", "\n");
        let text = text.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(text);
        let ast = syn::parse_file(&text).map_err(|e| {
            let p = e.span().start();
            format!("{rel}:{}:{}: {e}", p.line, p.column + 1)
        })?;
        let end = text.len();
        self.files.push(File::new(rel.to_string(), text));
        let file = self.files.len() - 1;
        let dir = match rel.rsplit_once('/') {
            Some((d, _)) => d.to_string(),
            None => String::new(),
        };
        // `src/a.rs` looks for its children in `src/a/`; `src/lib.rs` and `src/a/mod.rs` in their own directory.
        let child_dir = if is_dir_owner { dir } else { rel.trim_end_matches(".rs").to_string() };
        self.items(root, &ast.items, file, path, end, &child_dir, gated);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn items(&mut self, root: &Path, items: &[Item], file: usize, path: Vec<String>, insert_at: usize, dir: &str, gated: bool) {
        let module = self.modules.len();
        self.modules.push(Module {
            path: path.clone(),
            file,
            insert_at,
            uses: HashMap::new(),
            globs: vec![],
            items: HashSet::new(),
            gated,
        });
        self.fill(root, items, module, dir, gated);
    }

    /// Adds items to an existing module.
    fn fill(&mut self, root: &Path, items: &[Item], module: usize, dir: &str, gated: bool) {
        let (path, file) = (self.modules[module].path.clone(), self.modules[module].file);
        for item in items {
            if self.skip(module, attrs_of(item), item) {
                continue;
            }
            match item {
                Item::Use(u) => {
                    let m = &mut self.modules[module];
                    flatten_use(&u.tree, vec![], &mut m.uses, &mut m.globs);
                }
                Item::Fn(f) => {
                    self.modules[module].items.insert(f.sig.ident.to_string());
                    let sig = f.sig.span().byte_range();
                    self.funcs.push(Func {
                        id: join(&path, None, &f.sig.ident.to_string()),
                        name: f.sig.ident.to_string(),
                        module,
                        self_ty: None,
                        trait_: None,
                        owner: None,
                        is_pub: !matches!(f.vis, Visibility::Inherited),
                        cfg: cfg_text(&f.attrs),
                        gated: gated || self.unsure(&f.attrs),
                        examples: examples(&f.attrs),
                        mentions: idents(&f.sig, &f.block),
                        is_test: self.is_test_only(&f.attrs),
                        start: f.span().byte_range().start,
                        end: f.span().byte_range().end,
                        sig_range: vis_start(&f.vis, sig.start)..sig.end,
                        sig_norm: f.sig.to_token_stream().to_string(),
                        norm: {
                            let (s, b) = (&f.sig, &f.block);
                            tokens_without_docs(&f.attrs, quote::quote!(#s #b))
                        },
                        sig: f.sig.clone(),
                        block: Some((*f.block).clone()),
                    });
                }
                Item::Impl(i) if !self.is_test_only(&i.attrs) => {
                    let unsure = self.unsure(&i.attrs);
                    let ty = type_name(&i.self_ty).unwrap_or_else(|| "?".into());
                    let owner = Owner {
                        generics: i.generics.clone(),
                        ty: (*i.self_ty).clone(),
                        trait_path: i.trait_.as_ref().map(|t| t.1.clone()),
                    };
                    let mut names: Vec<String> = owner.trait_path.iter().flat_map(|p| p.segments.last()).map(|s| s.ident.to_string()).collect();
                    let mut types = vec![];
                    for it in &i.items {
                        match it {
                            ImplItem::Fn(f) => self.method(module, &path, &ty, Some(&owner), (&cfg_text(&i.attrs), unsure), f),
                            ImplItem::Type(t) => {
                                names.extend(words(t.ty.to_token_stream()));
                                types.push((t.ident.to_string(), t.ty.clone()));
                            }
                            ImplItem::Const(c) => names.extend(words(c.expr.to_token_stream())),
                            _ => {}
                        }
                    }
                    self.impls.push(ImplFact { ty, names, module, owner, types });
                }
                Item::Trait(t) => {
                    let name = t.ident.to_string();
                    self.modules[module].items.insert(name.clone());
                    for it in &t.items {
                        let TraitItem::Fn(f) = it else { continue };
                        let Some(body) = &f.default else { continue };
                        let m = syn::ImplItemFn {
                            attrs: f.attrs.clone(),
                            vis: Visibility::Inherited,
                            defaultness: None,
                            sig: f.sig.clone(),
                            block: body.clone(),
                        };
                        self.method(module, &path, &name, None, (&cfg_text(&t.attrs), self.unsure(&t.attrs)), &m);
                    }
                    self.typedef(module, name, Shape::Other, &t.generics, item, &t.vis, &t.attrs);
                }
                Item::Struct(s) => {
                    let shape = Shape::Struct(s.fields.clone());
                    self.typedef(module, s.ident.to_string(), shape, &s.generics, item, &s.vis, &s.attrs);
                }
                Item::Enum(e) => {
                    let shape = Shape::Enum(e.variants.iter().cloned().collect());
                    self.typedef(module, e.ident.to_string(), shape, &e.generics, item, &e.vis, &e.attrs);
                }
                Item::Type(t) => {
                    let shape = Shape::Alias(t.ty.clone());
                    self.typedef(module, t.ident.to_string(), shape, &t.generics, item, &t.vis, &t.attrs);
                }
                Item::Union(u) => {
                    self.typedef(module, u.ident.to_string(), Shape::Other, &u.generics, item, &u.vis, &u.attrs)
                }
                Item::Const(c) => {
                    self.value(module, &c.ident, &c.attrs, &c.vis, &c.ty, item);
                }
                Item::Static(s) => {
                    self.value(module, &s.ident, &s.attrs, &s.vis, &s.ty, item);
                }
                Item::Macro(m) if m.ident.is_some() => {
                    let name = m.ident.as_ref().map(|i| i.to_string()).unwrap_or_default();
                    let norm = m.mac.tokens.to_string();
                    let at = m.span().byte_range().start;
                    let head = format!("macro {name}!");
                    self.values.push(Value { id: join(&path, None, &name), name, body: norm.clone(), norm, module, at, head });
                }
                Item::Macro(m) => {
                    let name = m.mac.path.to_token_stream().to_string();
                    // `cfg_rt! { mod task; }`: ordinary items behind a condition.
                    if name.starts_with("cfg_") {
                        if let Ok(f) = syn::parse2::<syn::File>(m.mac.tokens.clone()) {
                            self.fill(root, &f.items, module, dir, true);
                            continue;
                        }
                    }
                    if name.ends_with("cfg_if") {
                        if let Some(f) = self.choose(module, m.mac.tokens.clone()) {
                            self.fill(root, &f.items, module, dir, gated);
                            continue;
                        }
                    }
                    let at = m.span().byte_range().start;
                    let nth = self.values.iter().filter(|v| v.module == module && v.name.is_empty()).count();
                    self.values.push(Value {
                        id: join(&path, None, &format!("{name}!#{nth}")),
                        name: String::new(),
                        norm: m.mac.tokens.to_string(),
                        body: String::new(),
                        module,
                        at,
                        head: format!("{name}! {{..}}"),
                    });
                }
                Item::Mod(m) => {
                    let name = m.ident.to_string();
                    self.modules[module].items.insert(name.clone());
                    if self.is_test_only(&m.attrs) {
                        let body = m.content.as_ref().map(|c| c.0.span.open().byte_range().end..c.0.span.close().byte_range().start);
                        let place = body.or(m.semi.map(|s| s.spans[0].byte_range()));
                        self.test_mods.extend(place.map(|p| (self.modules[module].file, p)));
                        continue;
                    }
                    let mut sub = path.clone();
                    sub.push(name.clone());
                    let file_name = name.trim_start_matches("r#");
                    if let Some((brace, items)) = &m.content {
                        let close = brace.span.close().byte_range().start;
                        self.items(root, items, file, sub, close, &join_path(dir, file_name), gated || self.unsure(&m.attrs));
                        continue;
                    }
                    let custom = m.attrs.iter().find(|a| a.path().is_ident("path")).and_then(|a| match &a.meta {
                        syn::Meta::NameValue(nv) => match &nv.value {
                            syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }) => Some(s.value()),
                            _ => None,
                        },
                        _ => None,
                    });
                    let flat = join_path(dir, &format!("{file_name}.rs"));
                    let nested = join_path(dir, &format!("{file_name}/mod.rs"));
                    let (rel, owner) = match custom {
                        Some(p) => (join_path(self.files[file].rel.rsplit_once('/').map_or("", |x| x.0), &p), true),
                        None if root.join(&flat).is_file() => (flat, false),
                        None => (nested, true),
                    };
                    // A module behind `cfg` may legitimately be missing on this platform.
                    if let Err(e) = self.load_file(root, &rel, sub, owner, gated || self.unsure(&m.attrs)) {
                        if !self.unsure(&m.attrs) {
                            self.warnings.push(e);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// The branch of `cfg_if! { if #[cfg(..)] {..} else {..} }` that applies here.
    fn choose(&mut self, module: usize, ts: proc_macro2::TokenStream) -> Option<syn::File> {
        use proc_macro2::{Delimiter, TokenTree::*};
        let cfg = self.cfg.clone()?;
        let (mut on, mut taken) = (Some(true), None);
        for t in ts {
            match t {
                Group(g) if g.delimiter() == Delimiter::Bracket => {
                    let mut inner = g.stream().into_iter();
                    let (Some(Ident(name)), Some(Group(c))) = (inner.next(), inner.next()) else { return None };
                    on = if name == "cfg" { cfg.eval(c.stream()) } else { None };
                }
                Group(g) => {
                    if on? && taken.is_none() {
                        taken = Some(syn::parse2::<syn::File>(g.stream()).ok()?);
                    } else {
                        let file = &self.files[self.modules[module].file];
                        self.skipped.push((format!("{}:{}", file.rel, file.pos(g.span().byte_range().start).0), g.stream().to_string()));
                    }
                    on = Some(true);
                }
                _ => {}
            }
        }
        Some(taken.unwrap_or(syn::File { shebang: None, attrs: vec![], items: vec![] }))
    }

    #[allow(clippy::too_many_arguments)]
    fn method(
        &mut self,
        module: usize,
        path: &[String],
        ty: &str,
        owner: Option<&Owner>,
        (impl_cfg, unsure): (&str, bool),
        f: &syn::ImplItemFn,
    ) {
        if self.skip(module, &f.attrs, f) {
            return;
        }
        let name = f.sig.ident.to_string();
        let trait_seg = owner.and_then(|o| o.trait_path.as_ref()?.segments.last());
        let id_owner = match trait_seg {
            Some(t) => format!("{ty}::{}", t.to_token_stream().to_string().replace(' ', "")),
            None => ty.to_string(),
        };
        let sig = f.sig.span().byte_range();
        let range = f.span().byte_range();
        self.funcs.push(Func {
            id: join(path, Some(&id_owner), &name),
            name,
            module,
            self_ty: Some(ty.to_string()),
            trait_: trait_seg.map(|t| t.ident.to_string()),
            owner: owner.cloned(),
            is_pub: !matches!(f.vis, Visibility::Inherited),
            cfg: format!("{impl_cfg}{}", cfg_text(&f.attrs)),
            gated: self.modules[module].gated || unsure || self.unsure(&f.attrs),
            mentions: idents(&f.sig, &f.block),
            examples: examples(&f.attrs),
            is_test: self.is_test_only(&f.attrs),
            start: range.start,
            end: range.end,
            sig_range: vis_start(&f.vis, sig.start)..sig.end,
            sig_norm: f.sig.to_token_stream().to_string(),
            norm: {
                let (s, b) = (&f.sig, &f.block);
                tokens_without_docs(&f.attrs, quote::quote!(#s #b))
            },
            sig: f.sig.clone(),
            block: Some(f.block.clone()),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn typedef(
        &mut self,
        module: usize,
        name: String,
        shape: Shape,
        generics: &syn::Generics,
        item: &Item,
        vis: &Visibility,
        attrs: &[Attribute],
    ) {
        self.modules[module].items.insert(name.clone());
        let range = item.span().byte_range();
        // Skip leading attributes and doc comments when quoting the definition.
        let after_attrs = attrs.last().map_or(range.start, |a| a.span().byte_range().end);
        let text = &self.files[self.modules[module].file].text;
        let start = after_attrs + text[after_attrs..].len() - text[after_attrs..].trim_start().len();
        let head = match item {
            Item::Trait(t) => {
                let part = |i: &TraitItem| match i {
                    TraitItem::Fn(f) => text[f.sig.span().byte_range()].to_string() + if f.default.is_some() { " {..}" } else { ";" },
                    other => text[other.span().byte_range()].to_string(),
                };
                let open = t.brace_token.span.open().byte_range().end;
                format!("{} {} }}", &text[start..open], t.items.iter().map(part).collect::<Vec<_>>().join(" "))
            }
            _ => text[start..range.end].to_string(),
        };
        let norm = match item {
            Item::Struct(s) => s.fields.to_token_stream().to_string(),
            Item::Enum(e) => e.variants.to_token_stream().to_string(),
            Item::Type(t) => t.ty.to_token_stream().to_string(),
            other => other.to_token_stream().to_string(),
        };
        self.types.push(TypeDef {
            name,
            module,
            shape,
            cfg: cfg_text(attrs),
            generics: generics.clone(),
            range: start..range.end,
            is_pub: !matches!(vis, Visibility::Inherited),
            norm,
            head,
        });
    }

    fn value(&mut self, module: usize, name: &syn::Ident, attrs: &[Attribute], vis: &Visibility, ty: &Type, item: &Item) {
        let m = &mut self.modules[module];
        m.items.insert(name.to_string());
        let id = join(&m.path, None, &name.to_string());
        let text = &self.files[m.file].text;
        let word = if matches!(item, Item::Static(_)) { "static" } else { "const" };
        let vis = if matches!(vis, Visibility::Inherited) { String::new() } else { format!("{} ", &text[vis.span().byte_range()]) };
        let head = format!("{vis}{word} {name}: {}", &text[ty.span().byte_range()]);
        let at = name.span().byte_range().start;
        let body = match item {
            Item::Const(c) => format!("{} {}", c.ty.to_token_stream(), c.expr.to_token_stream()),
            Item::Static(c) => format!("{} {}", c.ty.to_token_stream(), c.expr.to_token_stream()),
            _ => String::new(),
        };
        let mut item = item.clone();
        if let Item::Const(syn::ItemConst { attrs, .. }) | Item::Static(syn::ItemStatic { attrs, .. }) = &mut item {
            attrs.clear();
        }
        self.values.push(Value { id, name: name.to_string(), norm: tokens_without_docs(attrs, item), body, module, at, head });
    }

    pub fn file_of(&self, f: &Func) -> &File {
        &self.files[self.modules[f.module].file]
    }

    /// `src/lib.rs:12`
    pub fn at(&self, f: &Func) -> String {
        let file = self.file_of(f);
        format!("{}:{}", file.rel, file.pos(f.sig_range.start).0)
    }

    fn module_named(&self, path: &[String]) -> Option<usize> {
        self.modules.iter().position(|m| m.path == path)
    }

    pub fn resolve(&self, module: usize, segs: &[String]) -> Res {
        self.resolve_depth(module, segs, 0)
    }

    fn resolve_depth(&self, module: usize, segs: &[String], depth: usize) -> Res {
        let m = &self.modules[module];
        let Some(first) = segs.first() else { return Res::Unknown };
        let local = |base: &[String], rest: &[String]| Res::Local(base.iter().chain(rest).cloned().collect());
        match first.as_str() {
            "crate" => return local(&[], &segs[1..]),
            "self" => return local(&m.path, &segs[1..]),
            "Self" => return local(&m.path, segs),
            "super" => {
                let up = segs.iter().take_while(|s| *s == "super").count();
                return local(&m.path[..m.path.len().saturating_sub(up)], &segs[up..]);
            }
            "std" | "core" | "alloc" => return Res::Std(segs[1..].to_vec()),
            _ => {}
        }
        if depth > 6 {
            return Res::Unknown;
        }
        if let Some(full) = m.uses.get(first) {
            let mut path = full.clone();
            path.extend_from_slice(&segs[1..]);
            if path.first() != Some(first) || path.len() > segs.len() {
                return self.resolve_depth(module, &path, depth + 1);
            }
        }
        if m.items.contains(first) {
            return local(&m.path, segs);
        }
        for glob in &m.globs {
            match self.resolve_depth(module, glob, depth + 1) {
                Res::Local(p) => {
                    let Some(g) = self.module_named(&p) else { continue };
                    if g != module && (self.modules[g].items.contains(first) || self.modules[g].uses.contains_key(first)) {
                        return self.resolve_depth(g, segs, depth + 1);
                    }
                    // `use Enum::*`
                    if self.types.iter().any(|t| Some(&t.name) == p.last() && has_variant(t, first)) {
                        return local(&p, segs);
                    }
                }
                Res::Std(mut p) if p != ["prelude", "v1"] && first.starts_with(char::is_uppercase) => {
                    p.extend_from_slice(segs);
                    if !PRELUDE.contains(&first.as_str()) {
                        return Res::Std(p);
                    }
                }
                _ => {}
            }
        }
        if self.deps.contains(first) {
            return Res::Extern(first.clone());
        }
        // Before the 2018 edition, imports start at the crate root.
        if module != 0 && segs.len() > 1 && self.modules[0].items.contains(first) {
            return local(&[], segs);
        }
        if PRELUDE.contains(&first.as_str()) {
            return Res::Prelude;
        }
        Res::Unknown
    }

    /// Finds the local type a resolved path points at; re-exports fall back to a unique name.
    pub fn find_type(&self, path: &[String]) -> Option<usize> {
        let (name, module) = path.split_last()?;
        let named: Vec<usize> = (0..self.types.len()).filter(|&i| self.types[i].name == *name).collect();
        named
            .iter()
            .copied()
            .find(|&i| self.modules[self.types[i].module].path == module)
            .or(if named.len() == 1 { Some(named[0]) } else { None })
    }

    /// Functions matching `total`, `Cart::total` or `pricing::Cart::total`.
    pub fn find_funcs(&self, query: &str) -> Vec<usize> {
        let suffix = format!("::{query}");
        (0..self.funcs.len()).filter(|&i| self.funcs[i].id == query || self.funcs[i].id.ends_with(&suffix)).collect()
    }

    pub fn duplicate_ids(&self) -> BTreeSet<String> {
        let mut seen = HashSet::new();
        self.funcs.iter().filter(|f| !seen.insert(f.id.clone())).map(|f| f.id.clone()).collect()
    }
}

fn has_variant(t: &TypeDef, name: &str) -> bool {
    matches!(&t.shape, Shape::Enum(v) if v.iter().any(|v| v.ident == name))
}

fn vis_start(vis: &Visibility, sig: usize) -> usize {
    match vis {
        Visibility::Inherited => sig,
        v => v.span().byte_range().start,
    }
}

fn join(path: &[String], owner: Option<&str>, name: &str) -> String {
    path.iter().map(String::as_str).chain(owner).chain([name]).collect::<Vec<_>>().join("::")
}

fn join_path(dir: &str, name: &str) -> String {
    let mut parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for p in name.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

pub fn flatten_use(t: &UseTree, mut at: Vec<String>, uses: &mut HashMap<String, Vec<String>>, globs: &mut Vec<Vec<String>>) {
    match t {
        UseTree::Path(p) => {
            at.push(p.ident.to_string());
            flatten_use(&p.tree, at, uses, globs);
        }
        UseTree::Name(n) => {
            let name = n.ident.to_string();
            if name == "self" {
                if let Some(last) = at.last().cloned() {
                    uses.insert(last, at);
                }
            } else {
                at.push(name.clone());
                uses.insert(name, at);
            }
        }
        UseTree::Rename(r) => {
            if r.ident != "self" {
                at.push(r.ident.to_string());
            }
            uses.insert(r.rename.to_string(), at);
        }
        UseTree::Glob(_) => globs.push(at),
        UseTree::Group(g) => g.items.iter().for_each(|t| flatten_use(t, at.clone(), uses, globs)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn krate(files: &[(&str, &str)]) -> Krate {
        let dir = crate::project::scratch_dir("index");
        for (name, text) in files {
            let p = dir.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let k = Krate::load(&dir, "src/lib.rs", ["serde".to_string()].into(), HashSet::new(), None).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        k
    }

    #[test]
    fn follows_modules_and_names_methods() {
        let k = krate(&[
            ("src/lib.rs", "mod a; pub mod b { pub fn f() {} } #[cfg(test)] mod tests { fn t() {} }"),
            ("src/a.rs", "mod c; struct S; impl S { fn m(&self) {} } impl Clone for S { fn clone(&self) -> S { S } }"),
            ("src/a/c.rs", "fn deep() {}"),
        ]);
        let ids: Vec<&str> = k.funcs.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["a::c::deep", "a::S::m", "a::S::Clone::clone", "b::f"]);
        assert!(k.warnings.is_empty());
    }

    #[test]
    fn sees_through_condition_macros() {
        let k = krate(&[("src/lib.rs", "cfg_rt! { mod a; pub fn f() {} }"), ("src/a.rs", "fn g() {}")]);
        let found: Vec<(&str, bool)> = k.funcs.iter().map(|f| (f.id.as_str(), f.gated)).collect();
        assert_eq!(found, [("a::g", true), ("f", true)]);
    }

    #[test]
    fn code_for_other_machines_is_set_aside() {
        let dir = crate::project::scratch_dir("index-cfg");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let src = "#[cfg(windows)] fn a() {} #[cfg(any(windows, unix))] fn b() {} #[cfg(custom)] fn c() {} #[cfg(not(test))] fn d() {} #[cfg(test)] fn e() {}
            cfg_if! { if #[cfg(windows)] { mod missing; } else { fn g() {} } } struct S; impl S { #[cfg(windows)] fn h() {} fn i() {} } #[cfg(any(test, unix, windows))] fn j() {}";
        std::fs::write(dir.join("src/lib.rs"), src).unwrap();
        let k = Krate::load(&dir, "src/lib.rs", HashSet::new(), HashSet::new(), Some(Cfg::host(&dir)));
        std::fs::remove_dir_all(&dir).unwrap();
        let k = k.unwrap();
        let found: Vec<(&str, bool, bool)> = k.funcs.iter().map(|f| (f.id.as_str(), f.gated, f.is_test)).collect();
        let mut want = vec![("b", false, false), ("c", true, false), ("e", false, true), ("g", false, false), ("S::i", false, false), ("j", false, false)];
        if cfg!(windows) {
            want = vec![("a", false, false), ("b", false, false), ("c", true, false), ("e", false, true), ("S::h", false, false), ("S::i", false, false), ("j", false, false)];
        }
        assert_eq!(found, want);
        assert_eq!(k.skipped.len(), if cfg!(windows) { 2 } else { 4 });
    }

    #[test]
    fn positions_survive_non_ascii_text() {
        let k = krate(&[("src/lib.rs", "// çğış\nconst S: &str = \"ığ\"; fn işlem() {}\n")]);
        let f = &k.funcs[0];
        assert_eq!(&k.files[0].text[f.sig_range.clone()], "fn işlem()");
        assert_eq!(k.files[0].pos(f.sig_range.start), (2, 23));
    }

    #[test]
    fn comments_and_formatting_are_not_changes() {
        let a = krate(&[("src/lib.rs", "/// Doc.\nfn f(x: i32) -> i32 { x + 1 }")]);
        let b = krate(&[("src/lib.rs", "fn f(x: i32) -> i32 {\n    // why\n    x + 1\n}")]);
        assert_eq!(a.funcs[0].norm, b.funcs[0].norm);
    }

    #[test]
    fn resolves_imports() {
        let k = krate(&[(
            "src/lib.rs",
            "use std::{fs, collections::HashMap as M}; use serde::Serialize; mod a { use super::*; pub struct P; } use a::P;",
        )]);
        let r = |m: usize, p: &str| k.resolve(m, &p.split("::").map(str::to_string).collect::<Vec<_>>());
        let s = |p: &[&str]| p.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(r(0, "fs::read"), Res::Std(s(&["fs", "read"])));
        assert_eq!(r(0, "M"), Res::Std(s(&["collections", "HashMap"])));
        assert_eq!(r(1, "fs::read"), Res::Std(s(&["fs", "read"])));
        assert_eq!(r(0, "P"), Res::Local(s(&["a", "P"])));
        assert_eq!(r(0, "Serialize"), Res::Extern("serde".into()));
        assert_eq!(r(0, "Vec::new"), Res::Prelude);
        assert_eq!(r(0, "mystery::go"), Res::Unknown);
    }
}
