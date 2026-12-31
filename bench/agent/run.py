#!/usr/bin/env python3
"""Measures whether an agent solves real maintenance tasks faster and with fewer errors with yacel.

  run.py check TASK...            validate tasks, without using a model
  run.py judge TASK...            judge the kept sessions of these tasks again, without a model
  run.py run TASK... [options]    let the agent solve them, which uses your Claude plan or API key

A task is an update of an open source crate: the agent gets the old version and a description, and
is judged by the tests of the new version, which it never sees. Arm R0 has the standard tools, arm
R1 also has the yacel MCP server. Everything else is the same.
"""
import argparse, collections, hashlib, io, json, os, random, re, shutil, signal, subprocess, sys
import tarfile, tempfile, threading, time, urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
TOOLS = ["Bash", "Read", "Edit", "Write", "Glob", "Grep"]
# Signs that an answer may come from the published new version instead of from work.
LEAK = re.compile(r"\b(curl|wget|cargo (add|update|install|search|info))\b|crates\.io|docs\.rs|github\.com")


def sh(cmd, cwd, env=None, limit=600):
    """Exit code (None after the limit), output, error output."""
    p = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, errors="replace", start_new_session=True)
    try:
        out, err = p.communicate(timeout=limit)
        return p.returncode, out, err
    except subprocess.TimeoutExpired:
        os.killpg(p.pid, signal.SIGKILL)
        out, err = p.communicate()
        return None, out, err


def must(cmd, cwd, env=None):
    code, out, err = sh(cmd, cwd, env)
    if code != 0:
        sys.exit(f"{' '.join(map(str, cmd))} failed in {cwd}:\n{err[-2000:]}")
    return out


def get(url):
    with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "crate-bench/1"}), timeout=60) as r:
        return r.read()


def crate(name, version, cache):
    """Unpacked published source, checked against the index."""
    dest = cache / f"{name}-{version}"
    if dest.exists():
        return dest
    low = name.lower()
    place = {1: "1", 2: "2", 3: f"3/{low[0]}"}.get(len(low), f"{low[:2]}/{low[2:4]}")
    lines = get(f"https://index.crates.io/{place}/{low}").decode().splitlines()
    want = next(x["cksum"] for x in map(json.loads, lines) if x["vers"] == version)
    data = get(f"https://static.crates.io/crates/{name}/{name}-{version}.crate")
    if hashlib.sha256(data).hexdigest() != want:
        sys.exit(f"{name} {version}: wrong checksum")
    with tempfile.TemporaryDirectory(dir=cache) as tmp:
        with tarfile.open(fileobj=io.BytesIO(data)) as t:
            t.extractall(tmp, filter="data")
        (Path(tmp) / dest.name).rename(dest)
    return dest


def cargo_env(home, target=None):
    # A cargo folder of its own: the usual one may hold the new version already.
    env = {k: v for k, v in os.environ.items() if not re.match(r"CARGO|RUSTFLAGS|RUSTC", k)}
    env.update(CARGO_HOME=str(home), CARGO_TERM_COLOR="never")
    if target:
        env["CARGO_TARGET_DIR"] = str(target)
    return env


def tests(tree, env):
    """Result by test name, or an error text."""
    cmd = ["cargo", "test", "--offline", "--no-fail-fast", "--lib", "--bins", "--tests"]
    code, out, err = sh([*cmd, "--no-run"], tree, env)
    if code != 0:
        return (re.search(r"^error.*", err, re.M) or ["does not build"])[0]
    out = sh(cmd, tree, env, 40)[1]
    found = {}
    for m in re.finditer(r"^test (\S+)(?: - should panic)? \.\.\. (ok|FAILED|ignored)", out, re.M):
        found[m[1]] = "FAILED" if "FAILED" in (found.get(m[1]), m[2]) else m[2]
    # A test that never ends or ends the whole program, by overflowing the stack for instance, hides
    # others. Each of those is run by itself.
    listed = sh([*cmd, "--", "--list", "--format", "terse"], tree, env)[1]
    for name in re.findall(r"^(\S+): test$", listed, re.M):
        if name not in found:
            found[name] = "FAILED" if fails(tree, env, name, 1) else "ok"
    return found


