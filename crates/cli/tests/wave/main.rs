#[cfg(windows)]
#[path = "../runtime/job/capacity.rs"]
mod capacity;
mod parallel;
mod profile;
mod repairs;
mod supply;
mod tiers;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

const AGY: &str = r#"import json, os, re, subprocess, sys, time
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def touch(n): open(n + ".t", "w").write("ok"); os.replace(n + ".t", n)
seat, beta_round = "unknown", 0
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"): send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "agy-wave-1"}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        open("prompts.log", "a").write("agy\n")
        t = m["params"]["prompt"][0]["text"]
        sm = re.search(r"assigned to seat `([^`]+)`", t)
        if sm: seat = sm.group(1)
        jm = re.search(r"`([^`]+obligation judge[^`]+)`", t)
        if jm:
            b = jm.group(1)
            if "--repair beta" in b:
                beta_round += 1
                cmd = b.replace("<true|false>", "false").replace("<findings>", "beta-needs-v2") if beta_round == 1 else b.replace("<true|false>", "true").replace("<findings>", "beta-ok").replace(" --repair beta", "")
            else:
                cmd = re.sub(r" --repair \S+", "", b.replace("<true|false>", "true").replace("<findings>", "ok"))
            subprocess.run(cmd, shell=True, check=True)
        else:
            dm = re.search(r"- Duty: (\w+)", t); duty = dm.group(1) if dm else "Implement"
            cm = re.search(r"`([^`]+obligation submit[^`]+)`", t); assert cm, t
            if seat == "alpha":
                while not os.path.exists("gate.alpha"): time.sleep(0.02)
                subprocess.run(cm.group(1).replace("<concise-result-or-path>", "artifact:alpha-v1"), shell=True, check=True); touch("alpha.submitted")
            elif seat == "beta" and duty == "Implement":
                touch("beta.started")
                while not os.path.exists("gate.beta"): time.sleep(0.02)
                subprocess.run(cm.group(1).replace("<concise-result-or-path>", "artifact:beta-v1"), shell=True, check=True); touch("beta.submitted")
            elif seat == "beta" and duty == "Repair":
                subprocess.run(cm.group(1).replace("<concise-result-or-path>", "artifact:beta-v2"), shell=True, check=True); touch("beta.repaired")
            else:
                subprocess.run(cm.group(1).replace("<concise-result-or-path>", f"artifact:{seat}").replace("<concise-answer>", "ans"), shell=True, check=True)
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

const CODEX: &str = r#"import json, os, re, subprocess, sys, time
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def touch(n): open(n + ".t", "w").write("ok"); os.replace(n + ".t", n)
beta_round = 0
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}})
    elif meth in ("thread/start", "thread/resume"):
        open("codex.eff", "w").write(os.environ.get("HANLIN_EFFORT", ""))
        open("codex.primer", "w", newline="").write(m["params"]["developerInstructions"])
        send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "codex-wave-1"}, "model": m["params"].get("model", "gpt-6.2-sol")}})
    elif meth == "turn/start":
        open("prompts.log", "a").write("codex\n")
        tid = f"turn-{rid}"; send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": tid}}})
        t = m["params"]["input"][0]["text"]
        jm = re.search(r"`([^`]+obligation judge[^`]+)`", t)
        if jm:
            b = jm.group(1)
            if "--repair beta" in b:
                beta_round += 1
                cmd = b.replace("<true|false>", "false").replace("<findings>", "beta-needs-v2") if beta_round == 1 else b.replace("<true|false>", "true").replace("<findings>", "beta-ok").replace(" --repair beta", "")
            else:
                cmd = re.sub(r" --repair \S+", "", b.replace("<true|false>", "true").replace("<findings>", "ok"))
            subprocess.run(cmd, shell=True, check=True)
        else:
            sm = re.search(r"assigned to seat `([^`]+)`", t); seat = sm.group(1) if sm else "unknown"
            dm = re.search(r"- Duty: (\w+)", t); duty = dm.group(1) if dm else "Implement"
            cm = re.search(r"`([^`]+obligation submit[^`]+)`", t); assert cm, t
            if seat == "alpha":
                while not os.path.exists("gate.alpha"): time.sleep(0.02)
                subprocess.run(cm.group(1).replace("<concise-result-or-path>", "artifact:alpha-v1"), shell=True, check=True); touch("alpha.submitted")
            elif seat == "beta" and duty == "Implement":
                touch("beta.started")
                while not os.path.exists("gate.beta"): time.sleep(0.02)
                subprocess.run(cm.group(1).replace("<concise-result-or-path>", "artifact:beta-v1"), shell=True, check=True); touch("beta.submitted")
            elif seat == "beta" and duty == "Repair":
                subprocess.run(cm.group(1).replace("<concise-result-or-path>", "artifact:beta-v2"), shell=True, check=True); touch("beta.repaired")
            else:
                subprocess.run(cm.group(1).replace("<concise-result-or-path>", f"artifact:{seat}").replace("<concise-answer>", "ans"), shell=True, check=True)
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-wave-1", "turn": {"id": tid, "status": "completed"}}})
"#;

