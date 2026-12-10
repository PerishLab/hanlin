mod block;
#[cfg(windows)]
mod job;

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

const AGY: &str = r#"import json, os, re, subprocess, sys
mode, pending, turn = os.environ.get("HANLIN_MOCK_MODE", "loop"), None, 0
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize":
        if mode == "initfail": send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "init boom"}}); continue
        send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"):
        if mode == "permopen": send({"jsonrpc": "2.0", "id": 99, "method": "session/request_permission", "params": {}}); continue
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "agy-sess-1"}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        if mode == "crash": sys.exit(1)
        if mode == "perm": send({"jsonrpc": "2.0", "id": 99, "method": "session/request_permission", "params": {}}); continue
        if mode == "promptfail": send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32001, "message": "prompt boom"}}); continue
        if mode == "quiet": send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}}); continue
        text = m["params"]["prompt"][0]["text"]
        if pending is not None:
            old_id, cmd = pending
            send({"jsonrpc": "2.0", "id": old_id, "result": {"stopReason": "end_turn"}})
            subprocess.run(cmd, shell=True, check=True); pending = None
            send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}}); continue
        jm = re.search(r"`([^`]+obligation judge[^`]+)`", text)
        if jm:
            cmd = re.sub(r" --repair \S+", "", jm.group(1).replace("<true|false>", "true").replace("<findings>", "ok"))
            subprocess.run(cmd, shell=True, check=True); send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}}); continue
        cm = re.search(r"`([^`]+obligation submit[^`]+)`", text); assert cm, text
        turn += 1; art = "artifact:v1" if turn == 1 else "artifact:v2"
        cmd = cm.group(1).replace("<concise-result-or-path>", art)
        if mode == "loop" and turn == 1: pending = (rid, cmd)
        else: subprocess.run(cmd, shell=True, check=True); send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

