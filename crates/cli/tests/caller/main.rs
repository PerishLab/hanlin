use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};
mod origin;

const AGY: &str = r#"import json, os, re, subprocess, sys
mode = os.environ.get("HANLIN_MOCK_MODE", "normal")
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize":
        if mode == "initfail": send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "init boom"}}); continue
        send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"): send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "agy-1"}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        txt = m["params"]["prompt"][0]["text"]
        sub = re.search(r"`([^`]+obligation submit[^`]+)`", txt).group(1).replace("<concise-result-or-path>", "artifact:v1")
        pm = re.search(r"`([^`]+post --formation [^`]+)`", txt)
        if pm and os.environ.get("HANLIN_MOCK_POST") == "1": subprocess.run(pm.group(1).replace("<summary>", "progress update") + " --mention coordinator", shell=True, check=True)
        subprocess.run(sub, shell=True, check=True); send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

const CODEX: &str = r#"import json, re, subprocess, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}})
    elif meth in ("thread/start", "thread/resume"): send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "codex-1"}, "model": m["params"].get("model", "gpt-6.2-sol")}})
    elif meth == "turn/start":
        tid = f"turn-{rid}"; send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": tid}}})
        cmd = re.search(r"`([^`]+obligation judge[^`]+)`", m["params"]["input"][0]["text"]).group(1).replace("<true|false>", "true").replace("<findings>", "verified-v1").replace(" --repair author", "")
        subprocess.run(cmd, shell=True, check=True); send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-1", "turn": {"id": tid, "status": "completed"}}})
"#;

const CALLER: &str = r#"import json, os, sys, time
log, att, hold, paused, kind, ft = os.environ["HANLIN_MOCK_LOG"], os.environ["HANLIN_MOCK_ATTEMPTS"], os.environ.get("HANLIN_MOCK_HOLD", ""), os.environ.get("HANLIN_MOCK_PAUSED", ""), os.environ.get("HANLIN_MOCK_HOLD_KIND", "settled"), os.environ.get("HANLIN_MOCK_FAIL_TEXT", "")
open(att, "a", encoding="utf-8").write(f"{sys.argv[2]}:{sys.argv[3]}\n")
if hold and sys.argv[2] == "old" and kind in sys.argv[3]:
    if paused: open(paused, "w", encoding="utf-8").write("paused")
    while os.path.exists(hold): time.sleep(0.02)
if os.environ.get("HANLIN_MOCK_FAIL") in ("all", sys.argv[2]) or (ft and ft in sys.argv[4]): sys.stderr.write("caller boom\n"); sys.exit(1)
open(log, "a", encoding="utf-8").write(json.dumps({"vendor": sys.argv[1], "target": sys.argv[2], "title": sys.argv[3], "body": sys.argv[4]}) + "\n")
"#;

struct Env(TempDir, String);

impl Env {
    fn new(conv: &str, solo: bool) -> Self {
        let dir = tempdir().expect("tempdir");
        fs::create_dir_all(dir.path().join("work")).expect("work");
        for (n, b) in [("agy.py", AGY), ("codex.py", CODEX), ("caller.py", CALLER)] {
            fs::write(dir.path().join(n), b).expect(n);
        }
        let env = Self(dir, conv.to_owned());
        if solo {
            env.run("template set --name solo --supply agy:gemini-4-argon-medium");
        }
        env
    }

    fn p(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn cmdline(&self, line: &str) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        for p in "AGY:agy.py CODEX:codex.py CALLER:caller.py LOG:caller.jsonl ATTEMPTS:attempts.log"
            .split(' ')
        {
            let (k, v) = p.split_once(':').expect("pair");
            c.env(format!("HANLIN_MOCK_{k}"), self.p(v));
        }
        let line = line.replace("CWD", self.p("work").to_str().expect("utf8"));
        c.env_remove("HANLIN_DEPTH")
            .env("ANTIGRAVITY_CONVERSATION_ID", &self.1)
            .args(["--home", self.p("state").to_str().expect("utf8"), "--json"])
            .args(line.split_whitespace());
        c
    }

