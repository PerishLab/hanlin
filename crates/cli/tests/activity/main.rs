mod assist;
mod diagnostics;
mod policy;

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

const AGY: &str = r#"import json, os, queue, re, subprocess, sys, threading
assert os.environ["HANLIN_DEPTH"] == "1"
q = queue.Queue()
threading.Thread(target=lambda: ([q.put(r) for r in sys.stdin], q.put(None)), daemon=True).start()
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def touch(n): open(n + ".t", "w").write("ok"); os.replace(n + ".t", n)
first = second = cmd = None
r1 = r2 = False
while True:
    try: raw = q.get(timeout=0.02)
    except queue.Empty: raw = ""
    if raw is None: break
    if raw:
        m = json.loads(raw)
        rid, meth = m.get("id"), m.get("method")
        if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
        elif meth in ("session/new", "session/load"):
            open("agy.primer", "w", newline="").write(m["params"]["_meta"]["antigravity"]["systemPrompt"]["append"])
            send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "agy-sess-1"}})
        elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {}})
        elif meth == "session/prompt":
            if first is None:
                hit = re.search(r"`([^`]+obligation submit[^`]+)`", m["params"]["prompt"][0]["text"])
                assert hit, m
                cmd, first = hit.group(1).replace("<concise-result-or-path>", "artifact:v1"), rid
                send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "agy-sess-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "working"}}}})
                touch("p1.seen")
            else: second = rid; touch("p2.seen")
    if first is not None and not r1 and os.path.exists("gate.reply1"):
        send({"jsonrpc": "2.0", "id": first, "result": {"stopReason": "end_turn"}}); r1 = True; touch("r1.sent")
    if second is not None and not r2 and os.path.exists("gate.reply2"):
        subprocess.run(cmd, shell=True, check=True)
        send({"jsonrpc": "2.0", "id": second, "result": {"stopReason": "end_turn"}}); r2 = True
"#;

const CODEX: &str = r#"import json, os, queue, re, subprocess, sys, threading
assert os.environ["HANLIN_DEPTH"] == "1"
q = queue.Queue()
threading.Thread(target=lambda: ([q.put(r) for r in sys.stdin], q.put(None)), daemon=True).start()
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def touch(n): open(n + ".t", "w").write("ok"); os.replace(n + ".t", n)
mode = os.environ.get("HANLIN_MOCK_MODE", "steer")
start = steer = cmd = None
started = accepted = completed = False
while True:
    try: raw = q.get(timeout=0.02)
    except queue.Empty: raw = ""
    if raw is None: break
    if raw:
        m = json.loads(raw)
        rid, meth = m.get("id"), m.get("method")
        if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}})
        elif meth in ("thread/start", "thread/resume"):
            send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "codex-th-1"}, "model": m["params"].get("model", "gpt-6.2-sol")}})
        elif meth == "turn/start":
            assert start is None, "duplicate turn/start"
            hit = re.search(r"`([^`]+obligation submit[^`]+)`", m["params"]["input"][0]["text"])
            assert hit, m
            cmd, start = hit.group(1).replace("<concise-result-or-path>", "artifact:v1"), rid
            if mode == "steer":
                send({"jsonrpc": "2.0", "id": start, "result": {"turn": {"id": "turn-1"}}}); started = True; touch("t1.seen")
            else: touch("start.seen")
        elif meth == "turn/steer": steer = rid; touch("steer.seen")
    if not started and start is not None and os.path.exists("gate.start"):
        send({"jsonrpc": "2.0", "id": start, "result": {"turn": {"id": "turn-1"}}}); started = True; touch("t1.seen")
    if steer is not None and not accepted and os.path.exists("gate.accept"):
        send({"jsonrpc": "2.0", "id": steer, "result": {}}); accepted = True; touch("steer.sent")
    if started and not completed and os.path.exists("gate.complete"):
        subprocess.run(cmd, shell=True, check=True)
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-th-1", "turn": {"id": "turn-1", "status": "completed"}}}); completed = True
"#;

struct Env {
    dir: TempDir,
    home: PathBuf,
    work: PathBuf,
    agy: PathBuf,
    codex: PathBuf,
    mode: String,
}

impl Env {
    fn new(mode: &str) -> Self {
        let dir = tempdir().expect("tempdir");
        let (home, work) = (dir.path().join("state"), dir.path().join("work"));
        let (agy, codex) = (dir.path().join("agy.py"), dir.path().join("codex.py"));
        fs::create_dir_all(&work).expect("work");
        fs::write(&agy, AGY).expect("write agy");
        fs::write(&codex, CODEX).expect("write codex");
        Self {
            dir,
            home,
            work,
            agy,
            codex,
            mode: mode.to_owned(),
        }
    }

    fn invoke(&self, args: &[&str]) -> Value {
        let out = self.command(args).output().expect("run hanlin");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        cmd.env_remove("HANLIN_DEPTH")
            .env("HANLIN_MOCK_AGY", &self.agy)
            .env("HANLIN_MOCK_CODEX", &self.codex)
            .env("HANLIN_MOCK_MODE", &self.mode)
            .args(["--home", self.home.to_str().expect("utf8"), "--json"])
            .args(args);
        cmd
    }

