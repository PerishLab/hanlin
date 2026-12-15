mod cwd;
mod empty;
mod verify;

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

const AGY: &str = r#"import json, os, re, subprocess, sys, time
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize":
        if os.path.exists("fail.init"): send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "init boom"}}); continue
        send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"): send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "agy-rec-1"}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        t = m["params"]["prompt"][0]["text"]; open("prompts.log", "a").write("1\n"); open("prompts.seen", "a").write(t + "\n---\n")
        if os.path.exists("hold.turn"):
            open("hold.seen", "w").write("1")
            while os.path.exists("hold.turn"): time.sleep(0.05)
        cmd = re.search(r"`([^`]+obligation (?:submit|judge)[^`]+)`", t).group(1)
        if "obligation judge" in cmd:
            cmd = re.sub(r" --repair \S+", "", cmd.replace("<true|false>", "true").replace("<findings>", "ok"))
            subprocess.run(cmd, shell=True, check=True); open("verified.seen", "w").write(os.getcwd())
        else:
            cmd = cmd.replace("<concise-result-or-path>", "artifact:ok").replace("<concise-answer>", "pending_ok")
            subprocess.run(cmd, shell=True, check=True); open("submitted.seen", "w").write("ok")
            while os.path.exists("hold.submitted"): time.sleep(0.02)
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

const PTRACE: &str = r#"import ctypes, os, sys, time
lc = ctypes.CDLL(None); lc.ptrace.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p]; lc.ptrace.restype = ctypes.c_long
pid = os.fork()
if pid == 0: lc.ptrace(0, 0, 0, 0); os.execvp(sys.argv[2], sys.argv[2:])
_, st = os.waitpid(pid, 0); lc.ptrace(0x4200, pid, 0, 1); ent, rc, sig = False, 0, 0
while True:
    lc.ptrace(24, pid, 0, sig); _, st = os.waitpid(pid, 0); sig = 0
    if os.WIFEXITED(st) or os.WIFSIGNALED(st): break
    if not os.WIFSTOPPED(st): continue
    s = os.WSTOPSIG(st)
    if s != 0x85:
        if s != 5: sig = s
        continue
    ent = not ent
    if not (ent and lc.ptrace(3, pid, 120, 0) in (82, 264, 316)): continue
    rc += 1
    if rc < 4: continue
    p = sys.argv[1]; open(p + ".t", "w").write(str(pid)); os.replace(p + ".t", p); t = time.time()
    while time.time() - t < 5 and os.waitpid(pid, os.WNOHANG)[0] == 0: time.sleep(0.02)
    break
"#;

struct Env(TempDir, PathBuf, PathBuf, PathBuf);

fn s(p: &Path) -> &str {
    p.to_str().expect("u")
}

impl Env {
    fn new() -> Self {
        let d = tempdir().expect("tempdir");
        let (h, w, a) = (
            d.path().join("state"),
            d.path().join("work"),
            d.path().join("agy.py"),
        );
        fs::create_dir_all(&w).expect("work");
        fs::write(&a, AGY).expect("write agy");
        Self(d, h, w, a)
    }

    fn exec(&self, line: &str) -> std::process::Output {
        self.command(line).output().expect("run")
    }

    fn command(&self, line: &str) -> Command {
        let line = line.replace("CWD", s(&self.2));
        let mut c = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        c.env_remove("HANLIN_DEPTH")
            .env("HANLIN_MOCK_AGY", &self.3)
            .args(["--home", s(&self.1), "--json"])
            .args(line.split('|'));
        c
    }

    fn spawn(&self, line: &str, paused: Option<&Path>) -> Child {
        let line = line.replace("CWD", s(&self.2));
        let pt = self.0.path().join("ptrace.py");
        let mut args = vec!["--home", s(&self.1), "--json"];
        args.extend(line.split('|'));
        let bin = env!("CARGO_BIN_EXE_hanlin");
        let prog = if let Some(flag) = paused {
            fs::write(&pt, PTRACE).expect("write ptrace");
            args.splice(0..0, ["-u", s(&pt), s(flag), bin]);
            "python3"
        } else {
            bin
        };
        let mut c = Command::new(prog);
        c.env_remove("HANLIN_DEPTH")
            .env("HANLIN_MOCK_AGY", &self.3)
            .args(&args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn")
    }

    fn deny(&self, line: &str, needle: &str) {
        let out = self.exec(line);
        assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains(needle));
    }

