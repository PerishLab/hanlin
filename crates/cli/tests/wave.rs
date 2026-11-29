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
seat = "unknown"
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
        open("codex.primer", "w").write(m["params"]["developerInstructions"])
        send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "codex-wave-1"}, "model": m["params"].get("model", "gpt-6.2-sol")}})
    elif meth == "turn/start":
        open("prompts.log", "a").write("codex\n")
        tid = f"turn-{rid}"; send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": tid}}})
        t = m["params"]["input"][0]["text"]
        jm = re.search(r"`([^`]+obligation judge[^`]+)`", t)
        if jm:
            b = jm.group(1)
            if "--repair alpha" in b or "--repair author" in b:
                cmd = re.sub(r" --repair \S+", "", b.replace("<true|false>", "true").replace("<findings>", "ok"))
            else:
                assert "--repair beta" in b, b; beta_round += 1
                cmd = b.replace("<true|false>", "false").replace("<findings>", "beta-needs-v2") if beta_round == 1 else b.replace("<true|false>", "true").replace("<findings>", "beta-ok").replace(" --repair beta", "")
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
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-wave-1", "turn": {"id": tid, "status": "completed"}}})
"#;

const GROK: &str = r#"import json, os, re, subprocess, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth == "session/new":
        assert os.environ["HANLIN_DEPTH"] == "1"
        open("grok.primer", "w").write(m["params"]["_meta"]["rules"])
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
        cm = re.search(r"`([^`]+obligation submit[^`]+)`", t); assert cm, t
        subprocess.run(cm.group(1).replace("<concise-result-or-path>", "artifact:grok-v1").replace("<concise-answer>", "ans"), shell=True, check=True)
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

struct Env(TempDir, PathBuf, PathBuf);

impl Env {
    fn new() -> Self {
        let dir = tempdir().expect("tempdir");
        let p = dir.path().to_path_buf();
        let (home, work) = (p.join("state"), p.join("work"));
        fs::create_dir_all(&work).expect("work");
        for (n, s) in [("agy.py", AGY), ("codex.py", CODEX), ("grok.py", GROK)] {
            fs::write(p.join(n), s).expect(n);
        }
        Self(dir, home, work)
    }

