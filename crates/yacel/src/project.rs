//! Repository, cargo metadata, private build copies, and process execution.

use crate::diag::{self, Diag};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub struct Repo {
    pub root: PathBuf,
    /// Cargo workspace root relative to `root`, `/`-separated, empty when equal.
    pub ws: String,
    /// Private cache directory below cargo's target directory.
    pub work: PathBuf,
    /// Where cargo keeps the intermediate results of the project's own builds.
    build: PathBuf,
    pub git: bool,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    Lib,
    Bin(String),
}

#[derive(Clone)]
pub struct Target {
    pub kind: Kind,
    pub entry: String,
}

#[derive(Clone)]
pub struct Package {
    pub name: String,
    /// Cargo's own id, because a dependency may have the same name.
    pub spec: String,
    /// The workspace settings make cargo choose other packages in this package's folder.
    pub not_default: bool,
    pub dir: String,
    pub targets: Vec<Target>,
    pub deps: HashSet<String>,
}

pub struct TestExe {
    pub path: PathBuf,
    /// `None` for integration tests.
    pub kind: Option<Kind>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Exit {
    Ok,
    Failed,
    TimedOut,
}

pub fn slashes(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// Canonical path without the `\\?\` prefix that many Windows tools reject.
pub fn canon(p: &Path) -> PathBuf {
    let c = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    match c.to_string_lossy().strip_prefix(r"\\?\") {
        Some(s) if !s.starts_with("UNC") => PathBuf::from(s),
        _ => c,
    }
}

#[cfg(test)]
pub fn scratch_dir(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let id = N.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("yacel-{name}-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn output(cmd: &mut Command) -> Result<Vec<u8>, String> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let out = cmd.output().map_err(|e| format!("cannot run {name}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{name} failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(out.stdout)
}

pub fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

/// Same content, or both missing. Git may write a text file with other line endings than the
/// user has, above all on Windows, which is not a change.
pub fn same_file(a: &Path, b: &Path) -> bool {
    let plain = |t: &[u8]| -> Vec<u8> {
        let crlf = |i: usize| t[i] == b'\r' && t.get(i + 1) == Some(&b'\n');
        (0..t.len()).filter(|&i| !crlf(i)).map(|i| t[i]).collect()
    };
    match (std::fs::read(a).ok(), std::fs::read(b).ok()) {
        (Some(a), Some(b)) => a == b || !a.contains(&0) && !b.contains(&0) && plain(&a) == plain(&b),
        (a, b) => a == b,
    }
}

impl Repo {
    pub fn open(cwd: &Path) -> Result<(Repo, Vec<Package>), String> {
        // Package ids contain the folder as it was given, and Windows has two ways to write some
        // folders. All later calls use this one.
        let cwd = canon(cwd);
        let meta = output(cargo().args(["metadata", "--no-deps", "--format-version", "1"]).current_dir(cwd))?;
        let meta: Value = serde_json::from_slice(&meta).map_err(|e| e.to_string())?;
        let path = |v: &Value| canon(Path::new(v.as_str().unwrap_or_default()));
        let ws_root = path(&meta["workspace_root"]);
        let top = output(Command::new("git").args(["rev-parse", "--show-toplevel"]).current_dir(&ws_root));
        let git = top.is_ok();
        let root = top.map_or(ws_root.clone(), |t| canon(Path::new(String::from_utf8_lossy(&t).trim())));
        let rel = |p: &Path| p.strip_prefix(&root).map(slashes).map_err(|_| format!("{} is outside {}", p.display(), root.display()));
        let mut packages = vec![];
        for p in meta["packages"].as_array().into_iter().flatten() {
            let mut targets = vec![];
            for t in p["targets"].as_array().into_iter().flatten() {
                let kinds: Vec<&str> = t["kind"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                let kind = if kinds.contains(&"bin") {
                    Kind::Bin(t["name"].as_str().unwrap_or_default().into())
                } else if kinds.iter().any(|k| k.ends_with("lib")) {
                    Kind::Lib
                } else {
                    continue;
                };
                targets.push(Target { kind, entry: rel(&path(&t["src_path"]))? });
            }
            targets.sort_by(|a, b| a.kind.cmp(&b.kind));
            let mut deps: HashSet<String> = p["dependencies"].as_array().into_iter().flatten()
                .filter_map(|d| d["rename"].as_str().or(d["name"].as_str()))
                .map(|s| s.replace('-', "_"))
                .collect();
            let name = p["name"].as_str().unwrap_or_default().to_string();
            deps.insert(name.replace('-', "_"));
            // The name alone can be ambiguous: some crates depend on their own published version.
            let spec = match p["id"].as_str() {
                Some(id) if id.contains('#') => id.to_string(),
                _ => format!("{name}@{}", p["version"].as_str().unwrap_or_default()),
            };
            let dir = rel(path(&p["manifest_path"]).parent().unwrap_or(&root))?;
            let default = meta["workspace_default_members"].as_array();
            let not_default = dir == rel(&ws_root)? && default.is_some_and(|d| d.iter().any(|m| *m != p["id"]) || d.is_empty());
            packages.push(Package { name, spec, not_default, dir, targets, deps });
        }
        let ws = rel(&ws_root)?;
        let target = meta["target_directory"].as_str().unwrap_or("target");
        let (work, build) = (Path::new(target).join("yacel"), meta["build_directory"].as_str().unwrap_or(target).into());
        Ok((Repo { root, ws, work, build, git }, packages))
    }

    /// Whether cargo has built this package here before. Building runs its build script and macros,
    /// which must never happen just because someone opened a project.
    pub fn was_built(&self, pkg: &Package) -> bool {
        // `build/NAME` since cargo 1.100, `.fingerprint/NAME-HASH` before.
        let (dir, name) = (self.build.join("debug"), format!("{}-", pkg.name));
        let older = std::fs::read_dir(dir.join(".fingerprint"));
        dir.join("build").join(&pkg.name).is_dir()
            || older.is_ok_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().starts_with(&name)))
    }

    /// Serialises runs that share this cache directory. The lock ends with the returned handle.
    pub fn lock(&self) -> Result<std::fs::File, String> {
        std::fs::create_dir_all(&self.work).map_err(|e| format!("{}: {e}", self.work.display()))?;
        let f = std::fs::File::create(self.work.join("lock")).map_err(|e| e.to_string())?;
        f.lock().map_err(|e| e.to_string())?;
        Ok(f)
    }

    fn git(&self, args: &[&str], envs: &[(&str, &OsStr)]) -> Result<Vec<u8>, String> {
        output(Command::new("git").args(args).envs(envs.iter().copied()).current_dir(&self.root))
    }

    /// Checks `rev` out into the cache without touching the user's index or working tree.
    pub fn checkout(&self, rev: &str) -> Result<PathBuf, String> {
        if !self.git {
            return Err("not a git repository, so there is no earlier version to compare with".into());
        }
        let commit = self.git(&["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")], &[])
            .map_err(|_| format!("unknown git revision `{rev}`"))?;
        let commit = String::from_utf8_lossy(&commit).trim().to_string();
        let (dir, mark) = (self.work.join("base.src"), self.work.join("base.rev"));
        if std::fs::read_to_string(&mark).is_ok_and(|m| m == commit) {
            return Ok(dir);
        }
        let _ = std::fs::remove_file(&mark);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let index = self.work.join("base.index");
        let env = [("GIT_INDEX_FILE", index.as_os_str())];
        self.git(&["read-tree", &commit], &env)?;
        self.git(&["checkout-index", "-a", "-f", &format!("--prefix={}/", slashes(&dir))], &env)?;
        std::fs::write(&mark, commit).map_err(|e| e.to_string())?;
        Ok(dir)
    }

    fn list(&self, from: &Path) -> Result<Vec<String>, String> {
        if self.git && from == self.root {
            let out = self.git(&["ls-files", "-co", "--exclude-standard", "-z"], &[])?;
            let mut files: BTreeSet<String> =
                out.split(|&b| b == 0).filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).into_owned()).collect();
            // Needed for a reproducible build even when a library ignores it.
            files.insert(join(&self.ws, "Cargo.lock"));
            return Ok(files.into_iter().filter(|f| self.root.join(f).is_file()).collect());
        }
        let (mut out, mut stack) = (vec![], vec![from.to_path_buf()]);
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?.flatten() {
                let (p, name) = (e.path(), e.file_name());
                if p.is_dir() && name != "target" && name != ".git" {
                    stack.push(p);
                } else if p.is_file() {
                    out.push(slashes(p.strip_prefix(from).unwrap_or(&p)));
                }
            }
        }
        Ok(out)
    }

    /// Mirrors `from` into the build copy `name`, replacing the files in `changed`. Files whose
    /// content is already right keep their timestamps so that cargo's incremental build works.
    pub fn materialize(&self, from: &Path, name: &str, changed: &BTreeMap<String, String>) -> Result<PathBuf, String> {
        let dest = self.work.join(name);
        let err = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        let files = self.list(from)?;
        let keep: HashSet<&str> = files.iter().map(String::as_str).collect();
        if dest.exists() {
            for old in self.list(&dest)?.iter().filter(|f| !keep.contains(f.as_str())) {
                std::fs::remove_file(dest.join(old)).map_err(|e| err(&dest.join(old), e))?;
            }
        }
        for f in &files {
            let to = dest.join(f);
            let want = match changed.get(f) {
                Some(s) => s.clone().into_bytes(),
                // Data files with other line endings would make unchanged code behave differently.
                None => {
                    let from = if same_file(&from.join(f), &self.root.join(f)) { &self.root } else { from };
                    std::fs::read(from.join(f)).map_err(|e| err(&from.join(f), e))?
                }
            };
            if std::fs::read(&to).is_ok_and(|have| have == want) {
                continue;
            }
            if let Some(d) = to.parent() {
                std::fs::create_dir_all(d).map_err(|e| err(d, e))?;
            }
            std::fs::write(&to, want).map_err(|e| err(&to, e))?;
        }
        Ok(dest)
    }

    /// Starts the first build of a copy from the finished build of the other one, so that the
    /// dependencies are compiled once. Must run before `materialize`: the copy's own sources are
    /// then newer than everything in the seed and get compiled.
    pub fn seed(&self, name: &str, other: &str) -> Result<(), String> {
        fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
            std::fs::create_dir_all(to)?;
            for e in std::fs::read_dir(from)? {
                let e = e?;
                let to = to.join(e.file_name());
                if e.file_type()?.is_dir() {
                    copy(&e.path(), &to)?;
                } else {
                    std::fs::copy(e.path(), &to)?;
                    std::fs::File::options().append(true).open(&to)?.set_modified(e.metadata()?.modified()?)?;
                }
            }
            Ok(())
        }
        let (to, from) = (self.work.join(name).with_extension("build"), self.work.join(other).with_extension("build"));
        if to.exists() || !from.exists() {
            return Ok(());
        }
        let (part, src) = (to.with_extension("part"), self.work.join(name));
        for d in [&part, &src] {
            if d.exists() {
                std::fs::remove_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
            }
        }
        // A failed copy only costs time; cargo then starts from nothing.
        if copy(&from, &part).is_ok() {
            std::fs::rename(&part, &to).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Compiles all tests of `pkg` inside the copy `dest`.
    ///
    /// Tests in `tests/` are built if `all` is set. Those that do not compile are left out and
    /// named, as they may include source files directly and then lack this tool's additions.
    pub fn build_tests(&self, dest: &Path, pkg: &Package, all: bool) -> Result<(Vec<TestExe>, Vec<String>), Vec<Diag>> {
        let mut cmd = cargo();
        cmd.args(["test", "--no-run", "--message-format=json"]);
        if pkg.not_default {
            cmd.args(["-p", &pkg.name]);
        }
        if all {
            cmd.args(["--tests", "--no-fail-fast"]);
        } else {
            pkg.targets.iter().for_each(|t| match &t.kind {
                Kind::Lib => drop(cmd.arg("--lib")),
                Kind::Bin(name) => drop(cmd.args(["--bin", name])),
            });
        }
        // Without a package name, cargo takes the one in the current folder. The name would not do:
        // the version in it may be part of the edit.
        cmd.current_dir(dest.join(&pkg.dir))
            // Debug information would triple build time and disk use, and nobody reads it here.
            .env("CARGO_PROFILE_DEV_DEBUG", "0")
            .env("CARGO_PROFILE_TEST_DEBUG", "0")
            // Cargo names the output of both copies alike, so sharing a directory would make one
            // version overwrite the other and every comparison report "same".
            .env("CARGO_TARGET_DIR", dest.with_extension("build"))
            .env("CARGO_BUILD_BUILD_DIR", dest.with_extension("build"));
        // Generated code must not fail on the project's own `deny` lints. The variable replaces
        // flags from cargo's config files, so it is only extended when it is already in use.
        match std::env::var("RUSTFLAGS") {
            Ok(f) => cmd.env("RUSTFLAGS", format!("{f} --cap-lints=warn")),
            Err(_) => cmd.args(["--config", "build.rustflags=['--cap-lints=warn']"]),
        };
        let out = cmd
            .output()
            .map_err(|e| vec![Diag::plain(format!("cannot run cargo: {e}"))])?;
        let mut exes = vec![];
        for m in json_lines(&out.stdout) {
            if m["reason"] != "compiler-artifact" || m["profile"]["test"] != true {
                continue;
            }
            let Some(path) = m["executable"].as_str() else { continue };
            let kinds: Vec<&str> = m["target"]["kind"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let kind = if kinds.contains(&"bin") {
                Some(Kind::Bin(m["target"]["name"].as_str().unwrap_or_default().into()))
            } else if kinds.contains(&"test") {
                None
            } else {
                Some(Kind::Lib)
            };
            exes.push(TestExe { path: path.into(), kind });
        }
        if out.status.success() {
            return Ok((exes, vec![]));
        }
        let (mut side, mut own) = (BTreeSet::new(), vec![]);
        for m in json_lines(&out.stdout).filter(|m| m["reason"] == "compiler-message") {
            if m["target"]["kind"][0] != "test" {
                own.extend(m.to_string().into_bytes().into_iter().chain(*b"\n"));
            } else if m["message"]["level"] == "error" {
                side.insert(m["target"]["name"].as_str().unwrap_or_default().to_string());
            }
        }
        let mut errors: Vec<Diag> = diag::parse(&own, &self.ws).into_iter().filter(|d| d.is_error()).collect();
        if errors.is_empty() && !side.is_empty() {
            return Ok((exes, side.into_iter().collect()));
        }
        if errors.is_empty() {
            errors.push(Diag::plain(String::from_utf8_lossy(&out.stderr).trim().to_string()));
        }
        Err(errors)
    }
}

pub fn json_lines(bytes: &[u8]) -> impl Iterator<Item = Value> + '_ {
    bytes.split(|&b| b == b'\n').filter_map(|l| serde_json::from_slice(l).ok())
}

