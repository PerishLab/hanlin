use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

const AGY: &str = r#"import json, os, re, subprocess, sys, time
rec = os.environ["HANLIN_TEST_REC"]
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def touch(n): p = os.path.join(rec, n); open(p + ".t", "w").write("ok"); os.replace(p + ".t", p)
def log(n, d): open(os.path.join(rec, n), "a").write(json.dumps(d) + "\n")
hold, seat, pending = os.environ.get("HANLIN_MOCK_HOLD", ""), "author", None
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"):
        sm = re.search(r"seat `([^`]+)`", m.get("params", {}).get("_meta", {}).get("antigravity", {}).get("systemPrompt", {}).get("append", ""))
        if sm: seat = sm.group(1)
        log("sessions.log", {"method": meth, "seat": seat}); send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": f"agy-{seat}"}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        txt = m["params"]["prompt"][0]["text"]; log("prompts.log", {"seat": seat, "text": txt})
        if pending is not None:
            old, sub = pending; touch(f"{seat}.steer")
            send({"jsonrpc": "2.0", "id": old, "result": {"stopReason": "end_turn"}})
            while not os.path.exists(os.path.join(rec, "gate.release")): time.sleep(0.02)
            pm = re.search(r"`([^`]+post --formation [^`]+)`", txt)
            if pm: subprocess.run(pm.group(1).replace("<answer>", f"ans:{seat}"), shell=True, check=True)
            subprocess.run(sub, shell=True, check=True); pending = None
            send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}}); continue
        if seat in hold.split(","):
            sub = re.search(r"`([^`]+obligation submit[^`]+)`", txt).group(1).replace("<concise-result-or-path>", f"art:{seat}")
            if os.environ.get("HANLIN_MOCK_RELEASE") == "1":
                touch(f"{seat}.started")
                while not os.path.exists(os.path.join(rec, "gate.release")): time.sleep(0.02)
                subprocess.run(sub, shell=True, check=True)
                send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}}); continue
            pending = (rid, sub); touch(f"{seat}.started"); continue
        pm = re.search(r"`([^`]+post --formation [^`]+)`", txt)
        if "- Duty: Decide" in txt and pm: subprocess.run(pm.group(1).replace("<answer>", f"ans:{seat}"), shell=True, check=True)
        sub = re.search(r"`([^`]+obligation submit[^`]+)`", txt).group(1).replace("<concise-result-or-path>", "art:reply")
        subprocess.run(sub, shell=True, check=True); send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

const CODEX: &str = r#"import json, os, re, subprocess, sys
rec = os.environ["HANLIN_TEST_REC"]
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}})
    elif meth in ("thread/start", "thread/resume"): send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "codex-reply-1"}, "model": m["params"].get("model", "gpt-6.2-sol")}})
    elif meth == "turn/start":
        tid = f"turn-{rid}"; send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": tid}}})
        open(os.path.join(rec, "verify.log"), "a").write("judge\n")
        cmd = re.search(r"`([^`]+obligation judge[^`]+)`", m["params"]["input"][0]["text"]).group(1).replace("<true|false>", "true").replace("<findings>", "ok").replace(" --repair author", "")
        subprocess.run(cmd, shell=True, check=True)
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-reply-1", "turn": {"id": tid, "status": "completed"}}})
"#;

struct Env(TempDir, PathBuf, PathBuf, PathBuf);

impl Env {
    fn new() -> Self {
        let dir = tempdir().expect("tempdir");
        for d in ["work", "rec"] {
            fs::create_dir_all(dir.path().join(d)).expect(d);
        }
        for (n, b) in [("agy.py", AGY), ("codex.py", CODEX)] {
            fs::write(dir.path().join(n), b).expect(n);
        }
        let p = dir.path().to_path_buf();
        Self(dir, p.join("state"), p.join("work"), p.join("rec"))
    }

