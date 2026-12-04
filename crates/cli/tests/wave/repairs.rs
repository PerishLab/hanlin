use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

const AUTHOR: &str = r#"import json, re, subprocess, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
turn = 0
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"): send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "agy-cap"}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        txt = m["params"]["prompt"][0]["text"]
        cm = re.search(r"`([^`]+obligation submit[^`]+)`", txt); assert cm, txt
        turn += 1
        cmd = cm.group(1).replace("<concise-result-or-path>", f"artifact:v{turn}")
        subprocess.run(cmd, shell=True, check=True)
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

const VERIFIER: &str = r#"import json, re, subprocess, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}})
    elif meth in ("thread/start", "thread/resume"): send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "codex-cap"}, "model": "gpt-6.2-sol"}})
    elif meth == "turn/start":
        tid = f"turn-{rid}"; send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": tid}}})
        txt = m["params"]["input"][0]["text"]
        jm = re.search(r"`([^`]+obligation judge[^`]+)`", txt); assert jm, txt
        cmd = jm.group(1).replace("<true|false>", "false").replace("<findings>", "still-broken")
        subprocess.run(cmd, shell=True, check=True)
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-cap", "turn": {"id": tid, "status": "completed"}}})
"#;

const CALLER: &str = r#"import json, os, sys
log = os.environ["HANLIN_MOCK_LOG"]
open(log, "a", encoding="utf-8").write(json.dumps({"vendor": sys.argv[1], "target": sys.argv[2], "title": sys.argv[3], "body": sys.argv[4]}) + "\n")
"#;

struct Env {
    dir: TempDir,
    home: PathBuf,
    work: PathBuf,
}