pub fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") }
}

/// All processes below `root`, and `root` itself.
#[cfg(unix)]
fn tree(root: u32) -> BTreeSet<u32> {
    let mut pairs: Vec<(u32, u32)> = vec![];
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let stat = std::fs::read_to_string(e.path().join("stat")).unwrap_or_default();
        // "pid (name) state parent ..."; the name may contain anything.
        let parent = stat.rsplit(") ").next().and_then(|r| r.split(' ').nth(1)).and_then(|p| p.parse().ok());
        if let (Some(pid), Some(parent)) = (e.file_name().to_str().and_then(|n| n.parse().ok()), parent) {
            pairs.push((pid, parent));
        }
    }
    if pairs.is_empty() {
        let out = output(Command::new("ps").args(["-A", "-o", "pid=", "-o", "ppid="])).unwrap_or_default();
        pairs = String::from_utf8_lossy(&out).lines().filter_map(|l| {
            let mut n = l.split_whitespace().map(|x| x.parse().ok());
            Some((n.next()??, n.next()??))
        }).collect();
    }
    let mut all = BTreeSet::from([root]);
    while pairs.iter().fold(false, |grew, (pid, parent)| (all.contains(parent) && all.insert(*pid)) || grew) {}
    all
}

/// Ends a process and everything it started. The caller must still wait for it.
#[cfg(unix)]
pub fn kill_tree(pid: u32) {
    let signal = |s: &str, pids: &BTreeSet<u32>| {
        let pids = pids.iter().map(u32::to_string).collect::<Vec<_>>().join(" ");
        let _ = Command::new("sh").args(["-c", &format!("kill -{s} {pids}")]).stdin(Stdio::null()).stderr(Stdio::null()).status();
    };
    // Stopped processes cannot start new ones while the rest is being found.
    let mut all = BTreeSet::new();
    for _ in 0..5 {
        let now = tree(pid);
        if now == all {
            break;
        }
        signal("STOP", &now);
        all = now;
    }
    signal("KILL", &all);
}