    fn cmd(&self, line: &str, hold: &str, rel: bool) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        c.env("HANLIN_MOCK_AGY", self.0.path().join("agy.py"))
            .env("HANLIN_MOCK_CODEX", self.0.path().join("codex.py"))
            .env("HANLIN_TEST_REC", &self.3);
        if !hold.is_empty() {
            c.env("HANLIN_MOCK_HOLD", hold);
        }
        if rel {
            c.env("HANLIN_MOCK_RELEASE", "1");
        }
        let line = line.replace("CWD", self.2.to_str().expect("utf8"));
        c.args(["--home", self.1.to_str().expect("utf8"), "--json"])
            .args(line.split('|'));
        c
    }

    fn call(&self, line: &str) -> Output {
        self.cmd(line, "", false).output().expect("run")
    }

    fn run(&self, line: &str) -> Value {
        let out = self.call(line);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn deny(&self, line: &str, needle: &str) {
        let out = self.call(line);
        assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains(needle));
    }

    fn wait(&self, form: &str) -> Value {
        self.run(&format!("wait|--formation|{form}|--settled|--timeout|15"))
    }

    fn status(&self, form: &str) -> Value {
        self.run(&format!("status|--formation|{form}"))
    }

    fn post(&self, form: &str, key: &str, extra: &str) -> Value {
        let cmd =
            format!("post|--formation|{form}|--author|coordinator|--key|{key}|--body|q|{extra}");
        self.run(cmd.trim_end_matches('|'))
    }

    fn count(&self, name: &str) -> usize {
        fs::read_to_string(self.3.join(name))
            .map(|r| r.lines().count())
            .unwrap_or(0)
    }

    fn sessions(&self) -> Vec<String> {
        let raw = fs::read_to_string(self.3.join("sessions.log")).unwrap_or_default();
        raw.lines()
            .map(|l| {
                serde_json::from_str::<Value>(l).expect("j")["method"]
                    .as_str()
                    .expect("m")
                    .to_owned()
            })
            .collect()
    }

    fn hasanswer(&self, form: &str, seat: &str) -> bool {
        let body = format!("ans:{seat}");
        let inbox = self.run(&format!("inbox|--formation|{form}|--reader|coordinator"));
        inbox["posts"]
            .as_array()
            .expect("p")
            .iter()
            .any(|p| p["author"] == seat && p["body"] == body)
    }
    fn isidle(&self, form: &str, seat: &str) -> bool {
        self.status(form)["seats"]
            .as_array()
            .expect("s")
            .iter()
            .any(|s| s["seat"] == seat && s["active"]["activity"] == "idle")
    }
}

fn until<F: FnMut() -> bool>(mut pred: F) {
    let start = Instant::now();
    while !pred() {
        assert!(start.elapsed() < Duration::from_secs(10), "timeout");
        thread::sleep(Duration::from_millis(25));
    }
}

fn revlen(v: &Value) -> usize {
    v["reviews"].as_array().expect("r").len()
}

#[test]
fn idlewake() {
    let env = Env::new();
    env.run(
        "template|set|--name|scholar|--supply|agy:gemini-4-argon-medium|--supply|codex:gpt-6.2-sol",
    );
    env.run("commission|--formation|f-idle|--goal|ship|--cwd|CWD|--template|scholar|--verify|--summary|build|--idle|1");
    let settled = env.wait("f-idle");
    assert_eq!(settled["status"], "open");
    assert!(env.isidle("f-idle", "author"));
    let probe = "serve|--formation|f-idle|--cwd|CWD|--template|scholar|--idle|0";
    until(|| env.run(probe) == Value::Bool(true));
    assert_eq!((env.count("prompts.log"), env.count("verify.log")), (1, 1));
    assert_eq!(env.sessions(), vec!["session/new"]);

    let q = "post|--formation|f-idle|--author|coordinator|--key|followup-1|--body|which test?|--mention|author|--reply";
    let p1 = env.run(q);
    let after = env.wait("f-idle");
    assert_eq!((env.count("prompts.log"), env.count("verify.log")), (2, 1));
    assert_eq!(env.sessions(), vec!["session/new", "session/load"]);
    assert_eq!(
        (revlen(&after), after["reviews"][2]["duty"].as_str()),
        (3, Some("decide"))
    );
    assert_eq!(after["reviews"][2]["state"], "submitted");
    assert!(env.hasanswer("f-idle", "author"));

    let dup = env.run(q);
    assert_eq!((&dup["id"], &dup["sequence"]), (&p1["id"], &p1["sequence"]));
    thread::sleep(Duration::from_millis(200));
    assert_eq!(
        (env.count("prompts.log"), revlen(&env.status("f-idle"))),
        (2, 3)
    );

    env.run("template|set|--name|solo|--supply|agy:gemini-4-argon-medium");
    env.run("commission|--formation|f-res|--goal|res|--cwd|CWD|--template|solo|--summary|fast|--idle|10");
    let res1 = env.wait("f-res");
    assert_eq!((res1["status"].as_str(), revlen(&res1)), (Some("open"), 1));
    assert!(env.isidle("f-res", "author"));
    let locked = env.run("serve|--formation|f-res|--cwd|CWD|--template|solo|--idle|0");
    assert_eq!(locked, Value::Bool(false));
    env.post("f-res", "res-1", "--mention|author|--reply");
    let res2 = env.wait("f-res");
    assert!(env.hasanswer("f-res", "author") && env.isidle("f-res", "author"));
    assert_eq!((revlen(&res2), env.count("prompts.log")), (2, 4));
    assert_eq!(
        env.sessions(),
        vec!["session/new", "session/load", "session/new"]
    );
    let _ = env.0.path();
}

