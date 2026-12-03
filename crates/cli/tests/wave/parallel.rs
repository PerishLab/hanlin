use super::{Env, until};
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

const ACP: &str = r#"import json, os, re, subprocess, sys, time
rec, rpccwd = os.environ.get("HANLIN_TEST_REC"), None
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def dump(n, d):
    if not rec: return
    p = os.path.join(rec, n); open(p + ".t", "w").write(json.dumps(d)); os.replace(p + ".t", p)
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"):
        rpccwd = m["params"].get("cwd"); send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "s1"}})
    elif meth in ("session/set_model", "session/set_config_option"): send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        t = m["params"]["prompt"][0]["text"]
        seat = (re.search(r"assigned to seat `([^`]+)`", t) or [0, "unknown"])[1]
        jm = re.search(r"`([^`]+obligation judge[^`]+)`", t)
        if jm:
            dump("verify-" + seat + ".json", {"proc": os.getcwd(), "rpccwd": rpccwd, "prompt": t})
            vg = os.path.join(rec or "", "gate." + seat)
            if rec:
                while not os.path.exists(vg): time.sleep(0.02)
            cmd = re.sub(r" --repair \S+", "", jm.group(1).replace("<true|false>", "true").replace("<findings>", "ok"))
            subprocess.run(cmd, shell=True, check=True)
        else:
            gate = os.path.join(rec or "", "gate." + seat)
            if rec:
                while not os.path.exists(gate): time.sleep(0.02)
            cm = re.search(r"`([^`]+obligation submit[^`]+)`", t); assert cm, t
            subprocess.run(cm.group(1).replace("<concise-result-or-path>", "art:" + seat).replace("<concise-answer>", "ans"), shell=True, check=True)
            dump(seat + ".json", {"proc": os.getcwd(), "rpccwd": rpccwd, "prompt": t})
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

const APP: &str = r#"import json, os, re, subprocess, sys, time
rec, rpccwd = os.environ.get("HANLIN_TEST_REC"), None
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def dump(n, d):
    if not rec: return
    p = os.path.join(rec, n); open(p + ".t", "w").write(json.dumps(d)); os.replace(p + ".t", p)
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}})
    elif meth in ("thread/start", "thread/resume"):
        rpccwd = m["params"].get("cwd")
        send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "c1"}, "model": m["params"].get("model", "gpt-6.2-sol")}})
    elif meth == "turn/start":
        tid = f"turn-{rid}"; send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": tid}}})
        t = m["params"]["input"][0]["text"]
        seat = (re.search(r"assigned to seat `([^`]+)`", t) or [0, "unknown"])[1]
        jm = re.search(r"`([^`]+obligation judge[^`]+)`", t)
        if jm:
            dump("verify-" + seat + ".json", {"proc": os.getcwd(), "rpccwd": rpccwd, "prompt": t})
            vg = os.path.join(rec or "", "gate." + seat)
            if rec:
                while not os.path.exists(vg): time.sleep(0.02)
            cmd = re.sub(r" --repair \S+", "", jm.group(1).replace("<true|false>", "true").replace("<findings>", "ok"))
            subprocess.run(cmd, shell=True, check=True)
        else:
            gate = os.path.join(rec or "", "gate." + seat)
            if rec:
                while not os.path.exists(gate): time.sleep(0.02)
            cm = re.search(r"`([^`]+obligation submit[^`]+)`", t); assert cm, t
            subprocess.run(cm.group(1).replace("<concise-result-or-path>", "art:" + seat), shell=True, check=True)
            dump(seat + ".json", {"proc": os.getcwd(), "rpccwd": rpccwd, "prompt": t})
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "c1", "turn": {"id": tid, "status": "completed"}}})
"#;

const CALLER: &str = r#"import json, os, sys
open(os.environ["HANLIN_MOCK_LOG"], "a", encoding="utf-8").write(json.dumps({"title": sys.argv[3], "body": sys.argv[4]}) + "\n")
"#;

fn findseat<'a>(view: &'a Value, name: &str) -> &'a Value {
    view["seats"]
        .as_array()
        .expect("seats")
        .iter()
        .find(|s| s["seat"] == name)
        .expect("seat")
}