impl Env {
    fn new() -> Self {
        let dir = tempdir().expect("tempdir");
        let home = dir.path().join("state");
        let work = dir.path().join("work");
        fs::create_dir_all(&work).expect("work");
        for (name, body) in [
            ("agy.py", AUTHOR),
            ("codex.py", VERIFIER),
            ("caller.py", CALLER),
        ] {
            fs::write(dir.path().join(name), body).expect(name);
        }
        let env = Self { dir, home, work };
        env.run(
            "template|set|--name|dual|--supply|agy:gemini-4-argon-medium|--supply|codex:gpt-6.2-sol",
        );
        env
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn cmd(&self, line: &str) -> Command {
        let line = line.replace("CWD", self.work.to_str().expect("utf8"));
        let mut c = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        c.env_remove("HANLIN_DEPTH")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("HANLIN_CODEX_ENDPOINT")
            .env("CODEX_HOME", self.dir.path())
            .env("ANTIGRAVITY_CONVERSATION_ID", "conv-cap")
            .env("HANLIN_MOCK_AGY", self.path("agy.py"))
            .env("HANLIN_MOCK_CODEX", self.path("codex.py"))
            .env("HANLIN_MOCK_CALLER", self.path("caller.py"))
            .env("HANLIN_MOCK_LOG", self.path("caller.jsonl"))
            .args(["--home", self.home.to_str().expect("utf8"), "--json"])
            .args(line.split('|'));
        c
    }

    fn run(&self, line: &str) -> Value {
        let out = self.cmd(line).output().expect("run");
        assert!(out.status.success(), "stderr: {}", stderr(&out));
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn wait(&self, form: &str) -> Value {
        self.run(&format!("wait|--formation|{form}|--settled|--timeout|15"))
    }

    fn events(&self) -> Vec<Value> {
        let raw = fs::read_to_string(self.path("caller.jsonl")).unwrap_or_default();
        raw.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("event"))
            .collect()
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn ledger(home: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(home.join("ledger.json")).expect("read"))
        .expect("json")
}

fn until<F: FnMut() -> bool>(mut pred: F) {
    let start = Instant::now();
    while !pred() {
        assert!(start.elapsed() < Duration::from_secs(10), "timeout");
        thread::sleep(Duration::from_millis(40));
    }
}

#[test]
fn caploop() {
    let env = Env::new();
    env.run("commission|--tier|standard|--formation|f-cap|--goal|ship|--cwd|CWD|--template|dual|--summary|work|--verify|--repairs|3|--idle|5");
    let view = env.wait("f-cap");
    assert!(view["waiting"].as_array().expect("w").is_empty());
    assert!(view["unknowns"].as_array().expect("u").is_empty());
    assert_eq!(view["closable"], true);
    let reviews = view["reviews"].as_array().expect("reviews");
    assert_eq!(reviews.len(), 8);
    let repairs = reviews.iter().filter(|r| r["duty"] == "repair").count();
    let verifies = reviews.iter().filter(|r| r["duty"] == "verify").count();
    assert_eq!((repairs, verifies), (3, 4));
    let last = reviews
        .iter()
        .filter(|r| r["duty"] == "verify")
        .map(|r| r["id"].as_u64().expect("id"))
        .max()
        .expect("last");
    let raw = ledger(&env.home);
    let post = raw["posts"]
        .as_array()
        .expect("posts")
        .iter()
        .find(|p| p["key"] == format!("ob-{last}-escalated"))
        .expect("escalated post");
    assert_eq!(post["author"], "verifier");
    assert_eq!(post["mentions"][0], "coordinator");
    assert!(
        post["body"]
            .as_str()
            .expect("body")
            .contains(&format!("#{last}"))
    );
    until(|| {
        let evs = env.events();
        evs.iter().any(|e| {
            e["body"]
                .as_str()
                .is_some_and(|b| b.contains("Auto-repair limit (3)"))
        }) && evs
            .iter()
            .any(|e| e["title"].as_str().is_some_and(|t| t.contains("settled")))
    });
    let manual = env.run(&format!(
        "obligation|assign|--formation|f-cap|--seat|author|--duty|repair|--against|{last}|--summary|manual fix"
    ));
    assert_eq!(manual["duty"], "repair");
    assert_eq!(manual["against"], last);
}

#[test]
fn capzero() {
    let env = Env::new();
    env.run("commission|--tier|standard|--formation|f-zero|--goal|ship|--cwd|CWD|--template|dual|--summary|work|--verify|--repairs|0|--idle|5");
    let view = env.wait("f-zero");
    assert!(view["waiting"].as_array().expect("w").is_empty());
    assert_eq!(view["closable"], true);
    let reviews = view["reviews"].as_array().expect("reviews");
    assert_eq!(reviews.len(), 2);
    assert_eq!(reviews.iter().filter(|r| r["duty"] == "repair").count(), 0);
    until(|| {
        env.events().iter().any(|e| {
            e["body"]
                .as_str()
                .is_some_and(|b| b.contains("Auto-repair limit (0)"))
        })
    });
}

#[test]
fn capdefault() {
    let env = Env::new();
    env.run("commission|--tier|standard|--formation|f-one|--goal|ship|--cwd|CWD|--template|dual|--summary|work|--verify|--idle|5");
    let view = env.wait("f-one");
    assert!(view["waiting"].as_array().expect("w").is_empty());
    assert_eq!(view["closable"], true);
    let reviews = view["reviews"].as_array().expect("reviews");
    assert_eq!(reviews.len(), 4);
    assert_eq!(reviews.iter().filter(|r| r["duty"] == "repair").count(), 1);
    until(|| {
        env.events().iter().any(|e| {
            e["body"]
                .as_str()
                .is_some_and(|b| b.contains("Auto-repair limit (1)"))
        })
    });
}

#[test]
fn capcli() {
    let env = Env::new();
    let def = env.run("formation|create|--id|fc-def|--goal|g|--seat|author:author");
    assert_eq!(def["repairs"], 1);
    let zero = env.run("formation|create|--id|fc-zero|--goal|g|--seat|author:author|--repairs|0");
    assert_eq!(zero["repairs"], 0);
    let two = env.run("formation|create|--id|fc-two|--goal|g|--seat|author:author|--repairs|2");
    assert_eq!(two["repairs"], 2);

    let before = ledger(&env.home);
    let bad = env
        .cmd("commission|--tier|standard|--formation|fc-two|--seat|beta|--goal|g|--cwd|CWD|--template|dual|--summary|work|--repairs|1|--idle|5")
        .output()
        .expect("run");
    assert!(!bad.status.success());
    assert!(stderr(&bad).contains("conflict:"));
    let after = ledger(&env.home);
    assert_eq!(before["obligations"], after["obligations"]);
    assert_eq!(
        before["formations"]["fc-two"]["seats"],
        after["formations"]["fc-two"]["seats"]
    );

    env.run("commission|--tier|standard|--formation|fc-two|--seat|author|--goal|g|--cwd|CWD|--template|dual|--summary|work|--repairs|2|--idle|5");
    env.wait("fc-two");
    assert_eq!(ledger(&env.home)["formations"]["fc-two"]["repairs"], 2);

    env.run("commission|--tier|standard|--formation|fc-two|--seat|beta|--goal|g|--cwd|CWD|--template|dual|--summary|work|--idle|5");
    env.wait("fc-two");
    assert_eq!(ledger(&env.home)["formations"]["fc-two"]["repairs"], 2);
}

#[test]
fn capcollide() {
    let env = Env::new();
    env.run("formation|create|--id|f-col|--goal|g|--seat|author:author|--seat|verifier:verifier|--repairs|0");
    let ba = env.run("seat|bind|--tier|standard|--formation|f-col|--seat|author|--worker|wa|--template|dual|--pin|agy:gemini-4-argon-medium|--entry|agy-acp")["id"]
        .as_u64()
        .expect("ba");
    let bv = env.run("seat|bind|--tier|standard|--formation|f-col|--seat|verifier|--worker|wv|--template|dual|--pin|codex:gpt-6.2-sol|--entry|codex-app")["id"]
        .as_u64()
        .expect("bv");
    let ob =
        env.run(
            "obligation|assign|--formation|f-col|--seat|author|--duty|implement|--summary|work",
        )["id"]
            .as_u64()
            .expect("ob");
    env.run(&format!(
        "obligation|submit|--obligation|{ob}|--binding|{ba}|--artifact|art:1"
    ));
    let vid = env.run(&format!("obligation|assign|--formation|f-col|--seat|verifier|--duty|verify|--summary|check|--artifact|art:1|--against|{ob}"))["id"]
        .as_u64()
        .expect("vid");
    env.run(&format!("post|--formation|f-col|--author|author|--binding|{ba}|--key|ob-{vid}-escalated|--body|unrelated"));
    env.run(&format!("obligation|judge|--obligation|{vid}|--binding|{bv}|--approved|false|--detail|needs fix|--repair|author"));
    let view = env.wait("f-col");
    assert_eq!(view["closable"], true);
    let raw = ledger(&env.home);
    let posts = raw["posts"].as_array().expect("posts");
    assert_eq!(posts.len(), 2);
    assert!(posts[0]["mentions"].as_array().expect("m").is_empty());
    assert_eq!(posts[1]["key"], format!("ob-{vid}-escalated-2"));
    assert_eq!(posts[1]["author"], "verifier");
    assert_eq!(posts[1]["binding"], bv);
    assert_eq!(posts[1]["mentions"][0], "coordinator");
    assert!(
        posts[1]["body"]
            .as_str()
            .expect("body")
            .contains("needs fix")
    );
}
