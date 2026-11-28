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
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "agy-wave-1"}})
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif method == "session/prompt":
        open("prompts.log", "a").write("agy\n")
        text = msg["params"]["prompt"][0]["text"]
        sm = re.search(r"assigned to seat `([^`]+)`", text)
        if sm:
            seat = sm.group(1)
        dm = re.search(r"- Duty: (\w+)", text)
        duty = dm.group(1) if dm else "Implement"
        cm = re.search(r"`([^`]+obligation submit[^`]+)`", text)
        assert cm, text
        if seat == "alpha":
            while not os.path.exists("gate.alpha"):
                time.sleep(0.02)
            cmd = cm.group(1).replace("<concise-result-or-path>", "artifact:alpha-v1")
            subprocess.run(cmd, shell=True, check=True)
            touch("alpha.submitted")
        elif seat == "beta" and duty == "Implement":
            touch("beta.started")
            while not os.path.exists("gate.beta"):
                time.sleep(0.02)
            cmd = cm.group(1).replace("<concise-result-or-path>", "artifact:beta-v1")
            subprocess.run(cmd, shell=True, check=True)
            touch("beta.submitted")
        elif seat == "beta" and duty == "Repair":
            cmd = cm.group(1).replace("<concise-result-or-path>", "artifact:beta-v2")
            subprocess.run(cmd, shell=True, check=True)
            touch("beta.repaired")
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

const CODEX: &str = r#"import json, os, re, subprocess, sys, time

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

def touch(name):
    open(name + ".t", "w").write("ok")
    os.replace(name + ".t", name)

beta_round = 0
for raw in sys.stdin:
    msg = json.loads(raw)
    rid = msg.get("id")
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}})
    elif method in ("thread/start", "thread/resume"):
        model = msg["params"].get("model", "gpt-6.2-sol")
        send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "codex-wave-1"}, "model": model}})
    elif method == "turn/start":
        open("prompts.log", "a").write("codex\n")
        tid = f"turn-{rid}"
        send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": tid}}})
        text = msg["params"]["input"][0]["text"]
        jm = re.search(r"`([^`]+obligation judge[^`]+)`", text)
        if jm:
            base = jm.group(1)
            if "--repair alpha" in base:
                cmd = base.replace("<true|false>", "true").replace("<findings>", "alpha-ok").replace(" --repair alpha", "")
            else:
                assert "--repair beta" in base, base
                beta_round += 1
                if beta_round == 1:
                    cmd = base.replace("<true|false>", "false").replace("<findings>", "beta-needs-v2")
                else:
                    cmd = base.replace("<true|false>", "true").replace("<findings>", "beta-ok").replace(" --repair beta", "")
            subprocess.run(cmd, shell=True, check=True)
        else:
            sm = re.search(r"assigned to seat `([^`]+)`", text)
            seat = sm.group(1) if sm else "unknown"
            dm = re.search(r"- Duty: (\w+)", text)
            duty = dm.group(1) if dm else "Implement"
            cm = re.search(r"`([^`]+obligation submit[^`]+)`", text)
            assert cm, text
            if seat == "alpha":
                while not os.path.exists("gate.alpha"):
                    time.sleep(0.02)
                cmd = cm.group(1).replace("<concise-result-or-path>", "artifact:alpha-v1")
                subprocess.run(cmd, shell=True, check=True)
                touch("alpha.submitted")
            elif seat == "beta" and duty == "Implement":
                touch("beta.started")
                while not os.path.exists("gate.beta"):
                    time.sleep(0.02)
                cmd = cm.group(1).replace("<concise-result-or-path>", "artifact:beta-v1")
                subprocess.run(cmd, shell=True, check=True)
                touch("beta.submitted")
            elif seat == "beta" and duty == "Repair":
                cmd = cm.group(1).replace("<concise-result-or-path>", "artifact:beta-v2")
                subprocess.run(cmd, shell=True, check=True)
                touch("beta.repaired")
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-wave-1", "turn": {"id": tid, "status": "completed"}}})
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
        self.invoke(&line.split('|').collect::<Vec<_>>())
    }

    fn commission(&self, form: &str, seat: &str, summary: &str) -> Output {
        let cwd = self.work.to_str().expect("utf8");
        self.call(&[
            "commission",
            "--formation",
            form,
            "--goal",
            "ship wave",
            "--cwd",
            cwd,
            "--template",
            "scholar",
            "--seat",
            seat,
            "--verify",
            "--summary",
            summary,
            "--idle",
            "10",
        ])
    }

    fn status(&self, form: &str) -> Value {
        self.invoke(&["status", "--formation", form])
    }

    fn wait(&self, form: &str) -> Value {
        self.invoke(&["wait", "--formation", form, "--settled", "--timeout", "15"])
    }
}