    fn raw(&self, line: &str) -> Output {
        let line = line.replace("CWD", self.2.to_str().expect("utf8"));
        let args: Vec<&str> = line.split('|').collect();
        Command::new(env!("CARGO_BIN_EXE_hanlin"))
            .env_remove("HANLIN_DEPTH")
            .env("HANLIN_MOCK_AGY", self.0.path().join("agy.py"))
            .env("HANLIN_MOCK_CODEX", self.0.path().join("codex.py"))
            .env("HANLIN_MOCK_GROK", self.0.path().join("grok.py"))
            .args(["--home", self.1.to_str().expect("utf8"), "--json"])
            .args(&args)
            .output()
            .expect("run hanlin")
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
            "commission|--formation|{form}|--goal|ship wave|--cwd|CWD|--template|scholar|--seat|{seat}|--verify|--summary|{summary}|--idle|10"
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

#[test]
fn wave() {
    let env = Env::new();
    env.run(
        "template|set|--name|scholar|--supply|agy:gemini-4-argon-medium|--supply|codex:gpt-6.2-sol",
    );
    assert!(env.comm("f-wave", "alpha", "task a").status.success());
    assert!(env.comm("f-wave", "beta", "task b").status.success());
    fs::write(env.2.join("gate.alpha"), "go").expect("gate alpha");
    until(|| env.2.join("alpha.submitted").exists() && env.2.join("beta.started").exists());
    thread::sleep(Duration::from_millis(200));

    let mid = env.status("f-wave");
    let waiting = mid["waiting"].as_array().expect("waiting");
    let reviews = mid["reviews"].as_array().expect("reviews");
    assert_eq!((waiting.len(), reviews.len()), (1, 1));
    assert_eq!(waiting[0]["seat"], "beta");
    assert_eq!(reviews[0]["seat"], "alpha");
    assert!(!waiting.iter().any(|o| o["duty"] == "verify"));

    fs::write(env.2.join("gate.beta"), "go").expect("gate beta");
    let done = env.wait("f-wave");
    assert!(done["waiting"].as_array().expect("waiting").is_empty());
    assert!(done["unknowns"].as_array().expect("unknowns").is_empty());
    let all = done["reviews"].as_array().expect("reviews");
    assert_eq!(all.len(), 6);
    assert_eq!(all.iter().filter(|o| o["state"] == "approved").count(), 4);
    assert_eq!(all.iter().filter(|o| o["state"] == "rejected").count(), 2);

    let log = env.2.join("prompts.log");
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

#[test]
fn tiersgrok() {
    let env = Env::new();
    env.run("template|set|--name|systems|--tier|light|--supply|agy:gemini-fast@low");
    env.run("template|set|--name|systems|--tier|standard|--supply|codex:gpt-6.2-sol@medium");
    env.deny(
        "template|set|--name|systems|--supply|grok:m@bogus",
        "input:",
    );
    env.deny("commission|--formation|f-miss|--goal|g|--cwd|CWD|--template|systems|--tier|heavy|--summary|t", "policy:");

    let tpl = env.run("template|set|--name|systems|--tier|heavy|--charter|tier rule|--supply|grok:grok-5@high|--supply|codex:gpt-6.2-sol@xhigh|--supply|agy:gemini-4-hydrogen@high");
    assert_eq!(tpl["tiers"]["light"].as_array().expect("l").len(), 1);
    assert_eq!(tpl["tiers"]["standard"].as_array().expect("s").len(), 1);
    assert_eq!(tpl["tiers"]["heavy"].as_array().expect("h").len(), 3);

    env.run("template|set|--name|systems|--charter| base rule ");
    env.run("commission|--formation|f-tier|--goal|ship|--cwd|CWD|--template|systems|--tier|heavy|--verify|--distinct|--summary|deliver|--idle|6");
    let done = env.wait("f-tier");
    assert!(done["unknowns"].as_array().expect("u").is_empty());
    let seats = done["seats"].as_array().expect("seats");
    let au = &seats.iter().find(|s| s["seat"] == "author").expect("au")["active"]["snapshot"];
    let ve = &seats.iter().find(|s| s["seat"] == "verifier").expect("ve")["active"]["snapshot"];
    for file in ["grok.primer", "codex.primer"] {
        let primer = fs::read_to_string(env.2.join(file)).expect(file);
        assert!(primer.ends_with("Standing seat charter:\nbase rule\n\ntier rule"));
    }
    assert_eq!(au["vendor"], "grok");
    assert_eq!(au["tier"], "heavy");
    assert_eq!(au["effort"], "high");
    assert_eq!(au["entry"], "grok-acp");
    assert_eq!(au["confirmed"], "grok-5");
    assert_eq!(ve["vendor"], "codex");
    assert_eq!(ve["tier"], "heavy");
    assert_eq!(ve["effort"], "xhigh");
    assert_eq!(
        fs::read_to_string(env.2.join("grok.eff")).expect("ge"),
        "high"
    );
    assert_eq!(
        fs::read_to_string(env.2.join("codex.eff")).expect("ce"),
        "xhigh"
    );
    env.deny("commission|--formation|f-tier|--goal|ship|--cwd|CWD|--template|systems|--tier|light|--summary|clash", "conflict:");

    let h = env.run("template|health|--name|systems|--vendor|codex|--healthy|false");
    assert_eq!(h["tiers"]["standard"][0]["healthy"], false);
    assert_eq!(h["tiers"]["heavy"][1]["healthy"], false);

    env.run("template|set|--name|heavyonly|--tier|heavy|--supply|grok:grok-5@high|--supply|agy:gemini-4-hydrogen@high");
    env.run("commission|--formation|f-h|--goal|h|--cwd|CWD|--template|heavyonly|--tier|heavy|--summary|build|--idle|0");
    let h1 = env.wait("f-h");
    assert_eq!(h1["seats"][0]["active"]["snapshot"]["confirmed"], "grok-5");
    until(|| {
        env.run("serve|--formation|f-h|--cwd|CWD|--template|heavyonly|--tier|heavy|--idle|0")
            == true
    });

    fs::write(env.2.join("empty.model"), "1").expect("empty");
    env.run("post|--formation|f-h|--author|coordinator|--key|r1|--body|q|--mention|author|--reply|--template|heavyonly|--idle|0");
    let h2 = env.wait("f-h");
    assert!(h2["seats"][0]["active"]["snapshot"]["confirmed"].is_null());
    until(|| {
        env.run("serve|--formation|f-h|--cwd|CWD|--template|heavyonly|--tier|heavy|--idle|0")
            == true
    });
    env.deny("post|--formation|f-h|--author|coordinator|--key|r2|--body|q|--mention|author|--reply|--tier|light", "policy:");

    env.run("template|health|--name|heavyonly|--vendor|grok|--healthy|false");
    env.run("obligation|assign|--formation|f-h|--seat|author|--duty|implement|--summary|late");
    let before = lines(&env.2.join("grok.prompts"));
    env.deny(
        "serve|--formation|f-h|--cwd|CWD|--template|heavyonly|--tier|heavy|--idle|1",
        "policy:",
    );
    assert_eq!(lines(&env.2.join("grok.prompts")), before);
}
