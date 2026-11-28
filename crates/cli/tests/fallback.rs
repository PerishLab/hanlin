use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

const CODEX: &str = r#"import json, os, queue, re, subprocess, sys, threading
q = queue.Queue()
threading.Thread(target=lambda: ([q.put(r) for r in sys.stdin], q.put(None)), daemon=True).start()
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def touch(n): open(n + ".t", "w").write("ok"); os.replace(n + ".t", n)
turns = steers = 0
steer1 = cmd = None
failed = late = done = False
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
            turns += 1
            assert turns <= 2, f"unexpected turn/start #{turns}"
            if turns == 1:
                hit = re.search(r"`([^`]+obligation submit[^`]+)`", m["params"]["input"][0]["text"])
                assert hit, m
                cmd = hit.group(1).replace("<concise-result-or-path>", "artifact:v2")
                send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": "turn-1"}}})
                touch("t1.seen")
            else:
                send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": "turn-2"}}})
                touch("t2.seen")
        elif meth == "turn/steer":
            steers += 1
            exp = m["params"]["expectedTurnId"]
            if steers == 1:
                assert exp == "turn-1", exp
                steer1 = rid
                touch("steer1.seen")
            else:
                assert exp == "turn-2", exp
                send({"jsonrpc": "2.0", "id": rid, "result": {}})
                touch("steer2.ack")
    if steer1 is not None and not failed and os.path.exists("gate.failsteer"):
        send({"jsonrpc": "2.0", "id": steer1, "error": {"code": -32000, "message": "turn ended"}})
        failed = True
        touch("steer1.failed")
    if not late and os.path.exists("gate.late1"):
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-th-1", "turn": {"id": "turn-1", "status": "completed"}}})
        late = True
        touch("late1.sent")
    if not done and os.path.exists("gate.complete2"):
        subprocess.run(cmd, shell=True, check=True)
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-th-1", "turn": {"id": "turn-2", "status": "completed"}}})
        done = True
"#;

struct Env {
    dir: TempDir,
    home: PathBuf,
    work: PathBuf,
    codex: PathBuf,
}

impl Env {
    fn new() -> Self {
        let dir = tempdir().expect("tempdir");
        let (home, work) = (dir.path().join("state"), dir.path().join("work"));
        let codex = dir.path().join("codex.py");
        fs::create_dir_all(&work).expect("work");
        fs::write(&codex, CODEX).expect("write codex");
        Self {
            dir,
            home,
            work,
            codex,
        }
    }

    fn invoke(&self, args: &[&str]) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_hanlin"))
            .env("HANLIN_MOCK_CODEX", &self.codex)
            .args(["--home", self.home.to_str().expect("utf8"), "--json"])
            .args(args)
            .output()
            .expect("run hanlin");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn post(&self, form: &str, key: &str) {
        self.invoke(&[
            "post",
            "--formation",
            form,
            "--author",
            "coordinator",
            "--key",
            key,
            "--body",
            "stay focused",
            "--mention",
            "author",
        ]);
    }

    fn status(&self, form: &str) -> Value {
        self.invoke(&["status", "--formation", form])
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

#[test]
fn codexfallback() {
    let env = Env::new();
    env.invoke(&[
        "template",
        "set",
        "--name",
        "solo",
        "--supply",
        "codex:gpt-6.2-sol",
    ]);
    let cwd = env.work.to_str().expect("utf8");
    env.invoke(&[
        "commission",
        "--formation",
        "f-fb",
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
    until(|| env.work.join("t1.seen").exists() && activity(&env.status("f-fb")) == "running");

    env.post("f-fb", "steer-1");
    until(|| env.work.join("steer1.seen").exists() && hasobs(&env.home, "queued", "busy_append"));

    gate(&env.work, "gate.failsteer");
    until(|| env.work.join("steer1.failed").exists() && env.work.join("t2.seen").exists());
    assert_eq!(activity(&env.status("f-fb")), "running");

    gate(&env.work, "gate.late1");
    until(|| env.work.join("late1.sent").exists());

    env.post("f-fb", "steer-2");
    until(|| env.work.join("steer2.ack").exists() && hasobs(&env.home, "accepted", "turn steered"));
    let mid = env.status("f-fb");
    assert_eq!(activity(&mid), "running");
    assert_eq!(mid["waiting"].as_array().expect("wait").len(), 1);
    assert!(!hasobs(&env.home, "completed", "turn completed"));

    gate(&env.work, "gate.complete2");
    let done = env.invoke(&[
        "wait",
        "--formation",
        "f-fb",
        "--settled",
        "--timeout",
        "10",
    ]);
    assert!(done["waiting"].as_array().expect("wait").is_empty());
    assert_eq!(done["reviews"][0]["state"], "submitted");
    until(|| {
        hasobs(&env.home, "completed", "turn completed") && activity(&env.status("f-fb")) == "idle"
    });
    let kinds: Vec<String> = deliveries(&env.home).into_iter().map(|(d, _)| d).collect();
    assert_eq!(
        kinds,
        vec!["started", "queued", "queued", "accepted", "completed"]
    );
    let _ = env.dir.path();
}
