use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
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
            if not os.path.exists(os.path.join(rec, "skip.decide")):
                pm = re.search(r"`([^`]+post --formation [^`]+)`", txt)
                if pm: subprocess.run(pm.group(1).replace("<answer>", f"ans:{seat}"), shell=True, check=True)
                dm = re.search(r"`([^`]+obligation submit[^`]+)`", txt)
                if dm: subprocess.run(dm.group(1).replace("<concise-answer>", f"ans:{seat}"), shell=True, check=True)
            subprocess.run(sub, shell=True, check=True); pending = None
            send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}}); continue
        if seat in hold.split(","):
            sub = re.search(r"`([^`]+obligation submit[^`]+)`", txt).group(1).replace("<concise-result-or-path>", f"art:{seat}")
            pending, hold = (rid, sub), ""; touch(f"{seat}.started"); continue
        if os.path.exists(os.path.join(rec, "skip.decide")):
            send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}}); continue
        pm = re.search(r"`([^`]+post --formation [^`]+)`", txt)
        if ("- Duty: Decide" in txt or "requiring a reply" in txt) and pm: subprocess.run(pm.group(1).replace("<answer>", f"ans:{seat}"), shell=True, check=True)
        sub = re.search(r"`([^`]+obligation submit[^`]+)`", txt).group(1).replace("<concise-result-or-path>", "art:reply").replace("<concise-answer>", "ans:self")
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

    fn cmd(&self, line: &str, hold: &str) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        c.env("HANLIN_MOCK_AGY", self.0.path().join("agy.py"))
            .env("HANLIN_MOCK_CODEX", self.0.path().join("codex.py"))
            .env("HANLIN_TEST_REC", &self.3);
        if !hold.is_empty() {
            c.env("HANLIN_MOCK_HOLD", hold);
        }
        let line = line.replace("CWD", self.2.to_str().expect("utf8"));
        c.args(["--home", self.1.to_str().expect("utf8"), "--json"])
            .args(line.split('|'));
        c
    }
    fn run(&self, line: &str) -> Value {
        let out = self.cmd(line, "").output().expect("run");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }
    fn deny(&self, line: &str, needle: &str) {
        let out = self.cmd(line, "").output().expect("run");
        assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains(needle));
    }
    fn wait(&self, form: &str) -> Value {
        self.run(&format!("wait|--formation|{form}|--settled|--timeout|15"))
    }
    fn count(&self, name: &str) -> usize {
        fs::read_to_string(self.3.join(name))
            .map(|r| r.lines().count())
            .unwrap_or(0)
    }
    fn sessions(&self) -> Vec<String> {
        fs::read_to_string(self.3.join("sessions.log"))
            .unwrap_or_default()
            .lines()
            .map(|l| {
                serde_json::from_str::<Value>(l).expect("j")["method"]
                    .as_str()
                    .expect("m")
                    .to_owned()
            })
            .collect()
    }
    fn answered(&self, form: &str, seat: &str) -> bool {
        let body = format!("ans:{seat}");
        let posts = &self.run(&format!("inbox|--formation|{form}|--reader|coordinator"))["posts"];
        let idle = self.run(&format!("status|--formation|{form}"))["seats"]
            .as_array()
            .expect("s")
            .iter()
            .any(|s| s["seat"] == seat && s["active"]["activity"] == "idle");
        idle && posts
            .as_array()
            .expect("p")
            .iter()
            .any(|p| p["author"] == seat && p["body"] == body)
    }
}

fn until<F: FnMut() -> bool>(mut pred: F) {
    let start = Instant::now();
    while !pred() {
        assert!(start.elapsed() < Duration::from_secs(10), "timeout");
        thread::sleep(Duration::from_millis(25));
    }
}

fn len(v: &Value, k: &str) -> usize {
    v[k].as_array().expect(k).len()
}

#[test]
fn idlewake() {
    let env = Env::new();
    env.run(
        "template|set|--name|scholar|--supply|agy:gemini-4-argon-medium|--supply|codex:gpt-6.2-sol",
    );
    env.run("commission|--formation|f-idle|--goal|ship|--cwd|CWD|--template|scholar|--verify|--summary|build|--idle|1");
    assert_eq!(env.wait("f-idle")["status"], "open");
    until(|| env.run("serve|--formation|f-idle|--cwd|CWD|--template|scholar|--idle|0") == true);
    assert_eq!((env.count("prompts.log"), env.count("verify.log")), (1, 1));
    assert_eq!(env.sessions(), vec!["session/new"]);

    let q = "post|--formation|f-idle|--author|coordinator|--key|followup-1|--body|which test?|--mention|author|--reply";
    let p1 = env.run(q);
    let after = env.wait("f-idle");
    assert_eq!((env.count("prompts.log"), env.count("verify.log")), (2, 1));
    assert_eq!(env.sessions(), vec!["session/new", "session/load"]);
    assert_eq!(len(&after, "reviews"), 3);
    assert_eq!(after["reviews"][2]["duty"], "decide");
    assert_eq!(after["reviews"][2]["state"], "submitted");
    assert!(env.answered("f-idle", "author"));

    let dup = env.run(q);
    assert_eq!((&dup["id"], &dup["sequence"]), (&p1["id"], &p1["sequence"]));
    thread::sleep(Duration::from_millis(200));
    assert_eq!(env.count("prompts.log"), 2);
    assert_eq!(len(&env.run("status|--formation|f-idle"), "reviews"), 3);

    env.run("template|set|--name|solo|--supply|agy:gemini-4-argon-medium");
    env.run("commission|--formation|f-res|--goal|res|--cwd|CWD|--template|solo|--summary|fast|--idle|10");
    let res1 = env.wait("f-res");
    assert_eq!(res1["status"], "open");
    assert_eq!(len(&res1, "reviews"), 1);
    assert_eq!(
        env.run("serve|--formation|f-res|--cwd|CWD|--template|solo|--idle|0"),
        false
    );
    env.run(
        "post|--formation|f-res|--author|coordinator|--key|res-1|--body|q|--mention|author|--reply",
    );
    let res2 = env.wait("f-res");
    assert!(env.answered("f-res", "author"));
    assert_eq!((len(&res2, "reviews"), env.count("prompts.log")), (2, 4));
    assert_eq!(
        env.sessions(),
        vec!["session/new", "session/load", "session/new"]
    );
}