const CODEX: &str = r#"import json, os, re, subprocess, sys
round_num = 0
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}})
    elif method_match := (meth in ("thread/start", "thread/resume")):
        res = {"thread": {"id": "codex-th-1"}}
        if os.environ.get("HANLIN_MOCK_NOMODEL") != "1": res["model"] = m["params"].get("model", "gpt-6.2-sol")
        send({"jsonrpc": "2.0", "id": rid, "result": res})
    elif meth == "turn/start":
        tid = f"turn-{rid}"; send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": tid}}})
        text = m["params"]["input"][0]["text"]
        jm = re.search(r"`([^`]+obligation judge[^`]+)`", text)
        if jm:
            base = jm.group(1)
            if round_num == 0 and os.environ.get("HANLIN_MOCK_MODE") == "loop":
                cmd = base.replace("<true|false>", "false").replace("<findings>", "needs-v2")
            else:
                cmd = re.sub(r" --repair \S+", "", base.replace("<true|false>", "true").replace("<findings>", "verified-v2"))
            round_num += 1
        else:
            cm = re.search(r"`([^`]+obligation submit[^`]+)`", text); assert cm, text
            cmd = cm.group(1).replace("<concise-result-or-path>", "artifact:codex")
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

    fn cmd(&self, line: &str) -> Command {
        let line = line.replace("CWD", self.work.to_str().expect("utf8"));
        let mut c = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        c.env_remove("HANLIN_DEPTH")
            .env("HANLIN_MOCK_AGY", &self.agy)
            .env("HANLIN_MOCK_CODEX", &self.codex)
            .env("HANLIN_MOCK_MODE", &self.mode)
            .args(["--home", self.home.to_str().expect("utf8"), "--json"])
            .args(line.split('|'));
        c
    }

    fn run(&self, line: &str) -> Value {
        let out = self.cmd(line).output().expect("run");
        assert!(out.status.success(), "stderr: {}", stderr(&out));
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn template(&self, name: &str, supplies: &[&str]) {
        let tail = supplies
            .iter()
            .map(|s| format!("--supply|{s}"))
            .collect::<Vec<_>>()
            .join("|");
        self.run(&format!("template|set|--name|{name}|{tail}"));
    }

    fn commission(&self, form: &str, cwd: &Path, tpl: &str, verify: bool) -> Output {
        let path = cwd.to_str().expect("utf8");
        let extra = if verify { "|--verify" } else { "" };
        self.cmd(&format!("commission|--tier|standard|--formation|{form}|--goal|ship|--cwd|{path}|--template|{tpl}|--summary|work|--idle|5{extra}")).output().expect("run")
    }

    fn launch(&self, form: &str, tpl: &str, verify: bool) {
        let out = self.commission(form, &self.work, tpl, verify);
        assert!(out.status.success(), "{}", stderr(&out));
    }

    fn wait(&self, form: &str, timeout: &str) -> Value {
        let line = format!("wait|--formation|{form}|--settled|--timeout|{timeout}");
        self.run(&line)
    }

    #[rustfmt::skip]
    fn linger(&self, form: &str) {
        let start = Instant::now();
        let mut child = self.cmd(&format!("serve|--formation|{form}|--cwd|CWD|--template|solo|--idle|1")).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().expect("spawn");
        let status = loop {
            if let Some(status) = child.try_wait().expect("wait") { break status; }
            assert!(start.elapsed() < Duration::from_secs(8));
            thread::sleep(Duration::from_millis(50));
        };
        assert!(status.success());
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
    let u = view["unknowns"].as_array().expect("unknowns");
    let w = view["waiting"].as_array().expect("waiting");
    assert_eq!((u.len(), w.len()), (1, 1));
    assert!(u[0]["delivery"] == delivery && u[0]["seat"] == "author");
    assert!(
        u[0]["obligation"] == w[0]["id"] && u[0]["detail"].as_str().expect("d").contains(needle)
    );
    assert!(view["seats"][0]["active"]["lifecycle"] == "stale" && w[0]["state"] == "pending");
    assert_eq!(view["seats"][0]["active"]["id"], u[0]["binding"]);
}

#[test]
fn lifecycle() {
    let env = Env::new("loop");
    env.template(
        "scholar",
        &["agy:gemini-4-argon-medium", "codex:gpt-6.2-sol"],
    );
    env.launch("f-live", "scholar", true);
    thread::sleep(Duration::from_millis(300));
    env.run("post|--formation|f-live|--author|coordinator|--key|steer-1|--body|keep minimal|--mention|author");
    let view = env.wait("f-live", "15");
    assert!(
        view["waiting"].as_array().expect("w").is_empty()
            && view["unknowns"].as_array().expect("u").is_empty()
    );
    let reviews = view["reviews"].as_array().expect("reviews");
    assert!(reviews.len() == 4 && reviews.last().expect("last")["state"] == "approved");
}

#[test]
fn disconnect() {
    let env = Env::new("crash");
    env.template("fragile", &["agy:gemini-4-carbon-low"]);
    env.launch("f-drop", "fragile", false);
    stalled(&env.wait("f-drop", "10"), "unknown", "closed");
}

#[test]
fn badcwd() {
    let env = Env::new("solo");
    let (missing, file) = (
        env.dir.path().join("missing"),
        env.dir.path().join("notdir"),
    );
    fs::write(&file, "x").expect("write file");
    env.template("solo", &["agy:gemini-4-argon-medium"]);
    for (bad, msg) in [(&missing, "does not exist"), (&file, "not a directory")] {
        let out = env.commission("f-cwd", bad, "solo", false);
        assert!(!out.status.success() && stderr(&out).contains(msg));
        assert!(
            ledger(&env.home)["obligations"]
                .as_object()
                .expect("o")
                .is_empty()
        );
    }
    env.launch("f-cwd", "solo", false);
    let view = env.wait("f-cwd", "10");
    assert!(
        view["waiting"].as_array().expect("w").is_empty()
            && view["unknowns"].as_array().expect("u").is_empty()
    );
    let reviews = view["reviews"].as_array().expect("reviews");
    assert!(reviews.len() == 1 && reviews[0]["state"] == "submitted");
    assert!(env.home.join("logs/serve-f-cwd.log").exists());
}

#[test]
fn faults() {
    for (mode, form, needle) in [
        ("initfail", "f-init", "initialize"),
        ("promptfail", "f-prompt", "prompt boom"),
    ] {
        let env = Env::new(mode);
        env.template("broken", &["agy:gemini-4-carbon-low"]);
        env.launch(form, "broken", false);
        let start = Instant::now();
        let view = env.wait(form, "10");
        assert!(start.elapsed() < Duration::from_secs(5));
        stalled(&view, "failed", needle);
        assert!(env.home.join(format!("logs/serve-{form}.log")).exists());
    }
}

#[test]
fn distinctverify() {
    let env = Env::new("solo");
    env.template("mono", &["agy:gemini-4-argon-medium"]);
    env.template("dual", &["agy:gemini-4-argon-medium", "codex:gpt-6.2-sol"]);
    let bad = env.cmd("commission|--tier|standard|--formation|f-no|--goal|g|--cwd|CWD|--template|mono|--summary|w|--verify|--distinct").output().expect("r");
    assert!(!bad.status.success() && stderr(&bad).contains("no distinct-vendor healthy candidate"));
    env.launch("f-mono", "mono", true);
    let vm = env.wait("f-mono", "10");
    assert!(vm["closable"] == true && vm["awaiting"].as_array().expect("a").is_empty());
    let ms = vm["seats"].as_array().expect("s");
    assert!(ms.iter().all(|s| s["active"]["snapshot"]["vendor"] == "agy"
        && s["active"]["snapshot"]["confirmed"].is_null()));
    let ok = env.cmd("commission|--tier|standard|--formation|f-dual|--goal|g|--cwd|CWD|--template|dual|--summary|w|--verify|--distinct|--idle|5").env("HANLIN_MOCK_NOMODEL", "1").output().expect("r");
    assert!(ok.status.success(), "{}", stderr(&ok));
    let vd = env.wait("f-dual", "10");
    let seats = vd["seats"].as_array().expect("s");
    assert_ne!(
        seats[0]["active"]["snapshot"]["vendor"],
        seats[1]["active"]["snapshot"]["vendor"]
    );
    assert!(
        seats
            .iter()
            .all(|s| s["active"]["snapshot"]["confirmed"].is_null())
    );
    env.run("formation|create|--id|f-pre|--goal|g|--seat|author:author|--seat|verifier:verifier");
    env.run(
        "seat|bind|--tier|standard|--formation|f-pre|--seat|verifier|--worker|wv|--template|dual|--entry|agy-acp",
    );
    let pre = env.cmd("commission|--tier|standard|--formation|f-pre|--goal|g|--cwd|CWD|--template|dual|--summary|w|--verify|--distinct|--idle|5").output().expect("r");
    assert!(pre.status.success(), "{}", stderr(&pre));
    let vp = env.wait("f-pre", "10");
    assert!(
        vp["unknowns"].as_array().expect("u").is_empty()
            && vp["waiting"].as_array().expect("w").is_empty()
    );
    assert_eq!(vp["closable"], true);
    let revs = vp["reviews"].as_array().expect("r");
    assert!(revs.len() == 2 && revs.iter().all(|r| r["state"] == "approved"));
    let ps = vp["seats"].as_array().expect("s");
    assert_ne!(
        ps[0]["active"]["snapshot"]["vendor"],
        ps[1]["active"]["snapshot"]["vendor"]
    );
    env.run("formation|create|--id|f-same|--goal|g|--seat|author:author|--seat|verifier:verifier");
    env.run("seat|bind|--tier|standard|--formation|f-same|--seat|author|--worker|wa|--template|dual|--pin|agy:gemini-4-argon-medium|--entry|agy-acp");
    env.run("seat|bind|--tier|standard|--formation|f-same|--seat|verifier|--worker|wv|--template|dual|--pin|agy:gemini-4-argon-medium|--entry|agy-acp");
    let same = env.cmd("commission|--tier|standard|--formation|f-same|--seat|beta|--goal|g|--cwd|CWD|--template|dual|--summary|w|--verify|--distinct").output().expect("r");
    assert!(!same.status.success() && stderr(&same).contains("policy:"));
}

#[test]
fn inheritauth() {
    for (mode, form) in [("perm", "f-perm"), ("permopen", "f-perm-open")] {
        let env = Env::new(mode);
        env.run("template|set|--name|guarded|--supply|agy:gemini-4-argon-medium|--policy|inherit");
        let start = Instant::now();
        env.launch(form, "guarded", false);
        let view = env.wait(form, "10");
        assert!(start.elapsed() < Duration::from_secs(5));
        stalled(&view, "auth", "inherit policy");
        assert_eq!(view["seats"][0]["active"]["snapshot"]["policy"], "inherit");
    }
}

#[test]
#[rustfmt::skip]
fn idle() {
    let env = Env::new("quiet");
    env.template("solo", &["agy:gemini-4-argon-medium"]);
    env.run("formation|create|--id|f-quiet|--goal|g|--seat|author:author");
    env.run("obligation|assign|--formation|f-quiet|--seat|author|--duty|implement|--summary|w");
    env.linger("f-quiet");
    let book = ledger(&env.home);
    assert!(book["obligations"].as_object().expect("o").values().any(|o| o["state"] == "pending"));
}

#[test]
fn reclaim() {
    let env = Env::new("solo");
    env.template("solo", &["agy:gemini-4-argon-medium"]);
    env.run("formation|create|--id|f-lock|--goal|g|--seat|author:author");
    env.linger("f-lock");
    let lock = env.home.join("serve-f-lock.lock");
    assert!(lock.exists());
    env.run("formation|close|--id|f-lock");
    assert!(!lock.exists());
}