    fn ok(&self, cmd: &mut Command) -> Value {
        let out = cmd.output().expect("run");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn run(&self, line: &str) -> Value {
        self.ok(&mut self.cmdline(line))
    }

    fn comm(&self, form: &str, seat: &str, tpl: &str, extra: &str) -> Command {
        self.cmdline(&format!("commission --goal deliver --summary work --idle 3 --formation {form} --cwd CWD --template {tpl} --seat {seat} {extra}"))
    }

    fn serve(&self, form: &str, idle: &str) -> Command {
        self.cmdline(&format!(
            "serve --formation {form} --cwd CWD --template solo --idle {idle}"
        ))
    }

    fn servefail(&self, form: &str, idle: &str, mode: &str, fail: &str) -> Duration {
        let _ = fs::remove_file(self.p("attempts.log"));
        let start = Instant::now();
        self.ok(self
            .serve(form, idle)
            .env("HANLIN_MOCK_MODE", mode)
            .env("HANLIN_MOCK_FAIL", fail));
        let cnt = fs::read_to_string(self.p("attempts.log"))
            .expect("a")
            .lines()
            .count();
        assert_eq!(cnt, 1);
        start.elapsed()
    }

    fn hold(&self, cmd: &mut Command, kind: &str, fail: &str) -> PathBuf {
        let hold = self.p("hold.gate");
        fs::write(&hold, "1").expect("hold");
        cmd.env("HANLIN_MOCK_HOLD", &hold)
            .env("HANLIN_MOCK_PAUSED", self.p("paused.flag"))
            .env("HANLIN_MOCK_HOLD_KIND", kind)
            .env("HANLIN_MOCK_FAIL", fail);
        hold
    }

    fn events(&self) -> Vec<Value> {
        let raw = fs::read_to_string(self.p("caller.jsonl")).unwrap_or_default();
        raw.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("json"))
            .collect()
    }

    fn settled(&self, form: &str, reviews: usize) -> Value {
        let s = self.run(&format!("status --formation {form}"));
        assert!(s["waiting"].as_array().expect("w").is_empty());
        assert_eq!(s["reviews"].as_array().expect("r").len(), reviews);
        s
    }
}

fn has(v: &Value, key: &str, needle: &str) -> bool {
    v[key].as_str().expect(key).contains(needle)
}

fn until<F: FnMut() -> bool>(mut pred: F, secs: u64) {
    let start = Instant::now();
    while !pred() {
        assert!(start.elapsed() < Duration::from_secs(secs), "timeout");
        thread::sleep(Duration::from_millis(30));
    }
}

#[test]
fn fireandforget() {
    let env = Env::new("conv-test-1", false);
    env.run(
        "template set --name scholar --supply agy:gemini-4-argon-medium --supply codex:gpt-6.2-sol",
    );
    let start = Instant::now();
    let view = env.ok(env
        .comm("f-call", "author", "scholar", "--verify")
        .env("HANLIN_MOCK_POST", "1"));
    assert!(start.elapsed() < Duration::from_secs(3) && view["caller"]["target"] == "conv-test-1");
    until(|| env.events().len() >= 2, 15);
    thread::sleep(Duration::from_millis(400));
    let list = env.events();
    assert_eq!(list.len(), 2);
    assert!(list[0]["title"] == "Hanlin · f-call" && has(&list[0], "body", "progress"));
    assert!(list[1]["title"] == "Hanlin · f-call · settled" && has(&list[1], "body", "Approved"));
    assert!(
        has(&list[1], "body", "verified-v1")
            && has(&list[1], "body", "hanlin status --formation f-call --json")
    );
    env.run("serve --formation f-call --cwd CWD --template scholar --idle 1");
    assert_eq!(env.events().len(), 2);
}

#[test]
fn haltcallback() {
    let env = Env::new("conv-test-2", false);
    env.run("template set --name broken --supply agy:gemini-4-carbon-low");
    let view = env.ok(env
        .comm("f-halt", "author", "broken", "")
        .env("HANLIN_MOCK_MODE", "initfail"));
    assert_eq!(view["caller"]["target"], "conv-test-2");
    until(|| !env.events().is_empty(), 10);
    thread::sleep(Duration::from_millis(250));
    let list = env.events();
    assert!(list.len() == 1 && list[0]["title"] == "Hanlin · f-halt · attention");
    assert!(has(&list[0], "body", "author") && has(&list[0], "body", "initialize"));
}

#[test]
fn clearnone() {
    let env = Env::new("conv-ignored", true);
    env.run("formation create --id f-none --goal clear --seat alpha:author --caller agy:old");
    assert!(env.ok(&mut env.comm("f-none", "alpha", "solo", "--caller none"))["caller"].is_null());
    env.run("wait --formation f-none --settled --timeout 10");
    thread::sleep(Duration::from_millis(250));
    assert!(env.events().is_empty());
}