#[test]
fn busysteer() {
    let env = Env::new();
    env.run("template|set|--name|solo|--supply|agy:gemini-4-argon-medium");
    for s in ["alpha", "beta"] {
        assert!(env.cmd(&format!("commission|--formation|f-busy|--goal|ship|--cwd|CWD|--template|solo|--seat|{s}|--summary|work|--idle|5"), "alpha,beta", false).output().expect("comm").status.success());
    }
    until(|| env.3.join("alpha.started").exists() && env.3.join("beta.started").exists());
    let q = "post|--formation|f-busy|--author|coordinator|--key|followup-busy|--body|which test?|--mention|alpha|--mention|beta|--reply";
    let (p1, p2) = (env.run(q), env.run(q));
    assert_eq!((&p1["id"], &p1["sequence"]), (&p2["id"], &p2["sequence"]));
    until(|| env.3.join("alpha.steer").exists() && env.3.join("beta.steer").exists());
    let st = env.status("f-busy");
    assert_eq!(st["waiting"].as_array().expect("w").len(), 2);
    fs::write(env.3.join("gate.release"), "go").expect("release");
    let done = env.wait("f-busy");
    assert!(done["waiting"].as_array().expect("w").is_empty());
    assert_eq!((revlen(&done), env.count("prompts.log")), (2, 4));
    assert!(env.hasanswer("f-busy", "alpha") && env.hasanswer("f-busy", "beta"));
    let _ = env.0.path();
}

#[test]
fn quietposts() {
    let env = Env::new();
    env.run("template|set|--name|solo|--supply|agy:gemini-4-argon-medium");
    env.run("commission|--formation|f-quiet|--goal|ship|--cwd|CWD|--template|solo|--summary|work|--idle|1");
    env.wait("f-quiet");
    let bc = env.post("f-quiet", "bc-1", "");
    let dup = env.run("post|--formation|f-quiet|--author|coordinator|--key|bc-1|--body|");
    assert_eq!((&dup["id"], &dup["sequence"]), (&bc["id"], &bc["sequence"]));
    env.post("f-quiet", "pm-1", "--mention|author");
    let mut s = env.cmd(
        "serve|--formation|f-quiet|--cwd|CWD|--template|solo|--idle|1",
        "",
        false,
    );
    assert!(
        s.stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("s")
            .wait()
            .expect("w")
            .success()
    );
    let inbox = env.run("inbox|--formation|f-quiet|--reader|author|--ack");
    assert_eq!(inbox["posts"].as_array().expect("p").len(), 2);
    let st = env.status("f-quiet");
    assert_eq!((st["sequence"].as_u64(), revlen(&st)), (Some(2), 1));
    assert_eq!(env.count("prompts.log"), 1);
    assert!(st["waiting"].as_array().expect("w").is_empty());

    let p = "post|--formation|f-quiet|--author|coordinator|--body|q";
    env.deny(&format!("{p}|--key|b1|--reply"), "input:");
    env.deny(
        &format!("{p}|--key|b2|--mention|coordinator|--reply"),
        "input:",
    );
    env.deny(&format!("{p}|--key|b3|--mention|ghost|--reply"), "missing:");
    env.run("formation|create|--id|f-vac|--goal|vac|--seat|author:author");
    env.deny(
        "post|--formation|f-vac|--author|coordinator|--key|v1|--body|q|--mention|author|--reply",
        "input:",
    );
    env.run("formation|close|--id|f-vac");
    env.deny(
        "post|--formation|f-vac|--author|coordinator|--key|c1|--body|q|--mention|author|--reply",
        "policy:",
    );
    let _ = env.0.path();
}