const GROK: &str = r#"import json, os, re, subprocess, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth == "session/new":
        assert os.environ["HANLIN_DEPTH"] == "1"
        open("grok.primer", "w", newline="").write(m["params"]["_meta"]["rules"])
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "grok-1"}})
    elif meth == "session/load": send({"jsonrpc": "2.0", "id": rid, "result": {"models": {"currentModelId": "pre"}}})
    elif meth == "session/set_model":
        res = {} if os.path.exists("empty.model") else {"_meta": {"model": {"Ok": m["params"]["modelId"]}}}
        send({"jsonrpc": "2.0", "id": rid, "result": res})
    elif meth == "session/set_config_option":
        v = m["params"]["value"]; assert isinstance(v, str) and v == "high"
        open("grok.eff", "w").write(v); send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        open("grok.prompts", "a").write("p\n")
        t = m["params"]["prompt"][0]["text"]
        jm = re.search(r"`([^`]+obligation judge[^`]+)`", t)
        if jm:
            cmd = re.sub(r" --repair \S+", "", jm.group(1).replace("<true|false>", "true").replace("<findings>", "ok"))
            subprocess.run(cmd, shell=True, check=True)
        else:
            cm = re.search(r"`([^`]+obligation submit[^`]+)`", t); assert cm, t
            subprocess.run(cm.group(1).replace("<concise-result-or-path>", "artifact:grok-v1").replace("<concise-answer>", "ans"), shell=True, check=True)
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

struct Env {
    dir: TempDir,
    home: PathBuf,
    work: PathBuf,
}

impl Env {
    fn new() -> Self {
        #[cfg(windows)]
        capacity::reserve();
        let dir = tempdir().expect("tempdir");
        let p = dir.path().to_path_buf();
        let (home, work) = (p.join("state"), p.join("work"));
        fs::create_dir_all(&work).expect("work");
        for (n, s) in [("agy.py", AGY), ("codex.py", CODEX), ("grok.py", GROK)] {
            fs::write(p.join(n), s).expect(n);
        }
        Self { dir, home, work }
    }

    fn cmd(&self, line: &str) -> Command {
        let line = line.replace("CWD", self.work.to_str().expect("utf8"));
        let args: Vec<&str> = line.split('|').collect();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        cmd.env_remove("HANLIN_DEPTH")
            .env("HANLIN_MOCK_AGY", self.dir.path().join("agy.py"))
            .env("HANLIN_MOCK_CODEX", self.dir.path().join("codex.py"))
            .env("HANLIN_MOCK_GROK", self.dir.path().join("grok.py"))
            .args(["--home", self.home.to_str().expect("utf8"), "--json"])
            .args(&args);
        cmd
    }

    fn raw(&self, line: &str) -> Output {
        self.cmd(line).output().expect("run hanlin")
    }