#[test]
fn rebindinflight() {
    let env = Env::new("conv-ignored", true);
    let mut first = env.comm("f-rebind", "alpha", "solo", "--caller agy:old");
    let hold = env.hold(&mut first, "settled", "");
    env.ok(&mut first);
    until(|| env.p("paused.flag").exists(), 10);
    let second = env.ok(&mut env.comm("f-rebind", "beta", "solo", "--caller agy:new"));
    assert_eq!(second["caller"]["target"], "new");
    fs::remove_file(&hold).expect("release");
    until(|| env.events().len() >= 2, 15);
    thread::sleep(Duration::from_millis(300));
    let list = env.events();
    assert!(list.len() == 2 && list[0]["target"] == "old" && list[1]["target"] == "new");
    assert!(has(&list[1], "body", "beta"));
    assert!(env.settled("f-rebind", 2)["caller"]["digest"].is_string());
}

#[test]
fn failedterminal() {
    let env = Env::new("conv-fail", true);
    env.run("formation create --id f-term --goal g --seat alpha:author --caller agy:conv-fail");
    env.run("obligation assign --formation f-term --seat alpha --duty implement --summary w");
    assert!(env.servefail("f-term", "5", "normal", "all") < Duration::from_secs(3));
    let fail = env.settled("f-term", 1);
    let obid = fail["reviews"][0]["id"].as_u64().expect("ob");
    assert!(fail["caller"]["digest"].is_null() && !fail["closable"].as_bool().expect("c"));
    assert!(has(&fail["caller"], "error", "caller boom") && fail["awaiting"] == json!([obid]));
    env.ok(&mut env.serve("f-term", "0"));
    let ok = env.settled("f-term", 1);
    assert!(ok["caller"]["digest"].is_string() && ok["caller"]["error"].is_null());
    assert!(has(&env.events()[0], "body", "obligation judge"));
    env.run(&format!(
        "obligation judge --obligation {obid} --approved true --detail ok"
    ));
    let judged = env.settled("f-term", 1);
    assert!(judged["closable"] == true && judged["awaiting"].as_array().expect("a").is_empty());
}

#[test]
fn idlehandoff() {
    let env = Env::new("conv-ignored", true);
    env.run("formation create --id f-idle --goal idle --seat alpha:author --caller agy:old");
    env.run("post --formation f-idle --author alpha --key p1 --body prog --mention coordinator");
    let mut cmd = env.serve("f-idle", "0");
    let hold = env.hold(&mut cmd, "Hanlin", "old");
    let mut child = cmd.spawn().expect("spawn");
    until(|| env.p("paused.flag").exists(), 10);
    env.ok(&mut env.comm("f-idle", "beta", "solo", "--caller agy:new"));
    fs::remove_file(&hold).expect("release");
    assert!(child.wait().expect("wait").success());
    let list = env.events();
    assert!(list.len() == 2 && list[1]["title"] == "Hanlin · f-idle · settled");
    assert!(list.iter().all(|e| e["target"] == "new") && has(&list[0], "body", "prog"));
    assert_eq!(env.settled("f-idle", 1)["caller"]["cursor"], 1);
}

#[test]
fn orderedcursor() {
    let env = Env::new("conv-ord", true);
    env.run("formation create --id f-ord --goal ord --seat alpha:author --caller agy:conv-ord");
    env.run("post --formation f-ord --author alpha --key p1 --body m1 --mention coordinator");
    env.run("post --formation f-ord --author alpha --key p2 --body m2 --mention coordinator");
    env.ok(env.serve("f-ord", "0").env("HANLIN_MOCK_FAIL_TEXT", "m1"));
    assert!(env.events().is_empty());
    let first = env.run("status --formation f-ord");
    assert!(first["caller"]["cursor"] == 0 && has(&first["caller"], "error", "caller boom"));
    env.ok(&mut env.serve("f-ord", "0"));
    let list = env.events();
    assert!(list.len() == 2 && has(&list[0], "body", "m1") && has(&list[1], "body", "m2"));
    let after = env.run("status --formation f-ord");
    assert!(after["caller"]["cursor"] == 2 && after["caller"]["error"].is_null());
}

#[test]
fn staleidle() {
    let env = Env::new("conv-stale", true);
    env.run("formation create --id f-stale --goal s --seat alpha:author --caller agy:conv-stale");
    env.run("obligation assign --formation f-stale --seat alpha --duty implement --summary w");
    env.servefail("f-stale", "0", "initfail", "all");
    assert!(env.servefail("f-stale", "0", "initfail", "all") < Duration::from_secs(2));
    let st = env.run("status --formation f-stale");
    assert!(
        st["unknowns"].as_array().expect("u").len() == 1
            && st["waiting"].as_array().expect("w").len() == 1
    );
    assert!(st["seats"][0]["active"]["lifecycle"] == "stale" && st["caller"]["digest"].is_null());
}
