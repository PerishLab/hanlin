use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

const AGY: &str = r#"import json, os, re, subprocess, sys, time
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def touch(n): open(n + ".t", "w").write("ok"); os.replace(n + ".t", n)
seat = "unknown"
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"):
        sm = re.search(r"seat `([^`]+)`", m.get("params", {}).get("_meta", {}).get("antigravity", {}).get("systemPrompt", {}).get("append", ""))
        if sm: seat = sm.group(1)
        if seat == "beta" and os.path.exists("hold.beta"):
            touch("beta.handshake")
            while os.path.exists("hold.beta"): time.sleep(0.02)
        if seat == "beta" and not os.path.exists("gate.betaok"): send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "beta boom"}}); continue
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": f"agy-{seat}-1"}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        text = m["params"]["prompt"][0]["text"]
        sm = re.search(r"assigned to seat `([^`]+)`", text)
        if sm: seat = sm.group(1)
        cm = re.search(r"`([^`]+obligation submit[^`]+)`", text)
        if not cm: send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}}); continue
        if seat == "alpha":
            send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": m["params"]["sessionId"], "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "working"}}}})
            touch("alpha.started")
            while not os.path.exists("gate.alpha"): time.sleep(0.02)
            subprocess.run(cm.group(1).replace("<concise-result-or-path>", "artifact:alpha").replace("<concise-answer>", "boundary_ok"), shell=True, check=True); touch("alpha.submitted")
            if os.path.exists("exit.alpha"): send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}}); sys.exit(0)
        elif seat in ("beta", "author"):
            subprocess.run(cm.group(1).replace("<concise-result-or-path>", f"artifact:{seat}"), shell=True, check=True); touch(f"{seat}.submitted")
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

const CODEX: &str = r#"import json, os, re, subprocess, sys, time
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def touch(n): open(n + ".t", "w").write("ok"); os.replace(n + ".t", n)
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}})
    elif meth in ("thread/start", "thread/resume"):
        if os.path.exists("hold.codex"):
            touch("codex.handshake")
            while os.path.exists("hold.codex"): time.sleep(0.02)
        if "seat `beta`" in m.get("params", {}).get("developerInstructions", "") and not os.path.exists("gate.betaok"):
            send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "beta boom"}}); continue
        send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "codex-part-1"}, "model": m["params"].get("model", "gpt-6.2-sol")}})
    elif meth == "turn/start":
        tid = f"turn-{rid}"; touch("codex.prompt"); send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": tid}}})
        text = m["params"]["input"][0]["text"]
        jm = re.search(r"`([^`]+obligation judge[^`]+)`", text)
        if jm:
            base = jm.group(1); owner = "alpha" if "--repair alpha" in base else "beta"
            subprocess.run(base.replace("<true|false>", "true").replace("<findings>", f"{owner}-ok").replace(f" --repair {owner}", ""), shell=True, check=True)
        else:
            sm = re.search(r"assigned to seat `([^`]+)`", text); seat = sm.group(1) if sm else "unknown"
            cm = re.search(r"`([^`]+obligation submit[^`]+)`", text); assert cm, text
            if seat == "alpha":
                touch("alpha.started")
                while not os.path.exists("gate.alpha"): time.sleep(0.02)
            subprocess.run(cm.group(1).replace("<concise-result-or-path>", f"artifact:{seat}"), shell=True, check=True); touch(f"{seat}.submitted")
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-part-1", "turn": {"id": tid, "status": "completed"}}})
"#;

struct Env {
    #[expect(dead_code)]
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

    fn cmd(&self, line: &str) -> Command {
        let line = line.replace("CWD", self.work.to_str().expect("utf8"));
        let args: Vec<&str> = line.split('|').collect();
        let mut out = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        out.env_remove("HANLIN_DEPTH")
            .env("HANLIN_MOCK_AGY", &self.agy)
            .env("HANLIN_MOCK_CODEX", &self.codex)
            .args(["--home", self.home.to_str().expect("utf8"), "--json"])
            .args(args);
        out
    }

    fn raw(&self, line: &str) -> Output {
        self.cmd(line).output().expect("run hanlin")
    }

    fn spawn(&self, line: &str) -> Child {
        self.cmd(line)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn")
    }

