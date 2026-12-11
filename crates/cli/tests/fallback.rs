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
failed = late = done = sub = False
steer_text = None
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
                steer_text = m["params"]["input"][0]["text"]
                touch("steer1.seen")
            else:
                assert exp == "turn-2", exp
                send({"jsonrpc": "2.0", "id": rid, "result": {}})
                touch("steer2.ack")
    if steer1 is not None and not failed and os.path.exists("gate.failsteer"):
        send({"jsonrpc": "2.0", "id": steer1, "error": {"code": -32000, "message": "turn ended"}})
        failed = True
        touch("steer1.failed")
    if steer1 is not None and not failed and os.path.exists("gate.accept1"):
        send({"jsonrpc": "2.0", "id": steer1, "result": {}})
        failed = True
        touch("steer1.ack")
    if not sub and cmd is not None and os.path.exists("gate.earlysub"):
        subprocess.run(cmd, shell=True, check=True)
        sub = True; touch("sub1.done")
    if not late and os.path.exists("gate.fail1"):
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-th-1", "turn": {"id": "turn-1", "status": "failed", "error": {"message": "subscription rate limit reached"}}}})
        if steer1 is not None: send({"jsonrpc": "2.0", "id": steer1, "error": {"code": -32000, "message": "turn failed"}})
        late = True; touch("fail1.sent")
    if not late and os.path.exists("gate.late1"):
        if os.path.exists("gate.submit1"):
            dm = re.search(r"`([^`]+obligation submit[^`]+)`", steer_text or "")
            if dm: subprocess.run(dm.group(1).replace("<concise-answer>", "codex_ack"), shell=True, check=True)
            subprocess.run(cmd, shell=True, check=True)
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
            .env_remove("HANLIN_DEPTH")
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

    fn run(&self, line: &str) -> Value {
        let line = line.replace("CWD", self.work.to_str().expect("utf8"));
        let args: Vec<&str> = line.split('|').collect();
        self.invoke(&args)
    }

    fn post(&self, form: &str, key: &str) {
        self.run(&format!("post|--formation|{form}|--author|coordinator|--key|{key}|--body|stay focused|--mention|author"));
    }

    fn status(&self, form: &str) -> Value {
        self.run(&format!("status|--formation|{form}"))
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
    env.run("template|set|--name|solo|--supply|codex:gpt-6.2-sol");
    env.run(
        "commission|--tier|standard|--formation|f-fb|--goal|ship|--cwd|CWD|--template|solo|--summary|work|--idle|5",
    );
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
    assert_eq!(
        (activity(&mid), mid["waiting"].as_array().expect("w").len()),
        ("running", 1)
    );
    assert!(!hasobs(&env.home, "completed", "turn completed"));

    gate(&env.work, "gate.complete2");
    let done = env.run("wait|--formation|f-fb|--settled|--timeout|10");
    assert!(done["waiting"].as_array().expect("w").is_empty());
    assert_eq!(done["reviews"][0]["state"], "submitted");
    until(|| {
        hasobs(&env.home, "completed", "turn completed") && activity(&env.status("f-fb")) == "idle"
    });
    let kinds: Vec<String> = deliveries(&env.home).into_iter().map(|(d, _)| d).collect();
    assert_eq!(
        kinds,
        vec![
            "queued",
            "started",
            "queued",
            "started",
            "queued",
            "accepted",
            "completed"
        ]
    );
    let _ = env.dir.path();
}

#[test]
fn ordering() {
    let env = Env::new();
    env.run("template|set|--name|solo|--supply|codex:gpt-6.2-sol");
    env.run("commission|--tier|standard|--formation|f-ack|--goal|ship|--cwd|CWD|--template|solo|--summary|work|--idle|5");
    until(|| env.work.join("t1.seen").exists() && activity(&env.status("f-ack")) == "running");
    env.run(
        "post|--formation|f-ack|--author|coordinator|--key|s1|--body|q?|--mention|author|--reply",
    );
    until(|| env.work.join("steer1.seen").exists() && hasobs(&env.home, "queued", "busy_append"));
    gate(&env.work, "gate.submit1");
    gate(&env.work, "gate.late1");
    until(|| env.work.join("late1.sent").exists());
    thread::sleep(Duration::from_millis(150));
    assert_eq!(activity(&env.status("f-ack")), "running");
    gate(&env.work, "gate.accept1");
    until(|| env.work.join("steer1.ack").exists());
    let done = env.run("wait|--formation|f-ack|--settled|--timeout|10");
    assert!(done["waiting"].as_array().expect("w").is_empty());
    let reviews = done["reviews"].as_array().expect("r");
    assert_eq!(reviews.len(), 2);
    assert!(reviews.iter().all(|r| r["state"] == "submitted"));
    assert_eq!(activity(&env.status("f-ack")), "idle");
    let kinds: Vec<String> = deliveries(&env.home).into_iter().map(|(d, _)| d).collect();
    assert_eq!(
        kinds,
        vec!["queued", "started", "queued", "accepted", "completed"]
    );
    let inbox = env.run("inbox|--formation|f-ack|--reader|coordinator|--ack");
    assert!(
        inbox["posts"]
            .as_array()
            .expect("p")
            .iter()
            .any(|p| p["author"] == "author" && p["body"] == "codex_ack")
    );
}

fn exhaust(form: &str, earlysub: bool) {
    let env = Env::new();
    env.run("template|set|--name|solo|--supply|codex:gpt-6.2-sol");
    env.run(&format!("commission|--tier|standard|--formation|{form}|--goal|ship|--cwd|CWD|--template|solo|--summary|work|--idle|5"));
    until(|| env.work.join("t1.seen").exists() && activity(&env.status(form)) == "running");
    if earlysub {
        gate(&env.work, "gate.earlysub");
        until(|| env.work.join("sub1.done").exists());
    }
    env.run(&format!(
        "post|--formation|{form}|--author|coordinator|--key|s1|--body|q?|--mention|author|--reply"
    ));
    until(|| env.work.join("steer1.seen").exists() && hasobs(&env.home, "queued", "busy_append"));
    gate(&env.work, "gate.fail1");
    until(|| env.work.join("fail1.sent").exists());
    let done = env.run(&format!("wait|--formation|{form}|--settled|--timeout|10"));
    assert_eq!(done["unknowns"].as_array().expect("u").len(), 1);
    assert_eq!(done["unknowns"][0]["delivery"], "limited");
    assert!(
        done["unknowns"][0]["detail"]
            .as_str()
            .expect("d")
            .contains("subscription rate limit reached")
    );
    assert_eq!(done["seats"][0]["active"]["lifecycle"], "stale");
    assert_eq!(
        done["waiting"].as_array().expect("w").len(),
        usize::from(!earlysub) + 1
    );
    assert!(!env.work.join("t2.seen").exists());
}

#[test]
fn saturation() {
    exhaust("f-lim", false);
    exhaust("f-lim-sub", true);
}