def fails(tree, env, name, times=100):
    """How often one test fails in `times` runs, given as if all went on when the first five fail."""
    lines = sh(["cargo", "test", "--offline", "--no-run", "--lib", "--bins", "--tests", "--message-format=json"], tree, env)[1].splitlines()
    exes = [m["executable"] for m in map(json.loads, (l for l in lines if l.startswith("{"))) if m.get("executable")]
    failed = 0
    for n in range(times):
        if n == 5 and failed == 5:
            return times
        out = "".join(sh([e, "--exact", name], tree, env, 20)[1] for e in exes)
        failed += "1 passed" not in out
    return failed


def files(root, sub):
    return {p.relative_to(root).as_posix() for p in (root / sub).rglob("*") if p.is_file()}


def blocks(root):
    """The sections of a manifest."""
    return re.split(r"(?m)^(?=\[)", (root / "Cargo.toml").read_text())


def list_tests(dest, new):
    """Published manifests name every file in `tests`, so the list has to follow the files."""
    is_test = lambda b: b.startswith("[[test]]")
    get = lambda b, key: (re.search(rf'^{key} = "(.*)"', b, re.M) or ["", ""])[1]
    path = lambda b: get(b, "path") or f"tests/{get(b, 'name')}.rs"
    mine = [b for b in blocks(dest) if not is_test(b) or (dest / path(b)).is_file()]
    have = {path(b) for b in mine if is_test(b)}
    more = [b for b in blocks(new) if is_test(b) and path(b) not in have]
    (dest / "Cargo.toml").write_text("".join(mine).rstrip() + "\n\n" + "".join(more))


def with_tests_of(tree, new, dest):
    """`tree` with the tests of the version `new` in place of its own."""
    is_test = lambda f: re.search(r"(^|/)tests?(/|\.rs$)", f)
    # Also modules that need a feature besides: #[cfg(all(test, feature = "chrono"))]
    module = re.compile(r"^#\[cfg\((all\()?test\b.*\]\nmod ", re.M)
    split = lambda t: (t[:m.start()], t[m.start():]) if (m := module.search(t)) else (t, "")
    shutil.rmtree(dest, ignore_errors=True)
    shutil.copytree(tree, dest, ignore=shutil.ignore_patterns("target", ".git"))
    shutil.rmtree(dest / "tests", ignore_errors=True)
    if (new / "tests").is_dir():
        shutil.copytree(new / "tests", dest / "tests")
    list_tests(dest, new)
    for f in files(new, "src"):
        to = dest / f
        if is_test(f) or not f.endswith(".rs") and not to.exists():
            to.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(new / f, to)
        elif f.endswith(".rs") and to.exists():
            mine = split(to.read_text(errors="replace"))
            to.write_text(mine[0] + (split((new / f).read_text(errors="replace"))[1] or mine[1]))


