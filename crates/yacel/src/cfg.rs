//! Evaluates `#[cfg(..)]` for the machine and features a build would use.

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use std::collections::HashSet;
use std::path::Path;
use std::process::Command;
use syn::Attribute;

#[derive(Clone, Default)]
pub struct Cfg {
    /// `unix`, `target_os="linux"` and so on, as rustc lists them.
    on: HashSet<String>,
    pub features: HashSet<String>,
    /// Whether `cfg(test)` holds.
    pub test: bool,
}

/// Conditions rustc itself defines. Any other name comes from a build script or a flag.
const KNOWN: &[&str] = &["unix", "windows", "debug_assertions", "proc_macro", "doc", "doctest", "miri", "panic", "overflow_checks", "ub_checks"];

impl Cfg {
    /// Settings of this machine; `cwd` decides which toolchain is asked.
    pub fn host(cwd: &Path) -> Cfg {
        let out = Command::new("rustc").args(["--print", "cfg"]).current_dir(cwd).output();
        let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        Cfg { on: text.lines().map(str::to_string).collect(), features: HashSet::new(), test: true }
    }

    /// The condition inside `cfg(..)`. `None` if it cannot be known.
    pub fn eval(&self, condition: TokenStream) -> Option<bool> {
        let tt: Vec<TokenTree> = condition.into_iter().collect();
        let TokenTree::Ident(name) = tt.first()? else { return None };
        let name = name.to_string();
        match tt.get(1) {
            Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => {
                let parts: Vec<Option<bool>> = split(g.stream()).into_iter().map(|p| self.eval(p)).collect();
                match name.as_str() {
                    "not" => parts.first()?.map(|x| !x),
                    "all" => all(&parts),
                    // One that holds is enough; otherwise all must be known not to.
                    "any" => all(&parts.iter().map(|p| p.map(|x| !x)).collect::<Vec<_>>()).map(|x| !x),
                    _ => None,
                }
            }
            Some(TokenTree::Punct(p)) if p.as_char() == '=' => {
                let value = tt.get(2)?.to_string();
                if name == "feature" {
                    return Some(self.features.contains(value.trim_matches('"')));
                }
                let set = self.on.contains(&format!("{name}={value}"));
                // Flags may switch processor features on that rustc does not list here.
                if set || name == "target_feature" { set.then_some(true) } else { (name.starts_with("target_") || name == "panic").then_some(false) }
            }
            None => match name.as_str() {
                "test" => Some(self.test),
                "true" => Some(true),
                "false" => Some(false),
                n if self.on.contains(n) => Some(true),
                n => (KNOWN.contains(&n) && !self.on.is_empty()).then_some(false),
            },
            _ => None,
        }
    }

    /// All `cfg` attributes together.
    pub fn attrs(&self, attrs: &[Attribute]) -> Option<bool> {
        let one = |a: &Attribute| a.meta.require_list().ok().and_then(|l| self.eval(l.tokens.clone()));
        all(&attrs.iter().filter(|a| a.path().is_ident("cfg")).map(one).collect::<Vec<_>>())
    }

    /// The same machine when no tests are built.
    pub fn without_test(&self) -> Cfg {
        Cfg { test: false, ..self.clone() }
    }
}

fn all(parts: &[Option<bool>]) -> Option<bool> {
    match parts.contains(&Some(false)) {
        true => Some(false),
        false => (!parts.contains(&None)).then_some(true),
    }
}

fn split(ts: TokenStream) -> Vec<TokenStream> {
    let mut out = vec![TokenStream::new()];
    for t in ts {
        match (&t, out.last_mut()) {
            (TokenTree::Punct(p), _) if p.as_char() == ',' => out.push(TokenStream::new()),
            (_, Some(l)) => l.extend([t]),
            _ => {}
        }
    }
    out.retain(|p| !p.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions_are_true_false_or_unknown() {
        let c = Cfg {
            on: ["unix", "target_os=\"linux\"", "debug_assertions"].map(String::from).into(),
            features: ["std".to_string()].into(),
            test: true,
        };
        for (text, is) in [
            ("unix", Some(true)),
            ("windows", Some(false)),
            ("target_os = \"linux\"", Some(true)),
            ("target_family = \"wasm\"", Some(false)),
            ("target_feature = \"avx2\"", None),
            ("feature = \"std\"", Some(true)),
            ("feature = \"rayon\"", Some(false)),
            ("not(feature = \"std\")", Some(false)),
            ("has_i128", None),
            ("any(has_i128, unix)", Some(true)),
            ("any(has_i128, windows)", None),
            ("all(has_i128, windows)", Some(false)),
            ("all(unix, not(miri), test,)", Some(true)),
            ("all()", Some(true)),
            ("any()", Some(false)),
        ] {
            assert_eq!(c.eval(text.parse().unwrap()), is, "{text}");
        }
    }
}
