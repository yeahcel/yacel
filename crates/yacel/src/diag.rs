//! Compiler diagnostics in a compact form: every location and fix is kept, repetition is dropped.

use crate::project::{join, json_lines, slashes};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Span {
    pub file: String,
    pub line: u64,
    pub col: u64,
    pub start: usize,
    pub end: usize,
    pub label: Option<String>,
    pub primary: bool,
}

#[derive(Clone, Debug)]
pub struct Fix {
    pub at: Span,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Diag {
    pub level: String,
    pub code: String,
    pub message: String,
    pub spans: Vec<Span>,
    pub notes: Vec<String>,
    /// Message, whether rustc guarantees it, and the edits that belong together.
    pub fixes: Vec<(String, bool, Vec<Fix>)>,
}

fn span(v: &Value, ws: &str) -> Span {
    // Errors inside macro expansions point at the place the user wrote.
    if let Some(e) = v["expansion"]["span"].as_object().filter(|_| !is_local(&v["file_name"])) {
        let mut s = span(&Value::Object(e.clone()), ws);
        s.label = v["label"].as_str().map(str::to_string);
        s.primary = v["is_primary"] == true;
        return s;
    }
    let file = slashes(Path::new(v["file_name"].as_str().unwrap_or_default()));
    let n = |k: &str| v[k].as_u64().unwrap_or(0);
    Span {
        file: if Path::new(&file).is_absolute() { file } else { join(ws, &file) },
        line: n("line_start"),
        col: n("column_start"),
        start: n("byte_start") as usize,
        end: n("byte_end") as usize,
        label: v["label"].as_str().map(str::to_string),
        primary: v["is_primary"] == true,
    }
}

fn is_local(file: &Value) -> bool {
    file.as_str().is_some_and(|f| !Path::new(f).is_absolute() && !f.starts_with('<'))
}

pub const NIGHTLY: &str = "NOT CHECKED, needs a nightly compiler";

/// Parses `cargo --message-format=json` output, dropping repeats from other targets.
pub fn parse(stdout: &[u8], ws: &str) -> Vec<Diag> {
    let (mut out, mut seen): (Vec<Diag>, _) = (vec![], HashSet::new());
    let all: Vec<Value> = json_lines(stdout).filter(|m| m["reason"] == "compiler-message").collect();
    // A benchmark that needs a nightly compiler says nothing about the edit.
    let path = |m: &Value| m["target"]["src_path"].as_str().unwrap_or_default().to_string();
    let side = |m: &Value| ["bench", "example", "test"].iter().any(|k| m["target"]["kind"][0] == *k);
    let nightly: BTreeMap<String, String> = all.iter().filter(|m| side(m) && m["message"]["code"]["code"] == "E0554")
        .map(|m| (path(m), span(&m["message"]["spans"][0], ws).file)).collect();
    for file in nightly.values() {
        out.push(Diag { level: "warning".into(), message: format!("{NIGHTLY}: {file}"), ..Diag::plain(String::new()) });
    }
    for m in all.iter().filter(|m| !nightly.contains_key(&path(m))) {
        let m = &m["message"];
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let mut d = Diag {
            level: m["level"].as_str().unwrap_or_default().into(),
            code: m["code"]["code"].as_str().unwrap_or_default().into(),
            message: m["message"].as_str().unwrap_or_default().into(),
            spans: list(&m["spans"]).iter().map(|s| span(s, ws)).collect(),
            notes: vec![],
            fixes: vec![],
        };
        if d.spans.is_empty() && (d.message.starts_with("aborting due") || d.message.contains("warnings emitted") || d.message.contains("warning emitted") || d.message.starts_with("Some errors") || d.message.starts_with("For more information")) {
            continue;
        }
        d.spans.sort_by_key(|s| !s.primary);
        for c in list(&m["children"]) {
            let text = c["message"].as_str().unwrap_or_default().to_string();
            let edits: Vec<&Value> = c["spans"].as_array().into_iter().flatten().filter(|s| s["suggested_replacement"].is_string()).collect();
            if edits.is_empty() {
                if !text.starts_with('`') || !text.contains("on by default") {
                    d.notes.push(text);
                }
                continue;
            }
            // Cloning always compiles, which is not the same as being what was meant.
            let sure = !text.contains("clon") && edits.iter().all(|s| s["suggestion_applicability"] == "MachineApplicable" && is_local(&s["file_name"]));
            let edits = edits.into_iter().map(|s| Fix { at: span(s, ws), text: s["suggested_replacement"].as_str().unwrap_or_default().into() });
            d.fixes.push((text, sure, edits.collect()));
        }
        if seen.insert(d.render()) {
            out.push(d);
        }
    }
    out
}

impl Diag {
    pub fn plain(message: String) -> Diag {
        Diag { level: "error".into(), code: String::new(), message, spans: vec![], notes: vec![], fixes: vec![] }
    }
    pub fn is_error(&self) -> bool {
        self.level.starts_with("error")
    }
    pub fn render(&self) -> String {
        let head = if self.code.is_empty() { &self.level } else { &self.code };
        let mut s = head.clone();
        let file = self.spans.first().map(|p| p.file.as_str()).unwrap_or_default();
        if let Some(p) = self.spans.first() {
            s += &format!(" {}:{}:{}", p.file, p.line, p.col);
        }
        s += &format!(" {}", self.message.replace('\n', " "));
        if let Some(l) = self.spans.first().and_then(|p| p.label.as_ref()).filter(|l| **l != self.message) {
            s += &format!(" | {}", l.replace('\n', " "));
        }
        for p in self.spans.iter().skip(1).filter(|p| p.label.is_some()) {
            let at = if p.file == file { String::new() } else { format!("{}:", p.file) };
            s += &format!("\n  {at}{}:{} {}", p.line, p.col, p.label.as_deref().unwrap_or_default().replace('\n', " "));
        }
        for n in &self.notes {
            s += &format!("\n  note {}", n.replace('\n', "\n    "));
        }
        for (text, sure, edits) in &self.fixes {
            let edits: Vec<String> = edits.iter().map(|f| {
                let at = if f.at.file == file { String::new() } else { format!("{}:", f.at.file) };
                let op = if f.at.start == f.at.end { "insert" } else if f.text.is_empty() { return format!("{at}{}:{} delete {} bytes", f.at.line, f.at.col, f.at.end - f.at.start) } else { "write" };
                format!("{at}{}:{} {op} {:?}", f.at.line, f.at.col, f.text)
            }).collect();
            s += &format!("\n  {} {text}: {}", if *sure { "fix" } else { "maybe" }, edits.join(", "));
        }
        s
    }
}

/// Applies the fixes rustc guarantees. Returns how many errors were fixed. Warnings are left alone:
/// renaming an unused variable to `_x`, for example, would hide a forgotten use.
pub fn apply(root: &Path, diags: &[Diag]) -> Result<usize, String> {
    let mut edits: BTreeMap<&str, Vec<&Fix>> = BTreeMap::new();
    let mut fixed = 0;
    for d in diags.iter().filter(|d| d.is_error()) {
        // Two guaranteed fixes for one error are alternatives, not a pair.
        let sure: Vec<_> = d.fixes.iter().filter(|f| f.1).collect();
        let [(_, _, group)] = sure[..] else { continue };
        let free = |f: &Fix| edits.get(f.at.file.as_str()).is_none_or(|v| v.iter().all(|e| f.at.end < e.at.start || e.at.end < f.at.start));
        if group.iter().all(free) {
            group.iter().for_each(|f| edits.entry(&f.at.file).or_default().push(f));
            fixed += 1;
        }
    }
    for (file, mut list) in edits {
        let path = root.join(file);
        let mut text = std::fs::read(&path).map_err(|e| format!("{file}: {e}"))?;
        list.sort_by_key(|f| std::cmp::Reverse(f.at.start));
        for f in list {
            if f.at.end > text.len() {
                return Err(format!("{file} changed while it was being checked"));
            }
            text.splice(f.at.start..f.at.end, f.text.bytes());
        }
        std::fs::write(&path, text).map_err(|e| format!("{file}: {e}"))?;
    }
    Ok(fixed)
}
