use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

const AGY: &str = r#"import json, os, re, subprocess, sys

mode = os.environ.get("HANLIN_MOCK_MODE", "loop")
pending = None
turn = 0

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

for raw in sys.stdin:
    msg = json.loads(raw)
    rid = msg.get("id")
    method = msg.get("method")
    if method == "initialize":
        if mode == "initfail":
            send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "init boom"}})
            continue
        send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif method in ("session/new", "session/load"):
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "agy-sess-1"}})
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif method == "session/prompt":
        if mode == "crash":
            sys.exit(1)
        if mode == "promptfail":
            send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32001, "message": "prompt boom"}})
            continue
        text = msg["params"]["prompt"][0]["text"]
        if pending is not None:
            old_id, cmd = pending
            send({"jsonrpc": "2.0", "id": old_id, "result": {"stopReason": "end_turn"}})
            subprocess.run(cmd, shell=True, check=True)
            pending = None
            send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
            continue
        m = re.search(r"`([^`]+obligation submit[^`]+)`", text)
        assert m, text
        turn += 1
        art = "artifact:v1" if turn == 1 else "artifact:v2"
        cmd = m.group(1).replace("<concise-result-or-path>", art)
        if mode == "loop" and turn == 1:
            pending = (rid, cmd)
        else:
            subprocess.run(cmd, shell=True, check=True)
            send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

const CODEX: &str = r#"import json, re, subprocess, sys

round_num = 0

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