#[test]
fn busysteer() {
    let env = Env::new();
    env.run("template|set|--name|solo|--supply|agy:gemini-4-argon-medium");
    for s in ["alpha", "beta"] {
        assert!(env.cmd(&format!("commission|--formation|f-busy|--goal|ship|--cwd|CWD|--template|solo|--seat|{s}|--summary|work|--idle|5"), "alpha,beta").output().expect("comm").status.success());
    }
    until(|| env.3.join("alpha.started").exists() && env.3.join("beta.started").exists());
    let q = "post|--formation|f-busy|--author|coordinator|--key|followup-busy|--body|which test?|--mention|alpha|--mention|beta|--reply";
    let (p1, p2) = (env.run(q), env.run(q));
    assert_eq!((&p1["id"], &p1["sequence"]), (&p2["id"], &p2["sequence"]));
    until(|| env.3.join("alpha.steer").exists() && env.3.join("beta.steer").exists());
    let mid = env.run("status|--formation|f-busy");
    assert_eq!(len(&mid, "waiting"), 4);
    let bid = mid["seats"][0]["active"]["id"].as_u64().expect("bid");
    env.run(&format!("post|--formation|f-busy|--author|alpha|--binding|{bid}|--key|self-pas|--body|note|--mention|alpha"));
    env.run(&format!("post|--formation|f-busy|--author|alpha|--binding|{bid}|--key|self-rep|--body|selfq?|--mention|alpha|--reply"));
    assert_eq!(len(&env.run("status|--formation|f-busy"), "waiting"), 5);
    fs::write(env.3.join("gate.release"), "go").expect("release");
    let done = env.wait("f-busy");
    assert_eq!((len(&done, "waiting"), len(&done, "reviews")), (0, 5));
    assert_eq!(env.count("prompts.log"), 5);
    assert!(env.answered("f-busy", "alpha") && env.answered("f-busy", "beta"));

    let e2 = Env::new();
    e2.run("template|set|--name|solo|--supply|agy:gemini-4-argon-medium");
    fs::write(e2.3.join("skip.decide"), "1").expect("skip");
    assert!(e2.cmd("commission|--formation|f-miss|--goal|ship|--cwd|CWD|--template|solo|--summary|work|--idle|5", "author").output().expect("comm").status.success());
    until(|| e2.3.join("author.started").exists());
    e2.run("post|--formation|f-miss|--author|coordinator|--key|q-miss|--body|q|--mention|author|--reply");
    until(|| e2.3.join("author.steer").exists());
    let mid = e2.run("status|--formation|f-miss");
    assert_eq!(len(&mid, "waiting"), 2);
    assert!(
        mid["waiting"]
            .as_array()
            .expect("w")
            .iter()
            .any(|o| o["duty"] == "decide")
    );
    fs::write(e2.3.join("gate.release"), "go").expect("release");
    let fail = e2.wait("f-miss");
    assert_eq!((len(&fail, "unknowns"), len(&fail, "waiting")), (1, 1));
    assert_eq!(fail["unknowns"][0]["delivery"], "failed");
    assert_eq!(fail["unknowns"][0]["obligation"], fail["waiting"][0]["id"]);
    assert_eq!(e2.count("prompts.log"), 3);
}

#[test]
fn quietposts() {
    let env = Env::new();
    env.run("template|set|--name|solo|--supply|agy:gemini-4-argon-medium");
    env.run("commission|--formation|f-quiet|--goal|ship|--cwd|CWD|--template|solo|--summary|work|--idle|1");
    env.wait("f-quiet");
    let bc = env.run("post|--formation|f-quiet|--author|coordinator|--key|bc-1|--body|q");
    let dup = env.run("post|--formation|f-quiet|--author|coordinator|--key|bc-1|--body|");
    assert_eq!((&dup["id"], &dup["sequence"]), (&bc["id"], &bc["sequence"]));
    env.run("post|--formation|f-quiet|--author|coordinator|--key|pm-1|--body|q|--mention|author");
    let s = env
        .cmd(
            "serve|--formation|f-quiet|--cwd|CWD|--template|solo|--idle|1",
            "",
        )
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("s");
    assert!(s.success());
    assert_eq!(
        len(
            &env.run("inbox|--formation|f-quiet|--reader|author|--ack"),
            "posts"
        ),
        2
    );
    let st = env.run("status|--formation|f-quiet");
    assert_eq!((st["sequence"].as_u64(), len(&st, "reviews")), (Some(2), 1));
    assert_eq!((len(&st, "waiting"), env.count("prompts.log")), (0, 1));

    let p = "post|--formation|f-quiet|--author|coordinator|--body|q";
    for (k, f, e) in [
        ("b1", "", "input:"),
        ("b2", "|--mention|coordinator", "input:"),
        ("b3", "|--mention|ghost", "missing:"),
    ] {
        env.deny(&format!("{p}|--key|{k}{f}|--reply"), e);
    }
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
}
