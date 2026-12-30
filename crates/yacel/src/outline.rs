//! Signatures and types of a crate without bodies.

use crate::copy::Source;
use std::collections::BTreeMap;

fn flat(s: &str) -> String {
    let lines = s.lines().map(|l| match l.trim_start() {
        l if l.starts_with("//") || l.starts_with("#[") => "",
        l => l.split(" // ").next().unwrap_or_default(),
    });
    let s = lines.collect::<Vec<_>>().join(" ");
    s.split_whitespace().collect::<Vec<_>>().join(" ").replace(", }", " }").replace(",}", "}").replace("( ", "(").replace(", )", ")")
}

/// One text per file.
pub fn render(src: &[Source], filter: Option<&str>, public: bool) -> Vec<(String, String)> {
    let mut all = vec![];
    for s in src {
        let k = &s.krate;
        for (n, file) in k.files.iter().enumerate() {
            let whole = filter.is_none_or(|f| file.rel.contains(f.trim_start_matches("./")));
            let wanted = |id: &str| whole || filter.is_some_and(|f| id == f || id.ends_with(&format!("::{f}")) || id.contains(&format!("{f}::")));
            // Sorted by position; methods are grouped below a line naming their type.
            let mut rows: BTreeMap<usize, (Option<String>, String)> = BTreeMap::new();
            let mut traits: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            let id = |module: usize, name: &str| k.modules[module].path.iter().map(String::as_str).chain([name]).collect::<Vec<_>>().join("::");
            for v in k.values.iter().filter(|v| k.modules[v.module].file == n && wanted(&id(v.module, &v.name))) {
                if !public || v.head.starts_with("pub") {
                    rows.insert(v.at, (None, flat(&v.head)));
                }
            }
            for t in k.types.iter().filter(|t| k.modules[t.module].file == n && wanted(&id(t.module, &t.name))) {
                if !public || t.is_pub {
                    rows.insert(t.range.start, (None, flat(&t.head)));
                }
            }
            for f in k.funcs.iter().filter(|f| k.modules[f.module].file == n && !f.is_test && wanted(&f.id)) {
                match (&f.self_ty, &f.trait_, &f.owner) {
                    (Some(ty), Some(t), _) => {
                        let l = traits.entry(ty).or_default();
                        if !l.contains(&t.as_str()) {
                            l.push(t);
                        }
                    }
                    (Some(_), None, None) => {} // default trait method, shown in the trait
                    (ty, _, _) if !public || f.is_pub => {
                        rows.insert(f.sig_range.start, (ty.clone(), flat(&file.text[f.sig_range.clone()])));
                    }
                    _ => {}
                }
            }
            if rows.is_empty() && traits.is_empty() {
                continue;
            }
            let mut out = format!("{}\n", file.rel);
            let mut group: Option<String> = None;
            for (at, (ty, text)) in rows {
                if ty != group {
                    if let Some(t) = &ty {
                        out += &format!(" impl {t}\n");
                    }
                    group = ty.clone();
                }
                out += &format!("{}{} {text}\n", if ty.is_some() { "  " } else { " " }, file.pos(at).0);
            }
            for (ty, l) in traits {
                out += &format!(" {ty}: {}\n", l.join(" + "));
            }
            all.push((file.rel.clone(), out));
        }
    }
    all
}

/// What to ask for instead when the whole outline is too long.
pub fn contents(files: &[(String, String)]) -> String {
    let mut rows: BTreeMap<&str, usize> = BTreeMap::new();
    for (name, text) in files {
        let folder = name.rsplit_once('/').map_or("", |(d, _)| d);
        // Folders are enough when even the list of files is long.
        *rows.entry(if files.len() > 200 { folder } else { name }).or_default() += text.lines().count() - 1;
    }
    let rows: Vec<String> = rows.iter().map(|(name, n)| format!(" {name}  {n} lines\n")).collect();
    format!("too long to show at once; ask for one of these\n{}", rows.concat())
}