#[cfg(windows)]
pub fn kill_tree(pid: u32) {
    let _ = Command::new("taskkill").args(["/T", "/F", "/PID", &pid.to_string()]).stdin(Stdio::null()).output();
}

/// Runs a test binary. `alive` is polled; returning false ends the process as timed out.
pub fn run(exe: &Path, cwd: &Path, args: &[&str], envs: &[(&str, String)], log: Option<&Path>, mut alive: impl FnMut(Duration) -> bool) -> Exit {
    let mut cmd = Command::new(exe);
    cmd.args(args).current_dir(cwd).env("CARGO_MANIFEST_DIR", cwd).env("RUST_BACKTRACE", "0");
    cmd.envs(envs.iter().map(|(k, v)| (k, v)));
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(f) = log.and_then(|p| std::fs::File::create(p).ok()) {
        if let Ok(g) = f.try_clone() {
            cmd.stdout(f).stderr(g);
        }
    }
    let Ok(mut child) = cmd.spawn() else { return Exit::Failed };
    let start = Instant::now();
    let mut nap = Duration::from_micros(300);
    loop {
        match child.try_wait() {
            Ok(Some(s)) => return if s.success() { Exit::Ok } else { Exit::Failed },
            Ok(None) if alive(start.elapsed()) => {
                std::thread::sleep(nap);
                nap = (nap * 2).min(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Exit::TimedOut;
            }
        }
    }
}