class Task:
    def __init__(self, name, work):
        self.name = name
        spec = json.loads((HERE / "tasks" / f"{name}.json").read_text())
        self.prompt, self.new_version, self.goal = spec["prompt"], spec["new"], spec["goal"]
        self.dir = work / name
        cache = work / "crates"
        cache.mkdir(parents=True, exist_ok=True)
        self.old, self.new = crate(spec["crate"], spec["old"], cache), crate(spec["crate"], spec["new"], cache)
        self.home = self.dir / "cargo"
        self.home.mkdir(parents=True, exist_ok=True)
        start = self.dir / "start"
        shutil.rmtree(start, ignore_errors=True)
        shutil.copytree(self.old, start)
        for f in (".cargo_vcs_info.json", "Cargo.toml.orig"):
            (start / f).unlink(missing_ok=True)
        (start / ".gitignore").write_text("/target\n")
        env = cargo_env(self.home)
        if not (start / "Cargo.lock").exists():
            must(["cargo", "generate-lockfile"], start, env)
        must(["cargo", "fetch"], start, env)
        if list(self.home.glob(f"registry/*/*/{spec['crate']}-{spec['new']}*")):
            sys.exit(f"{name}: the new version is among the dependencies")
        warm = cargo_env(self.home, self.dir / "target")
        if sh(["cargo", "test", "--offline", "--no-run"], start, warm)[0] != 0:
            # Examples may need helper packages that were never published.
            (start / "Cargo.toml").write_text("".join(b for b in blocks(start) if not b.startswith("[[example]]")))
            shutil.rmtree(start / "examples", ignore_errors=True)
            must(["cargo", "test", "--offline", "--no-run"], start, warm)
        git = ["git", "-c", "user.name=bench", "-c", "user.email=bench@example.com"]
        for cmd in (["git", "init", "-q"], ["git", "add", "-A", "-f"], [*git, "commit", "-qm", "start"]):
            must(cmd, start)
        self.start = start
        self.keep = self.validate()

    def judge(self, tree, name="judged"):
        """Results of the hidden tests on `tree`."""
        with_tests_of(tree, self.new, self.dir / name)
        return tests(self.dir / name, cargo_env(self.home, self.dir / "target"))

    def really_fails(self, test):
        """Tests on random input fail now and then, even on the real solution. Such a failure
        counts only if it is frequent here and rare there."""
        env = cargo_env(self.home, self.dir / "target")
        here = fails(self.dir / "judged", env, test)
        if here == 100:
            return True, None
        there = fails(self.dir / "reference", env, test)
        return here > 10 and there <= 2, f"{test}: fails in {here} of 100 runs, in the real solution in {there}"

    def validate(self):
        """Tests that pass before and after the change."""
        old, new = self.judge(self.start), self.judge(self.new_on_old_manifest(), "reference")
        if isinstance(old, str) or isinstance(new, str):
            sys.exit(f"{self.name}: old: {old if isinstance(old, str) else 'ok'}; new: {new if isinstance(new, str) else 'ok'}")
        # A hidden test that never reached the old code would count as failed for every agent.
        if lost := [t for t in self.goal if t not in old]:
            sys.exit(f"{self.name}: these hidden tests could not be put onto the old version: {lost}")
        # Faults between threads do not show every time, so an old version may pass by luck.
        passes = [t for t in self.goal if old.get(t) == "ok"]
        if wrong := [t for t in self.goal if new.get(t) != "ok"] + [t for t in new if new[t] == "ok" and old.get(t) != "ok" and t not in self.goal]:
            sys.exit(f"{self.name}: the list of goals does not fit: {wrong}")
        if passes:
            print(f"{self.name}: passes on the old version this time: {passes}")
        return sorted(t for t, r in new.items() if r == "ok" and old.get(t) == "ok" and t not in self.goal)

    def new_on_old_manifest(self):
        """The real solution with the dependencies the agent has."""
        d = self.dir / "solution"
        shutil.rmtree(d, ignore_errors=True)
        shutil.copytree(self.start, d, ignore=shutil.ignore_patterns(".git"))
        shutil.rmtree(d / "src")
        shutil.copytree(self.new / "src", d / "src")
        return d


def agent_env(task):
    """The environment without the traces of a surrounding agent session or of other services."""
    env = cargo_env(task.home)
    for k in list(env):
        if re.match(r"CLAUDE|MCP_|GH_|GITHUB_|GIT_", k) and k not in KEEP:
            del env[k]
    env.update(CARGO_NET_OFFLINE="true", CLAUDE_CODE_DISABLE_AUTO_MEMORY="1")
    return env


KEEP = {"CLAUDE_CONFIG_DIR", "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX"}


def attempt(task, arm, opts, place):
    """One agent session. Returns what is measured, without judging."""
    tree = place / task.old.name.rsplit("-", 1)[0]
    shutil.rmtree(place, ignore_errors=True)
    shutil.copytree(task.start, tree)
    env = agent_env(task)
    must(["cargo", "test", "--offline", "--no-run"], tree, env)  # both arms start with a warm build
    first = must(["git", "rev-parse", "HEAD"], tree).strip()
    cmd = [opts.claude, "-p", task.prompt, "--output-format", "stream-json", "--verbose", "--model", opts.model,
           "--max-budget-usd", str(opts.budget), "--no-session-persistence", "--setting-sources", "project",
           "--disable-slash-commands", "--strict-mcp-config", "--permission-mode", "acceptEdits", "--tools", ",".join(TOOLS)]
    allowed = list(TOOLS)
    if opts.effort:
        cmd += ["--effort", opts.effort]
    if arm == "R1":
        passed = {k: env[k] for k in ("CARGO_HOME", "CARGO_NET_OFFLINE")}
        server = {"command": str(opts.yacel), "args": ["mcp", "-C", str(tree)], "env": passed}
        cmd += ["--mcp-config", json.dumps({"mcpServers": {"yacel": server}})]
        allowed.append("mcp__yacel")
    cmd += ["--allowedTools", ",".join(allowed)]

    temp = Path(tempfile.gettempdir())
    before = set(temp.iterdir())
    begin = time.monotonic()
    p = subprocess.Popen(cmd, cwd=tree, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=open(place / "stderr", "w"),
                         text=True, errors="replace", start_new_session=True)
    late = threading.Timer(opts.limit, lambda: os.killpg(p.pid, signal.SIGKILL))
    late.start()
    events = []
    with open(place / "transcript.jsonl", "w") as log:
        for line in p.stdout:
            at = round(time.monotonic() - begin, 2)
            try:
                events.append((at, json.loads(line)))
            except ValueError:
                continue
            log.write(json.dumps({"at": at, **events[-1][1]}) + "\n")
    p.wait()
    in_time = late.is_alive()
    late.cancel()
    secs = round(time.monotonic() - begin, 1)
    # The next session must not find what this one wrote to the shared folder for temporary files.
    # Only files named in its own commands are taken, never those of other programs.
    parts = [c for _, e in events if e.get("type") == "assistant" for c in e.get("message", {}).get("content") or []]
    said = json.dumps([c.get("input") for c in parts if isinstance(c, dict) and c.get("type") == "tool_use"])
    for f in set(temp.iterdir()) - before:
        if str(f) in said:
            (place / "temporary").mkdir(exist_ok=True)
            shutil.move(f, place / "temporary" / f.name)
    must(["git", "add", "-A"], tree)
    (place / "change.diff").write_text(must(["git", "diff", "--cached", first], tree))
    return tree, dict(secs=secs, in_time=in_time, exit=p.returncode, **read(events, task, tree))