fn canon(dir: &Path) -> String {
    let raw = fs::canonicalize(dir).expect("canon");
    raw.to_str()
        .expect("utf8")
        .trim_start_matches(r"\\?\")
        .to_owned()
}

#[test]
fn distinctseats() {
    let env = Env::new();
    env.run(
        "template|set|--name|scholar|--supply|agy:gemini-4-argon-medium|--supply|codex:gpt-6.2-sol",
    );
    for seat in ["red", "blue", "green"] {
        let out = env.raw(&format!(
            "commission|--tier|standard|--formation|f-pair|--goal|g|--cwd|CWD|--template|scholar|--seat|{seat}|--verify|--distinct|--summary|{seat}|--idle|10"
        ));
        assert!(out.status.success(), "{}", super::stderr(&out));
    }
    let done = env.wait("f-pair");
    assert!(done["waiting"].as_array().expect("w").is_empty());
    assert!(done["unknowns"].as_array().expect("u").is_empty());
    let seats = done["seats"].as_array().expect("seats");
    for name in ["red", "blue", "green"] {
        let author = findseat(&done, name);
        let vname = format!("verifier-{name}");
        let verifier = findseat(&done, &vname);
        assert_ne!(
            author["active"]["snapshot"]["vendor"],
            verifier["active"]["snapshot"]["vendor"]
        );
    }
    assert!(seats.len() >= 6);
}

#[test]
fn parallelcwd() {
    let env = Env::new();
    let rec = env.dir.path().join("rec");
    fs::create_dir_all(&rec).expect("rec");
    for (n, s) in [("agy.py", ACP), ("codex.py", APP), ("grok.py", ACP)] {
        fs::write(env.dir.path().join(n), s).expect(n);
    }
    let dirs = [
        env.dir.path().join("w1"),
        env.dir.path().join("w2"),
        env.dir.path().join("w3"),
    ];
    for d in &dirs {
        fs::create_dir_all(d).expect("wd");
    }
    env.run("template|set|--name|craft|--supply|agy:m1|--supply|codex:m2|--supply|grok:m3");
    for (seat, cwd) in [("one", &dirs[0]), ("two", &dirs[1]), ("three", &dirs[2])] {
        let out = env
            .cmd(&format!(
                "commission|--tier|standard|--formation|f-cwd|--goal|g|--cwd|{}|--template|craft|--seat|{seat}|--verify|--distinct|--summary|{seat}|--idle|12",
                cwd.display()
            ))
            .env("HANLIN_TEST_REC", &rec)
            .output()
            .expect("comm");
        assert!(out.status.success(), "{}", super::stderr(&out));
    }
    fs::write(rec.join("gate.one"), "go").expect("gate");
    until(|| {
        rec.join("verify-verifier-one.json").exists()
            && !rec.join("two.json").exists()
            && !rec.join("three.json").exists()
    });
    fs::write(rec.join("gate.two"), "go").expect("g2");
    fs::write(rec.join("gate.three"), "go").expect("g3");
    until(|| {
        rec.join("verify-verifier-two.json").exists()
            && rec.join("verify-verifier-three.json").exists()
    });
    for name in ["verifier-one", "verifier-two", "verifier-three"] {
        fs::write(rec.join(format!("gate.{name}")), "go").expect("vg");
    }
    let done = env
        .cmd("wait|--formation|f-cwd|--settled|--timeout|20")
        .env("HANLIN_TEST_REC", &rec)
        .output()
        .expect("wait");
    assert!(done.status.success(), "{}", super::stderr(&done));
    for (seat, dir) in [("one", &dirs[0]), ("two", &dirs[1]), ("three", &dirs[2])] {
        let want = canon(dir);
        let recs = [
            format!("{seat}.json"),
            format!("verify-verifier-{seat}.json"),
        ];
        for name in recs {
            let raw = fs::read_to_string(rec.join(&name)).expect(&name);
            let v: Value = serde_json::from_str(&raw).expect("json");
            assert_eq!(v["proc"].as_str().expect("proc"), want, "{name}");
            assert_eq!(v["rpccwd"].as_str().expect("rpc"), want, "{name}");
        }
    }
}

#[test]
fn quiesceonce() {
    let env = Env::new();
    let log = env.dir.path().join("caller.jsonl");
    let mock = env.dir.path().join("caller.py");
    fs::write(&mock, CALLER).expect("caller");
    env.run(
        "template|set|--name|scholar|--supply|agy:gemini-4-argon-medium|--supply|codex:gpt-6.2-sol",
    );
    let caller = format!("agy:{}", log.display());
    let start = env
        .cmd(&format!(
            "commission|--tier|standard|--formation|f-q|--goal|g|--cwd|CWD|--template|scholar|--seat|alpha|--verify|--summary|a|--idle|10|--caller|{caller}"
        ))
        .env("HANLIN_MOCK_CALLER", &mock)
        .env("HANLIN_MOCK_LOG", &log)
        .output()
        .expect("c1");
    assert!(start.status.success(), "{}", super::stderr(&start));
    let two = env
        .cmd("commission|--tier|standard|--formation|f-q|--goal|g|--cwd|CWD|--template|scholar|--seat|beta|--verify|--summary|b|--idle|10")
        .env("HANLIN_MOCK_CALLER", &mock)
        .env("HANLIN_MOCK_LOG", &log)
        .output()
        .expect("c2");
    assert!(two.status.success(), "{}", super::stderr(&two));
    fs::write(env.work.join("gate.alpha"), "go").expect("ga");
    until(|| {
        let mid = env.status("f-q");
        let reviews = mid["reviews"].as_array().expect("r");
        reviews
            .iter()
            .any(|o| o["seat"] == "alpha" && o["state"] == "approved")
            && mid["waiting"]
                .as_array()
                .is_some_and(|w| w.iter().any(|o| o["seat"] == "beta"))
    });
    let midlog = fs::read_to_string(&log).unwrap_or_default();
    assert!(!midlog.contains("settled"));
    let bid = findseat(&env.status("f-q"), "alpha")["active"]["id"]
        .as_u64()
        .expect("bid");
    env.run(&format!(
        "post|--formation|f-q|--author|alpha|--binding|{bid}|--key|ask|--body|q|--mention|coordinator"
    ));
    until(|| {
        fs::read_to_string(&log)
            .unwrap_or_default()
            .contains("post #")
    });
    fs::write(env.work.join("gate.beta"), "go").expect("gb");
    let done = env
        .cmd("wait|--formation|f-q|--settled|--timeout|15")
        .env("HANLIN_MOCK_CALLER", &mock)
        .env("HANLIN_MOCK_LOG", &log)
        .output()
        .expect("wait");
    assert!(done.status.success(), "{}", super::stderr(&done));
    until(|| {
        fs::read_to_string(&log)
            .unwrap_or_default()
            .contains("settled")
    });
    thread::sleep(Duration::from_millis(120));
    let body = fs::read_to_string(&log).expect("log");
    let settled = body.lines().filter(|l| l.contains("settled")).count();
    assert_eq!(settled, 1);
}
