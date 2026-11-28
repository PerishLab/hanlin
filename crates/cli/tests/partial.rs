use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

const AGY: &str = r#"import json, os, re, subprocess, sys, time

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

def touch(name):
    open(name + ".t", "w").write("ok")
    os.replace(name + ".t", name)

seat = "unknown"
for raw in sys.stdin:
    msg = json.loads(raw)
    rid = msg.get("id")
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif method in ("session/new", "session/load"):
        prompt = msg.get("params", {}).get("_meta", {}).get("antigravity", {}).get("systemPrompt", {}).get("append", "")
        sm = re.search(r"seat `([^`]+)`", prompt)
        if sm:
            seat = sm.group(1)
        if seat == "beta" and os.path.exists("hold.beta"):
            touch("beta.handshake")
            while os.path.exists("hold.beta"):
                time.sleep(0.02)
        if seat == "beta" and not os.path.exists("gate.betaok"):
            send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "beta boom"}})
            continue
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": f"agy-{seat}-1"}})
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif method == "session/prompt":
        text = msg["params"]["prompt"][0]["text"]
        sm = re.search(r"assigned to seat `([^`]+)`", text)
        if sm:
            seat = sm.group(1)
        pm = re.search(r"`([^`]+post --formation [^`]+)`", text)
        if pm and ("- Duty: Decide" in text or "requiring a reply" in text):
            subprocess.run(pm.group(1).replace("<answer>", "boundary_ok"), shell=True, check=True)
        cm = re.search(r"`([^`]+obligation submit[^`]+)`", text)
        if not cm:
            send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
            continue
        if seat == "alpha":
            touch("alpha.started")
            while not os.path.exists("gate.alpha"):
                time.sleep(0.02)
            cmd = cm.group(1).replace("<concise-result-or-path>", "artifact:alpha")
            subprocess.run(cmd, shell=True, check=True)
            touch("alpha.submitted")
            if os.path.exists("exit.alpha"):
                send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
                sys.exit(0)
        elif seat == "beta":
            cmd = cm.group(1).replace("<concise-result-or-path>", "artifact:beta")
            subprocess.run(cmd, shell=True, check=True)
            touch("beta.submitted")
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

const CODEX: &str = r#"import json, os, re, subprocess, sys, time

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

def touch(name):
    open(name + ".t", "w").write("ok")
    os.replace(name + ".t", name)

for raw in sys.stdin:
    msg = json.loads(raw)
    rid = msg.get("id")
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}})
    elif method in ("thread/start", "thread/resume"):
        dev = msg.get("params", {}).get("developerInstructions", "")
        if "seat `beta`" in dev and not os.path.exists("gate.betaok"):
            send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "beta boom"}})
            continue
        model = msg["params"].get("model", "gpt-6.2-sol")
        send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "codex-part-1"}, "model": model}})
    elif method == "turn/start":
        tid = f"turn-{rid}"
        send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": tid}}})
        text = msg["params"]["input"][0]["text"]
        jm = re.search(r"`([^`]+obligation judge[^`]+)`", text)
        if jm:
            base = jm.group(1)
            owner = "alpha" if "--repair alpha" in base else "beta"
            cmd = base.replace("<true|false>", "true").replace("<findings>", f"{owner}-ok").replace(f" --repair {owner}", "")
            subprocess.run(cmd, shell=True, check=True)
        else:
            sm = re.search(r"assigned to seat `([^`]+)`", text)
            seat = sm.group(1) if sm else "unknown"
            cm = re.search(r"`([^`]+obligation submit[^`]+)`", text)
            assert cm, text
            if seat == "alpha":
                touch("alpha.started")
                while not os.path.exists("gate.alpha"):
                    time.sleep(0.02)
            cmd = cm.group(1).replace("<concise-result-or-path>", f"artifact:{seat}")
            subprocess.run(cmd, shell=True, check=True)
            touch(f"{seat}.submitted")
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-part-1", "turn": {"id": tid, "status": "completed"}}})
"#;

struct Env {
    dir: TempDir,
    home: PathBuf,
    work: PathBuf,
    agy: PathBuf,
    codex: PathBuf,
}