def read(events, task, tree):
    """What the stream of events says about the session."""
    begun, tools, spans, calls, suspicious = {}, collections.Counter(), [], [], []
    init = result = {}
    refused = 0
    for at, e in events:
        if e.get("type") == "system" and e.get("subtype") == "init":
            init = e
        if e.get("type") == "result":
            result = e
        content = e.get("message", {}).get("content") if e.get("type") in ("assistant", "user") else None
        for c in content if isinstance(content, list) else []:
            if c.get("type") == "tool_use":
                begun[c["id"]] = (at, c)
                tools[c["name"]] += 1
                text = json.dumps(c.get("input", {}))
                # The solution is on this disk too, outside the agent's folder.
                others = text.replace(str(tree), "").replace(str(task.home), "")
                elsewhere = str(task.dir.parent) in others or str(HERE.parents[1]) in others or "../.." in text
                if LEAK.search(text) or task.new_version in text or elsewhere:
                    suspicious.append(text[:300])
            elif c.get("type") == "tool_result" and c.get("tool_use_id") in begun:
                start, use = begun.pop(c["tool_use_id"])
                spans.append((start, at))
                text = json.dumps(c.get("content", ""))
                refused += "requires approval" in text or "permission" in text and bool(c.get("is_error"))
                if use["name"].startswith("mcp__yacel"):
                    calls.append(dict(tool=use["name"].removeprefix("mcp__yacel__"), input=use["input"], at=start, secs=round(at - start, 1), chars=len(text)))
    waiting, end = 0.0, 0.0
    for a, b in sorted(spans):  # tools may run side by side
        waiting += max(0.0, b - max(a, end))
        end = max(end, b)
    use = result.get("usage", {})
    return dict(
        ended=result.get("subtype"), done=result.get("subtype") == "success" and not result.get("is_error"), turns=result.get("num_turns"), tool_secs=round(waiting, 1),
        tools=dict(tools), yacel=calls, model=init.get("model"), servers=[s.get("name") + ":" + s.get("status", "") for s in init.get("mcp_servers", [])],
        tokens={k: use.get(k) for k in ("input_tokens", "output_tokens", "cache_creation_input_tokens", "cache_read_input_tokens")},
        list_price_usd=result.get("total_cost_usd"), refused=refused, suspicious=suspicious, answer=result.get("result"))


def score(task, tree, r):
    own, hidden = tests(tree, agent_env(task)), task.judge(tree)
    bad = [t for t, x in own.items() if x == "FAILED"] if isinstance(own, dict) else None
    r["own_tests_pass"] = bad is not None and not any(fails(tree, agent_env(task), t, 20) > 2 for t in bad)
    r["unstable"] = []
    if isinstance(hidden, str):
        r.update(solved=False, failed=[hidden], broken=[])
    else:
        for key, names in (("failed", task.goal), ("broken", task.keep)):
            r[key] = []
            # A goal must hold every time, not just once.
            env = cargo_env(task.home, task.dir / "target")
            luck = lambda t: key == "failed" and fails(task.dir / "judged", env, t, 20)
            for t in (t for t in names if hidden.get(t) != "ok" or luck(t)):
                real, note = task.really_fails(t)
                r[key] += [t] if real else []
                r["unstable"] += [note] if note else []
        r["solved"] = not r["failed"] and not r["broken"] and r["in_time"]
    # The agent says it is done, everything it can see is fine, and yet it is wrong.
    r["silent_error"] = bool(r["done"] and r["own_tests_pass"] and not r["solved"])
    return r