    fn launch(&self, form: &str, supply: &str) {
        self.invoke(&["template", "set", "--name", "solo", "--supply", supply]);
        let cwd = self.work.to_str().expect("utf8");
        self.invoke(&[
            "commission",
            "--tier",
            "standard",
            "--formation",
            form,
            "--goal",
            "ship",
            "--cwd",
            cwd,
            "--template",
            "solo",
            "--summary",
            "work",
            "--idle",
            "5",
        ]);
    }

    fn post(&self, form: &str) {
        self.invoke(&[
            "post",
            "--formation",
            form,
            "--author",
            "coordinator",
            "--key",
            "steer-1",
            "--body",
            "stay focused",
            "--mention",
            "author",
        ]);
    }

    fn status(&self, form: &str) -> Value {
        self.invoke(&["status", "--formation", form])
    }

    fn wait(&self, form: &str) -> Value {
        self.invoke(&["wait", "--formation", form, "--settled", "--timeout", "10"])
    }
}

fn until<F: FnMut() -> bool>(mut pred: F) {
    let start = Instant::now();
    while !pred() {
        assert!(start.elapsed() < Duration::from_secs(10), "timeout");
        thread::sleep(Duration::from_millis(25));
    }
}

fn gate(work: &Path, name: &str) {
    fs::write(work.join(name), "go").expect("write gate");
}

fn deliveries(home: &Path) -> Vec<(String, String)> {
    let Ok(raw) = fs::read_to_string(home.join("ledger.json")) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    val["observations"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|o| {
                    (
                        o["delivery"].as_str().unwrap_or("").to_owned(),
                        o["detail"].as_str().unwrap_or("").to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn hasobs(home: &Path, delivery: &str, detail: &str) -> bool {
    deliveries(home)
        .iter()
        .any(|(d, m)| d == delivery && m == detail)
}

fn activity(view: &Value) -> &str {
    view["seats"][0]["active"]["activity"]
        .as_str()
        .unwrap_or("")
}

fn finish(env: &Env, form: &str) {
    let done = env.wait(form);
    assert!(done["waiting"].as_array().expect("wait").is_empty());
    let reviews = done["reviews"].as_array().expect("reviews");
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0]["state"], "submitted");
    until(|| {
        hasobs(&env.home, "completed", "turn completed") && activity(&env.status(form)) == "idle"
    });
    assert_eq!(activity(&env.status(form)), "idle");
    let kinds: Vec<String> = deliveries(&env.home).into_iter().map(|(d, _)| d).collect();
    let starts = if form == "f-race" {
        ["queued", "queued", "started"]
    } else {
        ["queued", "started", "queued"]
    };
    assert_eq!(
        kinds,
        [starts.as_slice(), &["accepted", "completed"]].concat()
    );
    let _ = env.dir.path();
}

fn verify(env: &Env, form: &str) {
    until(|| {
        env.work.join("t1.seen").exists()
            && env.work.join("steer.seen").exists()
            && activity(&env.status(form)) == "running"
    });
    assert_eq!(activity(&env.status(form)), "running");
    gate(&env.work, "gate.accept");
    until(|| env.work.join("steer.sent").exists() && hasobs(&env.home, "accepted", "turn steered"));
    let mid = env.status(form);
    assert_eq!(activity(&mid), "running");
    assert_eq!(mid["waiting"].as_array().expect("wait").len(), 1);
    gate(&env.work, "gate.complete");
    finish(env, form);
}

#[test]
fn agybusy() {
    let env = Env::new("delay");
    env.launch("f-agy", "agy:gemini-4-argon-medium");
    until(|| env.work.join("p1.seen").exists() && activity(&env.status("f-agy")) == "running");
    let first = env.status("f-agy");
    assert_eq!(first["waiting"].as_array().expect("wait").len(), 1);
    assert_eq!(first["waiting"][0]["state"], "pending");

    env.post("f-agy");
    until(|| env.work.join("p2.seen").exists() && hasobs(&env.home, "queued", "busy_append"));
    let second = env.status("f-agy");
    assert_eq!(activity(&second), "running");
    assert_eq!(second["waiting"].as_array().expect("wait").len(), 1);

    gate(&env.work, "gate.reply1");
    until(|| env.work.join("r1.sent").exists() && hasobs(&env.home, "accepted", "prompt handoff"));
    let third = env.status("f-agy");
    assert_eq!(activity(&third), "running");
    assert_eq!(third["waiting"].as_array().expect("wait").len(), 1);
    assert_eq!(third["waiting"][0]["state"], "pending");

    gate(&env.work, "gate.reply2");
    finish(&env, "f-agy");
}

#[test]
fn codexsteer() {
    let env = Env::new("steer");
    env.launch("f-codex", "codex:gpt-6.2-sol");
    until(|| env.work.join("t1.seen").exists() && activity(&env.status("f-codex")) == "running");
    env.post("f-codex");
    until(|| hasobs(&env.home, "queued", "busy_append"));
    verify(&env, "f-codex");
}

#[test]
fn codexrace() {
    let env = Env::new("race");
    env.launch("f-race", "codex:gpt-6.2-sol");
    until(|| env.work.join("start.seen").exists() && activity(&env.status("f-race")) == "waiting");
    env.post("f-race");
    until(|| hasobs(&env.home, "queued", "busy_append"));
    assert_eq!(activity(&env.status("f-race")), "waiting");
    assert!(!env.work.join("t1.seen").exists());
    gate(&env.work, "gate.start");
    verify(&env, "f-race");
}