    fn launch(&self, form: &str, tpl: &str) {
        let t = format!("template|set|--name|{tpl}|--supply|agy:gemini-4-argon-medium");
        self.run(&t);
        self.run(&format!("commission|--tier|standard|--formation|{form}|--goal|ship|--cwd|CWD|--template|{tpl}|--summary|work|--idle|1"));
    }

    fn run(&self, line: &str) -> Value {
        let out = self.exec(line);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn wait(&self, form: &str) -> Value {
        self.run(&format!("wait|--formation|{form}|--settled|--timeout|10"))
    }
}

fn until<F: FnMut() -> bool>(mut pred: F) {
    let start = Instant::now();
    while !pred() {
        assert!(start.elapsed() < Duration::from_secs(10), "timeout");
        thread::sleep(Duration::from_millis(25));
    }
}

fn ledger(home: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(home.join("ledger.json")).expect("read"))
        .expect("json")
}

fn arr<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v[k].as_array().expect(k)
}

#[test]
fn quiescence() {
    let env = Env::new();
    let hold = env.2.join("hold.submitted");
    fs::write(&hold, "1").expect("hold");
    env.launch("f-quiet", "quiet");
    until(|| env.2.join("submitted.seen").exists());
    env.deny(
        "wait|--formation|f-quiet|--settled|--timeout|0",
        "wait timed out before target state",
    );
    fs::remove_file(hold).expect("complete");
    let done = env.wait("f-quiet");
    assert!(arr(&done, "waiting").is_empty());
    assert_eq!(done["reviews"][0]["state"], "submitted");
    assert_eq!(done["seats"][0]["active"]["activity"], "idle");
}

#[test]
fn dispatch() {
    let env = Env::new();
    env.run("template|set|--name|solo|--supply|agy:gemini-4-argon-medium");
    env.run("formation|create|--id|f-pend|--goal|pend|--seat|author:author");
    env.run("obligation|assign|--formation|f-pend|--seat|author|--duty|implement|--summary|work");
    let p =
        "post|--formation|f-pend|--author|coordinator|--key|p1|--body|q?|--mention|author|--reply";
    env.deny(p, "input:");
    assert!(arr(&ledger(&env.1), "posts").is_empty());
    env.run(&format!("{p}|--cwd|CWD|--template|solo|--idle|5"));
    let done = env.wait("f-pend");
    assert!(arr(&done, "waiting").is_empty());
    assert_eq!(done["reviews"][0]["state"], "submitted");
    let inbox = env.run("inbox|--formation|f-pend|--reader|coordinator|--ack");
    let got = arr(&inbox, "posts");
    assert!(
        got.iter()
            .any(|x| x["author"] == "author" && x["body"] == "pending_ok")
    );
}

#[test]
fn passivecompat() {
    let env = Env::new();
    env.run("template|set|--name|solo|--supply|agy:gemini-4-argon-medium");
    env.run("formation|create|--id|f-old|--goal|old|--seat|author:author");
    for (k, m) in [
        ("k1", "old passive|--mention|author"),
        ("k2", "future passive|--mention|beta"),
    ] {
        env.run(&format!(
            "post|--formation|f-old|--author|coordinator|--key|{k}|--body|{m}"
        ));
    }
    let mut raw = ledger(&env.1);
    raw["posts"][0].as_object_mut().expect("o").remove("reply");
    let s = &mut raw["formations"]["f-old"]["seats"];
    let a = s["author"].as_object_mut().expect("s");
    a.remove("delivered");
    fs::write(env.1.join("ledger.json"), raw.to_string()).expect("w");
    env.run("commission|--tier|standard|--formation|f-old|--goal|old|--cwd|CWD|--template|solo|--seat|author|--summary|a|--idle|1");
    env.wait("f-old");
    env.run("commission|--tier|standard|--formation|f-old|--goal|old|--cwd|CWD|--template|solo|--seat|beta|--summary|b|--idle|1");
    env.wait("f-old");
    let seen = fs::read_to_string(env.2.join("prompts.seen")).expect("seen");
    assert!(!seen.contains("old passive") && !seen.contains("future passive"));
}