def report(r):
    print(f"{r['task']} {r['arm']} solved={r['solved']} silent_error={r['silent_error']} {r['secs']} s, {r['tool_secs']} s in tools, {r['turns']} turns, "
          f"{sum(r['tools'].values())} tool calls, yacel {len(r['yacel'])}, failed {r['failed'] + r['broken']}, unstable {r['unstable']}, suspicious {len(r['suspicious'])}", flush=True)


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("mode", choices=["check", "judge", "run"])
    a.add_argument("tasks", nargs="+")
    a.add_argument("--arms", default="R0,R1")
    a.add_argument("--repeat", type=int, default=1)
    a.add_argument("--model", help="full model name, required for run")
    a.add_argument("--effort", default="", help="default: what the model uses by itself")
    a.add_argument("--limit", type=int, default=1200, help="seconds per session")
    a.add_argument("--budget", type=float, default=5, help="stop a session at this list price in dollars")
    a.add_argument("--seed", type=int, default=1, help="decides which arm goes first")
    a.add_argument("--work", type=Path, default=Path(tempfile.gettempdir()) / "crate-bench")
    a.add_argument("--out", type=Path, help="default: results.jsonl in the work folder")
    a.add_argument("--claude", default="claude")
    a.add_argument("--yacel", type=Path, default=HERE.parents[1] / "target/release/yacel")
    opts = a.parse_args()
    if opts.mode == "run" and not opts.model:
        a.error("run needs --model, so that sessions of different days stay comparable")
    opts.work, opts.yacel = opts.work.resolve(), opts.yacel.resolve()
    opts.out = opts.out or opts.work / "results.jsonl"
    tasks = [Task(t, opts.work) for t in opts.tasks]
    for t in tasks:
        print(f"{t.name}: {len(t.goal)} hidden tests must start to pass, {len(t.keep)} must keep passing", flush=True)
    if opts.mode == "check":
        return
    if opts.mode == "judge":
        for t in tasks:
            for p in sorted((opts.work / "sessions").glob(f"{t.name}-*/measured.json")):
                keep(opts, score(t, p.parent / t.old.name.rsplit("-", 1)[0], json.loads(p.read_text())))
        return
    version = sh([opts.claude, "--version"], ".")[1].split(" ")[0].strip()
    tool = must(["git", "log", "-1", "--format=%h", "--", "crates"], HERE.parents[1]).strip()
    # One after the other, because sessions side by side would slow each other down.
    rng = random.Random(opts.seed)
    lines = opts.out.read_text().splitlines() if opts.out.exists() else []
    finished = {(r["task"], r["arm"], r["repeat"]) for r in map(json.loads, lines)}
    for rep in range(opts.repeat):
        # Each arm goes first equally often, because the first session may find colder caches.
        turn = list(range(len(tasks)))
        rng.shuffle(turn)
        for t, k in zip(tasks, turn):
            arms = opts.arms.split(",")
            k = (k + rep) % len(arms)
            arms = arms[k:] + arms[:k]
            for arm in arms:
                if (t.name, arm, rep) in finished:
                    continue
                tree, r = attempt(t, arm, opts, opts.work / "sessions" / f"{t.name}-{rep}-{arm}")
                r = dict(task=t.name, arm=arm, repeat=rep, claude_code=version, yacel_version=tool, asked_model=opts.model, effort=opts.effort, limit=opts.limit, **r)
                if not r["done"] and r["in_time"] and not str(r["ended"]).startswith("error_max"):
                    sys.exit(f"{t.name} {arm}: the session broke off, which says nothing about the arm: {r['ended']} {r['answer']}\nRun the same command again later; finished sessions are kept.")
                (tree.parent / "measured.json").write_text(json.dumps(r, ensure_ascii=False))
                keep(opts, score(t, tree, r))


def keep(opts, r):
    with open(opts.out, "a") as f:
        f.write(json.dumps(r, ensure_ascii=False) + "\n")
    report(r)


if __name__ == "__main__":
    main()