    fn run(&self, line: &str) -> Value {
        let out = self.raw(line);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn dual(&self, name: &str) {
        self.run(&format!("template|set|--name|{name}|--supply|agy:gemini-4-argon-medium|--supply|codex:gpt-6.2-sol"));
    }

    fn id(&self, line: &str) -> u64 {
        self.run(line)["id"].as_u64().expect("id")
    }

    fn commission(&self, form: &str, seat: &str, summary: &str) {
        self.run(&format!("commission|--tier|standard|--formation|{form}|--goal|recover live seat|--no-observer|--cwd|CWD|--template|scholar|--seat|{seat}|--verify|--summary|{summary}|--idle|10"));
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
    env.dual("scholar");
    env.commission("f-part", "alpha", "task a");
    env.commission("f-part", "beta", "task b");
    until(|| env.work.join("alpha.started").exists());
    let halted = env.wait("f-part");
    let u = halted["unknowns"].as_array().expect("u");
    assert_eq!((u.len(), u[0]["seat"].as_str()), (1, Some("beta")));
    let broken = binding(&halted, "beta");
    fs::write(env.work.join("gate.betaok"), "go").expect("gate betaok");
    env.run("seat|revoke|--formation|f-part|--seat|beta");
    let srv = env.run("serve|--formation|f-part|--cwd|CWD|--template|scholar|--idle|10");
    assert_eq!(srv, false);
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
    let seats = done["seats"].as_array().expect("seats");
    assert!(seats.iter().all(|s| s["active"]["activity"] == "idle"));
}

#[test]
fn boundary() {
    let env = Env::new();
    env.run("template|set|--name|solo|--supply|agy:gemini-4-argon-medium");
    fs::write(env.work.join("gate.betaok"), "ok").expect("betaok");
    fs::write(env.work.join("hold.beta"), "1").expect("holdbeta");
    env.run("commission|--tier|standard|--formation|f-bound|--goal|bound|--cwd|CWD|--template|solo|--seat|alpha|--summary|a|--idle|10");
    until(|| {
        env.work.join("alpha.started").exists()
            && env.status("f-bound")["seats"][0]["active"]["activity"] == "running"
    });
    env.run("commission|--tier|standard|--formation|f-bound|--goal|bound|--cwd|CWD|--template|solo|--seat|beta|--summary|b|--idle|10");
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
    let posts = inbox["posts"].as_array().expect("p");
    let ok = posts
        .iter()
        .any(|p| p["author"] == "alpha" && p["body"] == "boundary_ok");
    assert!(ok);
}

fn collaborate(env: &Env, form: &str) -> u64 {
    let mk = format!(
        "formation|create|--id|{form}|--goal|u|--seat|author:author|--seat|verifier:verifier"
    );
    env.run(&mk);
    let bid = env.id(&format!("seat|bind|--tier|standard|--formation|{form}|--seat|author|--worker|wa|--template|dual|--entry|agy-acp|--distinct"));
    env.run(&format!("seat|bind|--tier|standard|--formation|{form}|--seat|verifier|--worker|wv|--template|dual|--entry|codex-app|--distinct"));
    bid
}

#[test]
fn unhealthyreuse() {
    let env = Env::new();
    ["dual", "dual2"].into_iter().for_each(|d| env.dual(d));
    collaborate(&env, "f-unh");
    env.run("template|health|--name|dual|--vendor|codex|--healthy|false");
    let idem = env.raw("seat|bind|--tier|standard|--formation|f-unh|--seat|verifier|--worker|wv|--template|dual2|--entry|codex-app|--distinct");
    assert!(!idem.status.success() && String::from_utf8_lossy(&idem.stderr).contains("policy:"));
    env.run("obligation|assign|--formation|f-unh|--seat|author|--duty|implement|--summary|w");
    let srv = env.raw("serve|--formation|f-unh|--cwd|CWD|--template|dual|--idle|1");
    assert!(!srv.status.success() && String::from_utf8_lossy(&srv.stderr).contains("policy:"));
    assert!(!env.work.join("codex.prompt").exists());
    let st = env.status("f-unh");
    let revs = st["reviews"].as_array().expect("r");
    assert!(st["closable"] == false && revs.len() == 1 && revs[0]["state"] == "submitted");
}

fn provision(env: &Env, form: &str) {
    env.dual("dual");
    let bid = collaborate(env, form);
    let oid = env.id(&format!(
        "obligation|assign|--formation|{form}|--seat|author|--duty|implement|--summary|w"
    ));
    env.run(&format!(
        "obligation|submit|--obligation|{oid}|--binding|{bid}|--artifact|art:pend"
    ));
    env.run(&format!("obligation|assign|--formation|{form}|--seat|verifier|--duty|verify|--against|{oid}|--summary|check"));
}

fn refused(env: &Env, form: &str, srv: &Output) {
    assert!(!srv.status.success() && String::from_utf8_lossy(&srv.stderr).contains("policy:"));
    assert!(!env.work.join("codex.prompt").exists());
    let st = env.status(form);
    assert!(st["closable"] == false && st["waiting"].as_array().expect("w").len() == 1);
    assert!(st["waiting"][0]["duty"] == "verify" && st["reviews"][0]["state"] == "submitted");
    assert_eq!(st["seats"][1]["active"]["inflight"], Value::Array(vec![]));
    assert_eq!(st["unknowns"][0]["delivery"], "failed");
    assert_eq!(st["unknowns"][0]["seat"], "verifier");
}

#[test]
fn promotion() {
    let env = Env::new();
    provision(&env, "f-pend");
    env.run("template|health|--name|dual|--vendor|codex|--healthy|false");
    let srv = env.raw("serve|--formation|f-pend|--cwd|CWD|--template|dual|--idle|1");
    refused(&env, "f-pend", &srv);
}

#[test]
fn admission() {
    let env = Env::new();
    provision(&env, "f-gate");
    fs::write(env.work.join("hold.codex"), "1").expect("hold codex");
    let child = env.spawn("serve|--formation|f-gate|--cwd|CWD|--template|dual|--idle|1");
    until(|| env.work.join("codex.handshake").exists());
    env.run("template|health|--name|dual|--vendor|codex|--healthy|false");
    fs::remove_file(env.work.join("hold.codex")).expect("unhold codex");
    let srv = child.wait_with_output().expect("wait serve");
    refused(&env, "f-gate", &srv);
}