fn until<F: FnMut() -> bool>(mut pred: F) {
    let start = Instant::now();
    while !pred() {
        assert!(start.elapsed() < Duration::from_secs(10), "timeout");
        thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn wave() {
    let env = Env::new();
    env.invoke(&[
        "template",
        "set",
        "--name",
        "scholar",
        "--supply",
        "agy:gemini-4-argon-medium",
        "--supply",
        "codex:gpt-6.2-sol",
    ]);
    assert!(env.commission("f-wave", "alpha", "task a").status.success());
    assert!(env.commission("f-wave", "beta", "task b").status.success());

    fs::write(env.work.join("gate.alpha"), "go").expect("gate alpha");
    until(|| env.work.join("alpha.submitted").exists() && env.work.join("beta.started").exists());
    thread::sleep(Duration::from_millis(200));

    let mid = env.status("f-wave");
    let waiting = mid["waiting"].as_array().expect("waiting");
    let reviews = mid["reviews"].as_array().expect("reviews");
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0]["seat"], "beta");
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0]["seat"], "alpha");
    assert_eq!(reviews[0]["state"], "submitted");
    assert!(!waiting.iter().any(|o| o["duty"] == "verify"));
    assert!(!reviews.iter().any(|o| o["duty"] == "verify"));

    fs::write(env.work.join("gate.beta"), "go").expect("gate beta");
    let done = env.wait("f-wave");
    assert!(done["waiting"].as_array().expect("waiting").is_empty());
    assert!(done["unknowns"].as_array().expect("unknowns").is_empty());

    let all = done["reviews"].as_array().expect("reviews");
    assert_eq!(all.len(), 6);
    assert_eq!(all.iter().filter(|o| o["state"] == "approved").count(), 4);
    assert_eq!(all.iter().filter(|o| o["state"] == "rejected").count(), 2);
    assert!(
        all.iter()
            .any(|o| o["seat"] == "beta" && o["duty"] == "repair" && o["state"] == "approved")
    );

    let seats = done["seats"].as_array().expect("seats");
    assert_eq!(seats.len(), 3);
    assert!(seats.iter().all(|s| s["active"]["activity"] == "idle"));
    let log = env.work.join("prompts.log");
    let before = fs::read_to_string(&log).expect("p").lines().count();
    env.run("post|--formation|f-wave|--author|coordinator|--key|w1|--body|b1");
    let p2 = env.run("post|--formation|f-wave|--author|coordinator|--key|w2|--body|b2");
    assert_eq!(p2["reference"], "#2");
    let ack = env.run("inbox|--formation|f-wave|--reader|alpha|--ack");
    assert_eq!(ack["cursor"], 2);
    let rd = env.run("read|--formation|f-wave|--sequence|#2");
    assert_eq!((&rd["id"], rd["body"].as_str()), (&p2["id"], Some("b2")));
    assert_eq!(fs::read_to_string(&log).expect("p").lines().count(), before);
    let st = env.status("f-wave");
    let after = st["seats"].as_array().expect("s");
    assert!(after.iter().all(|s| s["active"]["activity"] == "idle"));

    env.invoke(&["formation", "close", "--id", "f-wave"]);
    let closed = env.commission("f-wave", "gamma", "late task");
    assert!(!closed.status.success());
    assert!(String::from_utf8_lossy(&closed.stderr).contains("policy:"));
    let _ = env.dir.path();
}