    fn run(&self, line: &str) -> Value {
        let out = self.raw(line);
        assert!(out.status.success(), "{}", stderr(&out));
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn deny(&self, line: &str, needle: &str) {
        let out = self.raw(line);
        assert!(
            !out.status.success() && stderr(&out).contains(needle),
            "{}",
            stderr(&out)
        );
    }

    fn comm(&self, form: &str, seat: &str, summary: &str) -> Output {
        self.raw(&format!(
            "commission|--tier|standard|--formation|{form}|--goal|ship wave|--cwd|CWD|--template|scholar|--seat|{seat}|--verify|--summary|{summary}|--idle|10"
        ))
    }

    fn status(&self, form: &str) -> Value {
        self.run(&format!("status|--formation|{form}"))
    }

    fn wait(&self, form: &str) -> Value {
        self.run(&format!("wait|--formation|{form}|--settled|--timeout|15"))
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn until<F: FnMut() -> bool>(mut pred: F) {
    let start = Instant::now();
    while !pred() {
        assert!(start.elapsed() < Duration::from_secs(10), "timeout");
        thread::sleep(Duration::from_millis(25));
    }
}

fn lines(path: &PathBuf) -> usize {
    fs::read_to_string(path)
        .map(|s| s.lines().count())
        .unwrap_or(0)
}

fn ready(waiting: &[Value], reviews: &[Value]) -> bool {
    if !waiting.iter().any(|o| o["seat"] == "beta") {
        return false;
    }
    if waiting.iter().any(|o| o["duty"] == "verify") {
        return false;
    }
    approved(reviews)
}

fn approved(reviews: &[Value]) -> bool {
    let done = reviews
        .iter()
        .any(|o| o["seat"] == "alpha" && o["state"] == "approved");
    let verified = reviews
        .iter()
        .any(|o| o["duty"] == "verify" && o["state"] == "approved");
    done && verified
}

#[test]
fn wave() {
    let env = Env::new();
    env.run(
        "template|set|--name|scholar|--supply|agy:gemini-4-argon-medium|--supply|codex:gpt-6.2-sol",
    );
    assert!(env.comm("f-wave", "alpha", "task a").status.success());
    assert!(env.comm("f-wave", "beta", "task b").status.success());
    fs::write(env.work.join("gate.alpha"), "go").expect("gate alpha");
    until(|| env.work.join("alpha.submitted").exists() && env.work.join("beta.started").exists());
    until(|| {
        let mid = env.status("f-wave");
        let waiting = mid["waiting"].as_array().expect("waiting");
        let reviews = mid["reviews"].as_array().expect("reviews");
        ready(waiting, reviews)
    });

    fs::write(env.work.join("gate.beta"), "go").expect("gate beta");
    let done = env.wait("f-wave");
    assert!(done["waiting"].as_array().expect("waiting").is_empty());
    assert!(done["unknowns"].as_array().expect("unknowns").is_empty());
    let all = done["reviews"].as_array().expect("reviews");
    assert_eq!(all.len(), 6);
    assert_eq!(all.iter().filter(|o| o["state"] == "approved").count(), 4);
    assert_eq!(all.iter().filter(|o| o["state"] == "rejected").count(), 2);

    let log = env.work.join("prompts.log");
    let before = lines(&log);
    env.run("post|--formation|f-wave|--author|coordinator|--key|w1|--body|b1");
    let p2 = env.run("post|--formation|f-wave|--author|coordinator|--key|w2|--body|b2");
    assert_eq!(p2["reference"], "#2");
    assert_eq!(
        env.run("inbox|--formation|f-wave|--reader|alpha|--ack")["cursor"],
        2
    );
    let rd = env.run("read|--formation|f-wave|--sequence|#2");
    assert_eq!((&rd["id"], rd["body"].as_str()), (&p2["id"], Some("b2")));
    assert_eq!(lines(&log), before);

    env.run("formation|close|--id|f-wave");
    let closed = env.comm("f-wave", "gamma", "late task");
    assert!(!closed.status.success() && stderr(&closed).contains("policy:"));
}
