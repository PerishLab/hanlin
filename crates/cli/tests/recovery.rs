use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

const RECOVER: &str = r#"import json, os, re, subprocess, sys, time

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

for raw in sys.stdin:
    msg = json.loads(raw)
    rid = msg.get("id")
    method = msg.get("method")
    if method == "initialize":
        if not os.path.exists("gate.healthy"):
            send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "init boom"}})
            continue
        send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif method in ("session/new", "session/load"):
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "agy-rec-1"}})
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif method == "session/prompt":
        text = msg["params"]["prompt"][0]["text"]
        m = re.search(r"`([^`]+obligation submit[^`]+)`", text)
        assert m, text
        time.sleep(0.25)
        cmd = m.group(1).replace("<concise-result-or-path>", "artifact:recovered")
        subprocess.run(cmd, shell=True, check=True)
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

const QUIET: &str = r#"import json, os, re, subprocess, sys, time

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
        send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif method in ("session/new", "session/load"):
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "agy-quiet-1"}})
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif method == "session/prompt":
        text = msg["params"]["prompt"][0]["text"]
        m = re.search(r"`([^`]+obligation submit[^`]+)`", text)
        assert m, text
        cmd = m.group(1).replace("<concise-result-or-path>", "artifact:quiet")
        subprocess.run(cmd, shell=True, check=True)
        touch("submitted.seen")
        time.sleep(0.25)
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

struct Env {
    dir: TempDir,
    home: PathBuf,
    work: PathBuf,
    agy: PathBuf,
}

impl Env {
    fn new(script: &str) -> Self {
        let dir = tempdir().expect("tempdir");
        let (home, work) = (dir.path().join("state"), dir.path().join("work"));
        let agy = dir.path().join("agy.py");
        fs::create_dir_all(&work).expect("work");
        fs::write(&agy, script).expect("write agy");
        Self {
            dir,
            home,
            work,
            agy,
        }
    }

    fn call(&self, args: &[&str]) -> Output {
        let bin = env!("CARGO_BIN_EXE_hanlin");
        Command::new(bin)
            .env("HANLIN_MOCK_AGY", &self.agy)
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

    fn spawn(&self, args: &[&str]) -> Child {
        let bin = env!("CARGO_BIN_EXE_hanlin");
        Command::new(bin)
            .env("HANLIN_MOCK_AGY", &self.agy)
            .args(["--home", self.home.to_str().expect("utf8"), "--json"])
            .args(args)
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("spawn hanlin")
    }

    fn launch(&self, form: &str, tpl: &str) {
        self.invoke(&[
            "template",
            "set",
            "--name",
            tpl,
            "--supply",
            "agy:gemini-4-argon-medium",
        ]);
        let cwd = self.work.to_str().expect("utf8");
        self.invoke(&[
            "commission",
            "--formation",
            form,
            "--goal",
            "ship",
            "--cwd",
            cwd,
            "--template",
            tpl,
            "--summary",
            "work",
            "--idle",
            "5",
        ]);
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

fn ledger(home: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(home.join("ledger.json")).expect("read"))
        .expect("json")
}

#[test]
fn recovery() {
    let env = Env::new(RECOVER);
    env.launch("f-rec", "rec");
    let first = env.wait("f-rec");
    assert_eq!(first["unknowns"].as_array().expect("unknowns").len(), 1);
    assert_eq!(first["unknowns"][0]["delivery"], "failed");

    env.invoke(&["seat", "revoke", "--formation", "f-rec", "--seat", "author"]);
    fs::write(env.work.join("gate.healthy"), "go").expect("gate");
    let cwd = env.work.to_str().expect("utf8");
    let mut daemon = env.spawn(&[
        "serve",
        "--formation",
        "f-rec",
        "--cwd",
        cwd,
        "--template",
        "rec",
        "--idle",
        "5",
    ]);

    let start = Instant::now();
    let done = env.wait("f-rec");
    let elapsed = start.elapsed();
    let status = daemon.wait().expect("wait serve");
    assert!(status.success());
    assert!(elapsed >= Duration::from_millis(200));
    assert!(done["unknowns"].as_array().expect("unknowns").is_empty());
    assert!(done["waiting"].as_array().expect("waiting").is_empty());
    assert_eq!(done["reviews"][0]["state"], "submitted");
    assert_eq!(done["seats"][0]["active"]["activity"], "idle");

    let raw = ledger(&env.home);
    let obs = raw["observations"].as_array().expect("obs");
    assert!(obs.iter().any(|o| o["delivery"] == "failed"));
    assert!(obs.iter().any(|o| o["delivery"] == "completed"));
    let _ = env.dir.path();
}

#[test]
fn quiescence() {
    let env = Env::new(QUIET);
    env.launch("f-quiet", "quiet");
    until(|| env.work.join("submitted.seen").exists());
    let start = Instant::now();
    let done = env.wait("f-quiet");
    let elapsed = start.elapsed();
    assert!(elapsed >= Duration::from_millis(200));
    assert!(done["waiting"].as_array().expect("waiting").is_empty());
    assert_eq!(done["reviews"][0]["state"], "submitted");
    assert_eq!(done["seats"][0]["active"]["activity"], "idle");
    let _ = env.dir.path();
}