impl Env {
    fn new() -> Self {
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
        }
    }

    fn call(&self, args: &[&str]) -> Output {
        let bin = env!("CARGO_BIN_EXE_hanlin");
        Command::new(bin)
            .env("HANLIN_MOCK_AGY", &self.agy)
            .env("HANLIN_MOCK_CODEX", &self.codex)
            .args(["--home", self.home.to_str().expect("utf8"), "--json"])
            .args(args)
            .output()
            .expect("run hanlin")
    }

    fn invoke(&self, args: &[&str]) -> Value {
        let out = self.call(args);
        assert!(
            out.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn run(&self, line: &str) -> Value {
        let line = line.replace("CWD", self.work.to_str().expect("utf8"));
        let args: Vec<&str> = line.split('|').collect();
        self.invoke(&args)
    }

    fn commission(&self, form: &str, seat: &str, summary: &str) {
        self.run(&format!("commission|--formation|{form}|--goal|recover live seat|--cwd|CWD|--template|scholar|--seat|{seat}|--verify|--summary|{summary}|--idle|10"));
    }

    fn status(&self, form: &str) -> Value {
        self.run(&format!("status|--formation|{form}"))
    }

    fn wait(&self, form: &str) -> Value {
        self.run(&format!("wait|--formation|{form}|--settled|--timeout|15"))
    }
}

fn until<F: FnMut() -> bool>(mut pred: F) {
    let start = Instant::now();
    while !pred() {
        assert!(start.elapsed() < Duration::from_secs(10), "timeout");
        thread::sleep(Duration::from_millis(25));
    }
}

fn binding(view: &Value, seat: &str) -> u64 {
    view["seats"]
        .as_array()
        .expect("seats")
        .iter()
        .find(|s| s["seat"] == seat)
        .and_then(|s| s["active"]["id"].as_u64())
        .expect("binding")
}

#[test]
fn partial() {
    let env = Env::new();
    env.run(
        "template|set|--name|scholar|--supply|agy:gemini-4-argon-medium|--supply|codex:gpt-6.2-sol",
    );
    env.commission("f-part", "alpha", "task a");
    env.commission("f-part", "beta", "task b");
    until(|| env.work.join("alpha.started").exists());

    let halted = env.wait("f-part");
    let unknowns = halted["unknowns"].as_array().expect("unknowns");
    assert_eq!(
        (unknowns.len(), unknowns[0]["seat"].as_str()),
        (1, Some("beta"))
    );
    let broken = binding(&halted, "beta");

    fs::write(env.work.join("gate.betaok"), "go").expect("gate betaok");
    env.run("seat|revoke|--formation|f-part|--seat|beta");
    assert_eq!(
        env.run("serve|--formation|f-part|--cwd|CWD|--template|scholar|--idle|10"),
        Value::Bool(false)
    );

    until(|| env.work.join("beta.submitted").exists());
    let mid = env.status("f-part");
    assert!(mid["unknowns"].as_array().expect("unknowns").is_empty());
    assert_ne!(binding(&mid, "beta"), broken);

    fs::write(env.work.join("gate.alpha"), "go").expect("gate alpha");
    let done = env.wait("f-part");
    assert!(done["waiting"].as_array().expect("waiting").is_empty());
    assert!(done["unknowns"].as_array().expect("unknowns").is_empty());
    let reviews = done["reviews"].as_array().expect("reviews");
    assert_eq!(reviews.len(), 4);
    assert!(reviews.iter().all(|o| o["state"] == "approved"));
    assert!(
        done["seats"]
            .as_array()
            .expect("seats")
            .iter()
            .all(|s| s["active"]["activity"] == "idle")
    );
    let _ = env.dir.path();
}

#[test]
fn boundary() {
    let env = Env::new();
    env.run("template|set|--name|solo|--supply|agy:gemini-4-argon-medium");
    fs::write(env.work.join("gate.betaok"), "ok").expect("betaok");
    fs::write(env.work.join("hold.beta"), "1").expect("holdbeta");
    env.run("commission|--formation|f-bound|--goal|bound|--cwd|CWD|--template|solo|--seat|alpha|--summary|a|--idle|10");
    until(|| {
        env.work.join("alpha.started").exists()
            && env.status("f-bound")["seats"][0]["active"]["activity"] == "running"
    });
    env.run("commission|--formation|f-bound|--goal|bound|--cwd|CWD|--template|solo|--seat|beta|--summary|b|--idle|10");
    until(|| env.work.join("beta.handshake").exists());

    env.run("post|--formation|f-bound|--author|coordinator|--key|req-1|--body|q?|--mention|alpha|--reply");
    env.run("post|--formation|f-bound|--author|coordinator|--key|pas-2|--body|fyi|--mention|alpha");
    fs::write(env.work.join("exit.alpha"), "1").expect("exit alpha");
    fs::write(env.work.join("gate.alpha"), "go").expect("gate alpha");
    until(|| env.work.join("alpha.submitted").exists());
    thread::sleep(Duration::from_millis(150));
    fs::remove_file(env.work.join("hold.beta")).expect("unblock beta");

    let done = env.wait("f-bound");
    assert!(done["waiting"].as_array().expect("w").is_empty());
    let inbox = env.run("inbox|--formation|f-bound|--reader|coordinator|--ack");
    assert!(
        inbox["posts"]
            .as_array()
            .expect("p")
            .iter()
            .any(|p| p["author"] == "alpha" && p["body"] == "boundary_ok")
    );
}