fn terminate(mut daemon: Child, paused: Option<&Path>) {
    if let Some(p) = paused {
        let pid = fs::read_to_string(p).expect("serve pid");
        let _ = Command::new("kill").args(["-KILL", pid.trim()]).status();
    } else {
        daemon.kill().expect("kill serve");
    }
    let _ = daemon.wait();
}

fn prompts(work: &Path) -> usize {
    let raw = fs::read_to_string(work.join("prompts.log")).expect("p");
    raw.lines().count()
}

fn crash(form: &str, holdobs: bool) {
    let env = Env::new();
    let f = |t: &str| t.replace("F", form);
    fs::write(env.2.join("hold.turn"), "1").expect("hold");
    env.run("template|set|--name|rec|--supply|agy:gemini-4-argon-medium");
    env.run(&f(
        "formation|create|--id|F|--goal|crash|--no-observer|--seat|author:author",
    ));
    let ob = env.run(&f(
        "obligation|assign|--formation|F|--seat|author|--duty|implement|--summary|work",
    ));
    let obs = env.2.join("obs.paused");
    let flag = holdobs.then_some(obs.as_path());
    let s = f("serve|--formation|F|--cwd|CWD|--template|rec|--idle|10");
    let daemon = env.spawn(&s, flag);
    until(|| env.2.join("hold.seen").exists());
    until(|| {
        if holdobs {
            obs.exists()
        } else {
            env.run(&f("status|--formation|F"))["seats"][0]["active"]["activity"] == "waiting"
        }
    });
    if holdobs {
        let raw = ledger(&env.1);
        let b = &raw["formations"][form]["seats"]["author"]["history"][0];
        assert!(arr(&raw, "observations").is_empty() && b["activity"] == "idle");
        assert_eq!(b["inflight"], serde_json::json!([ob["id"]]));
    }
    assert_eq!(prompts(&env.2), 1);
    terminate(daemon, flag);
    let wake = f("serve|--formation|F|--cwd|CWD|--template|rec|--idle|1");
    assert_eq!(env.run(&wake), true);
    let view = env.wait(form);
    assert_eq!(prompts(&env.2), 1);
    assert_eq!(view["seats"][0]["active"]["lifecycle"], "stale");
    let u = arr(&view, "unknowns");
    assert_eq!(u.len(), 1);
    assert!(u[0]["delivery"] == "unknown" && u[0]["seat"] == "author");
    assert_eq!(u[0]["obligation"], ob["id"]);
}

#[test]
fn restart() {
    crash("f-crash", false);
    #[cfg(target_os = "linux")]
    crash("f-pre", true);
}

#[test]
fn unconfirmed() {
    let env = Env::new();
    let hold = env.2.join("hold.submitted");
    fs::write(&hold, "1").expect("hold");
    env.run("template|set|--name|rec|--supply|agy:gemini-4-argon-medium");
    env.run("commission|--tier|standard|--formation|f-lost|--goal|ship|--no-observer|--cwd|CWD|--template|rec|--summary|work|--no-serve");
    let serve = "serve|--formation|f-lost|--cwd|CWD|--template|rec|--idle|1";
    let daemon = env.spawn(serve, None);
    until(|| env.2.join("submitted.seen").exists());
    let queued = env.run("status|--formation|f-lost");
    assert_eq!(queued["seats"][0]["active"]["activity"], "waiting");
    assert_eq!(
        queued["seats"][0]["active"]["inflight"],
        serde_json::json!([])
    );
    assert_eq!(queued["reviews"][0]["state"], "submitted");
    terminate(daemon, None);
    fs::remove_file(hold).expect("release");
    assert_eq!(env.run(serve), true);
    let view = env.wait("f-lost");
    assert_eq!(view["seats"][0]["active"]["lifecycle"], "stale");
    assert_eq!(arr(&view, "unknowns")[0]["delivery"], "unknown");
    assert_eq!(prompts(&env.2), 1);
}