for raw in sys.stdin:
    msg = json.loads(raw)
    rid = msg.get("id")
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}})
    elif method in ("thread/start", "thread/resume"):
        model = msg["params"].get("model", "gpt-6.2-sol")
        send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "codex-th-1"}, "model": model}})
    elif method == "turn/start":
        tid = f"turn-{rid}"
        send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": tid}}})
        text = msg["params"]["input"][0]["text"]
        m = re.search(r"`([^`]+obligation judge[^`]+)`", text)
        assert m, text
        round_num += 1
        base = m.group(1)
        if round_num == 1:
            cmd = base.replace("<true|false>", "false").replace("<findings>", "needs-v2")
        else:
            cmd = base.replace("<true|false>", "true").replace("<findings>", "verified-v2").replace(" --repair author", "")
        subprocess.run(cmd, shell=True, check=True)
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-th-1", "turn": {"id": tid, "status": "completed"}}})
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

    fn call(&self, args: &[&str]) -> Output {
        let bin = env!("CARGO_BIN_EXE_hanlin");
        Command::new(bin)
            .env("HANLIN_MOCK_AGY", &self.agy)
            .env("HANLIN_MOCK_CODEX", &self.codex)
            .env("HANLIN_MOCK_MODE", &self.mode)
            .args(["--home", self.home.to_str().expect("utf8"), "--json"])
            .args(args)
            .output()
            .expect("run hanlin")
    }

    fn invoke(&self, args: &[&str]) -> Value {
        let out = self.call(args);
        assert!(out.status.success(), "stderr: {}", stderr(&out));
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn template(&self, name: &str, supplies: &[&str]) {
        let mut args = vec!["template", "set", "--name", name];
        for s in supplies {
            args.extend(["--supply", s]);
        }
        self.invoke(&args);
    }

    fn commission(&self, form: &str, cwd: &Path, tpl: &str, verify: bool) -> Output {
        let path = cwd.to_str().expect("utf8");
        let mut args = vec![
            "commission",
            "--formation",
            form,
            "--goal",
            "ship",
            "--cwd",
            path,
            "--template",
            tpl,
            "--summary",
            "work",
            "--idle",
            "5",
        ];
        if verify {
            args.push("--verify");
        }
        self.call(&args)
    }

    fn launch(&self, form: &str, tpl: &str, verify: bool) {
        assert!(
            self.commission(form, &self.work, tpl, verify)
                .status
                .success()
        );
    }

    fn wait(&self, form: &str, timeout: &str) -> Value {
        self.invoke(&[
            "wait",
            "--formation",
            form,
            "--settled",
            "--timeout",
            timeout,
        ])
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn ledger(home: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(home.join("ledger.json")).expect("read"))
        .expect("json")
}

fn stalled(view: &Value, delivery: &str, needle: &str) {
    let unknowns = view["unknowns"].as_array().expect("unknowns");
    let waiting = view["waiting"].as_array().expect("waiting");
    assert_eq!((unknowns.len(), waiting.len()), (1, 1));
    assert_eq!(unknowns[0]["delivery"], delivery);
    assert_eq!(unknowns[0]["seat"], "author");
    assert_eq!(unknowns[0]["obligation"], waiting[0]["id"]);
    assert!(
        unknowns[0]["detail"]
            .as_str()
            .expect("detail")
            .contains(needle)
    );
    assert_eq!(view["seats"][0]["active"]["lifecycle"], "stale");
    assert_eq!(view["seats"][0]["active"]["id"], unknowns[0]["binding"]);
    assert_eq!(waiting[0]["state"], "pending");
}

#[test]
fn closedloop() {
    let env = Env::new("loop");
    env.template(
        "scholar",
        &["agy:gemini-4-argon-medium", "codex:gpt-6.2-sol"],
    );
    env.launch("f-live", "scholar", true);
    thread::sleep(Duration::from_millis(300));
    env.invoke(&[
        "post",
        "--formation",
        "f-live",
        "--author",
        "coordinator",
        "--key",
        "steer-1",
        "--body",
        "keep minimal",
        "--mention",
        "author",
    ]);
    let view = env.wait("f-live", "15");
    assert!(view["waiting"].as_array().expect("waiting").is_empty());
    assert!(view["unknowns"].as_array().expect("unknowns").is_empty());
    let reviews = view["reviews"].as_array().expect("reviews");
    assert_eq!(reviews.len(), 4);
    assert_eq!(reviews.last().expect("last")["state"], "approved");
}

#[test]
fn disconnect() {
    let env = Env::new("crash");
    env.template("fragile", &["agy:gemini-4-carbon-low"]);
    env.launch("f-drop", "fragile", false);
    let view = env.wait("f-drop", "10");
    stalled(&view, "unknown", "closed");
}

#[test]
fn badcwd() {
    let env = Env::new("solo");
    let missing = env.dir.path().join("missing");
    let file = env.dir.path().join("notdir");
    fs::write(&file, "x").expect("write file");
    env.template("solo", &["agy:gemini-4-argon-medium"]);
    for (bad, msg) in [(&missing, "does not exist"), (&file, "not a directory")] {
        let out = env.commission("f-cwd", bad, "solo", false);
        assert!(!out.status.success());
        assert!(stderr(&out).contains(msg));
        assert!(
            ledger(&env.home)["obligations"]
                .as_object()
                .expect("obs")
                .is_empty()
        );
    }
    env.launch("f-cwd", "solo", false);
    let view = env.wait("f-cwd", "10");
    assert!(view["waiting"].as_array().expect("waiting").is_empty());
    assert!(view["unknowns"].as_array().expect("unknowns").is_empty());
    let reviews = view["reviews"].as_array().expect("reviews");
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0]["state"], "submitted");
    assert!(env.home.join("logs/serve-f-cwd.log").exists());
}

fn checkfail(mode: &str, form: &str, needle: &str) {
    let env = Env::new(mode);
    env.template("broken", &["agy:gemini-4-carbon-low"]);
    env.launch(form, "broken", false);
    let start = Instant::now();
    let view = env.wait(form, "10");
    assert!(start.elapsed() < Duration::from_secs(5));
    stalled(&view, "failed", needle);
    assert!(env.home.join(format!("logs/serve-{form}.log")).exists());
}

#[test]
fn initfail() {
    checkfail("initfail", "f-init", "initialize");
}

#[test]
fn promptfail() {
    checkfail("promptfail", "f-prompt", "prompt boom");
}
