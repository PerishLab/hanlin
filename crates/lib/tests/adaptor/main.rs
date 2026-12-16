#[path = "../caller/confirmation.rs"]
mod controlled;
#[path = "../policy/verdict.rs"]
mod verdict;
use hanlin::adaptor::{Boot, Event, Session};
use hanlin::error::Class;
use hanlin::model::{Delivery, Policy, Vendor};

#[path = "../policy/evidence.rs"]
mod evidence;
mod refusal;
#[path = "../policy/tokens.rs"]
mod tokens;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::tempdir;

static GUARD: Mutex<()> = Mutex::new(());

fn lockenv() -> MutexGuard<'static, ()> {
    GUARD.lock().unwrap_or_else(|e| e.into_inner())
}

fn event(sess: &mut Session) -> Event {
    loop {
        let ev = next(sess);
        if !matches!(ev, Event::Started(_)) {
            return ev;
        }
    }
}

fn next(sess: &mut Session) -> Event {
    let start = Instant::now();
    loop {
        if let Some(ev) = sess.poll() {
            return ev;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "event timeout");
        thread::sleep(Duration::from_millis(20));
    }
}

fn boot(vendor: Vendor, model: &str, policy: Policy) -> Boot {
    Boot {
        vendor,
        model: model.to_owned(),
        effort: None,
        cwd: Path::new(".").to_path_buf(),
        primer: "p".to_owned(),
        resume: None,
        policy,
        env: Default::default(),
    }
}

#[test]
fn inheritance() {
    let _guard = lockenv();
    let dir = tempdir().expect("tempdir");
    let agy = dir.path().join("agy.py");
    let codex = dir.path().join("codex.py");
    let rec = dir.path().join("rec.json");
    let agysrc = r#"import json, os, sys
open(os.environ["HANLIN_TEST_REC"], "w").write(json.dumps({"policy": os.environ.get("HANLIN_POLICY")}))
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"): send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "a1"}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt": send({"jsonrpc": "2.0", "id": 99, "method": "session/request_permission", "params": {}})
"#;
    let codexsrc = r#"import json, os, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "m"}})
    elif meth in ("thread/start", "thread/resume"):
        open(os.environ["HANLIN_TEST_REC"], "w").write(json.dumps({"policy": os.environ.get("HANLIN_POLICY"), "params": m["params"]}))
        send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "c1"}}})
    elif meth == "turn/start":
        send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": "t1"}}})
        send({"jsonrpc": "2.0", "id": 88, "method": "item/commandExecution/requestApproval", "params": {}})
"#;
    fs::write(&agy, agysrc).expect("agy");
    fs::write(&codex, codexsrc).expect("codex");
    unsafe {
        std::env::set_var("HANLIN_MOCK_AGY", &agy);
        std::env::set_var("HANLIN_MOCK_CODEX", &codex);
        std::env::set_var("HANLIN_TEST_REC", &rec);
    }
    let mut sa = Session::connect(boot(Vendor::Agy, "m1", Policy::Inherit)).expect("agy");
    assert_eq!(sa.identity().1, None);
    let arec: Value = serde_json::from_str(&fs::read_to_string(&rec).expect("r")).expect("j");
    assert_eq!(arec["policy"], "inherit");
    sa.send("hi").expect("send");
    assert!(matches!(next(&mut sa), Event::Started(_)));
    assert!(matches!(next(&mut sa), Event::Auth(_)));
    assert!(!sa.busy());
    sa.shutdown();

    let mut sc = Session::connect(boot(Vendor::Codex, "m2", Policy::Inherit)).expect("codex");
    assert_eq!(sc.identity().1, None);
    let crec: Value = serde_json::from_str(&fs::read_to_string(&rec).expect("r")).expect("j");
    assert_eq!(crec["policy"], "inherit");
    assert!(crec["params"].get("approvalPolicy").is_none());
    assert!(crec["params"].get("sandbox").is_none());
    sc.send("hi").expect("send");
    assert!(matches!(next(&mut sc), Event::Started(_)));
    assert!(matches!(next(&mut sc), Event::Auth(_)));
    assert!(!sc.busy());
    sc.shutdown();
    unsafe {
        std::env::remove_var("HANLIN_MOCK_AGY");
        std::env::remove_var("HANLIN_MOCK_CODEX");
        std::env::remove_var("HANLIN_TEST_REC");
    }
}

#[test]
fn autonomousparams() {
    let _guard = lockenv();
    let dir = tempdir().expect("tempdir");
    let agy = dir.path().join("agy.py");
    let codex = dir.path().join("codex.py");
    let rec = dir.path().join("rec.json");
    let agysrc = r#"import json, os, sys
open(os.environ["HANLIN_TEST_REC"], "w").write(json.dumps({"policy": os.environ.get("HANLIN_POLICY")}))
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"): send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "a2", "models": {"currentModelId": "from-open"}}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {"currentModelId": "  "}})
"#;
    let codexsrc = r#"import json, os, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "m"}})
    elif meth in ("thread/start", "thread/resume"):
        open(os.environ["HANLIN_TEST_REC"], "w").write(json.dumps({"policy": os.environ.get("HANLIN_POLICY"), "params": m["params"]}))
        send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "c2"}, "model": "confirmed-c2"}})
    elif meth in ("turn/start", "turn/steer"):
        error = json.loads(m["params"]["input"][0]["text"])
        if meth == "turn/steer" or "rpc" in error:
            send({"id": rid, "error": error.get("rpc", error)})
            continue
        turn = {"id": "t1", "status": "failed", "error": error}
        send({"id": rid, "result": {"turn": {"id": "t1"}}})
        if "hold" not in error:
            send({"method": "turn/completed", "params": {"threadId": "c2", "turn": turn}})
"#;
    fs::write(&agy, agysrc).expect("agy");
    fs::write(&codex, codexsrc).expect("codex");
    unsafe {
        std::env::set_var("HANLIN_MOCK_AGY", &agy);
        std::env::set_var("HANLIN_MOCK_CODEX", &codex);
        std::env::set_var("HANLIN_TEST_REC", &rec);
    }
    let mut sa = Session::connect(boot(Vendor::Agy, "m1", Policy::Autonomous)).expect("agy");
    assert_eq!(sa.identity().1, None);
    let arec: Value = serde_json::from_str(&fs::read_to_string(&rec).expect("r")).expect("j");
    assert_eq!(arec["policy"], "autonomous");
    sa.shutdown();

    let mut sc = Session::connect(boot(Vendor::Codex, "m2", Policy::Autonomous)).expect("codex");
    assert_eq!(sc.identity().1, Some("confirmed-c2"));
    let crec: Value = serde_json::from_str(&fs::read_to_string(&rec).expect("r")).expect("j");
    assert_eq!(crec["policy"], "autonomous");
    assert_eq!(crec["params"]["approvalPolicy"], "never");
    assert_eq!(crec["params"]["sandbox"], "danger-full-access");
    verdict::examples(&mut sc);
    sc.shutdown();
    unsafe {
        std::env::remove_var("HANLIN_MOCK_AGY");
        std::env::remove_var("HANLIN_MOCK_CODEX");
        std::env::remove_var("HANLIN_TEST_REC");
    }
}

#[test]
fn restart() {
    let _guard = lockenv();
    let dir = tempdir().expect("tempdir");
    let script = dir.path().join("codex.py");
    let source = r#"import json, sys
def send(o): print(json.dumps(o), flush=True)
steps = iter(["initialize", "thread/start", "turn/start", "turn/steer", "turn/start"])
for raw in sys.stdin:
    m = json.loads(raw)
    if m["method"] == "initialized": continue
    meth = next(steps)
    assert m["method"] == meth, m
    rid = m["id"]
    if meth == "initialize": send({"id": rid, "result": {"userAgent": "m"}})
    elif meth == "thread/start": send({"id": rid, "result": {"thread": {"id": "c1"}}})
    elif meth == "turn/steer": send({"id": rid, "error": {"message": "steer rejected"}})
    elif m["params"]["input"][0]["text"] == "first":
        send({"id": rid, "result": {"turn": {"id": "t1"}}})
    else:
        send({"method": "turn/completed", "params": {"threadId": "c1", "turn": {"id": "t1"}}})
        send({"id": rid, "error": {"message": "subscription rate limit reached"}})
        break
"#;
    fs::write(&script, source).expect("mock");
    unsafe { std::env::set_var("HANLIN_MOCK_CODEX", &script) };
    let session = Session::connect(boot(Vendor::Codex, "m2", Policy::Autonomous));
    unsafe { std::env::remove_var("HANLIN_MOCK_CODEX") };
    let mut session = session.expect("codex");
    assert_eq!(session.send("first").expect("send"), Delivery::Queued);
    assert!(matches!(next(&mut session), Event::Started(_)));
    assert_eq!(session.send("second").expect("steer"), Delivery::Queued);
    assert_eq!(next(&mut session), Event::Completed(None));
    assert!(matches!(next(&mut session), Event::Limited(_)));
    assert_eq!(next(&mut session), Event::Closed);
    session.shutdown();
}

#[test]
fn confirmation() {
    let _guard = lockenv();
    let dir = tempdir().expect("tempdir");
    let agy = dir.path().join("agy.py");
    let src = r#"import json, sys
with open("case.json") as source: case = json.load(source)
steps = iter(["initialize", case["open"], "session/set_model", "session/prompt"])
for raw in sys.stdin:
    m = json.loads(raw)
    meth = m["method"]
    assert meth == next(steps), m
    params = m["params"]
    if meth == "initialize":
        result = {"protocolVersion": 1}
    elif meth in ("session/new", "session/load"):
        assert params.get("sessionId") == case["resume"], params
        result = {"sessionId": "a3", "models": {"currentModelId": "gemini-4-neon-high"}}
    elif meth == "session/set_model":
        assert params == {"sessionId": "a3", "modelId": case["model"]}, params
        result = {} if case["confirmed"] is None else {"modelId": case["confirmed"]}
    else:
        assert params == {"sessionId": "a3", "prompt": [{"type": "text", "text": "hi"}]}, params
        result = {"stopReason": "end_turn"}
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": result}), flush=True)
"#;
    fs::write(&agy, src).expect("agy");
    unsafe { std::env::set_var("HANLIN_MOCK_AGY", &agy) };
    let medium = "gemini-4-neon-medium";
    let high = "gemini-4-neon-high";
    for (open, resume) in [("session/new", None), ("session/load", Some("a3"))] {
        for (model, confirmed) in [(medium, None), (high, None), (medium, Some(medium))] {
            let case =
                json!({"open": open, "resume": resume, "model": model, "confirmed": confirmed});
            fs::write(dir.path().join("case.json"), case.to_string()).expect("case");
            let mut config = boot(Vendor::Agy, model, Policy::Autonomous);
            config.cwd = dir.path().to_path_buf();
            config.resume = resume.map(str::to_owned);
            let mut session = Session::connect(config).expect("agy");
            assert_eq!(session.identity(), ("a3", confirmed), "{open} {model}");
            assert_eq!(session.send("hi").expect("send"), Delivery::Queued);
            assert!(matches!(next(&mut session), Event::Started(_)));
            assert!(matches!(next(&mut session), Event::Completed(_)));
            assert!(!session.busy());
            session.shutdown();
        }
    }
    unsafe { std::env::remove_var("HANLIN_MOCK_AGY") };
}

#[test]
fn handshakeauth() {
    let _guard = lockenv();
    let dir = tempdir().expect("tempdir");
    let agy = dir.path().join("agy.py");
    let codex = dir.path().join("codex.py");
    let agysrc = r#"import json, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"): send({"jsonrpc": "2.0", "id": 99, "method": "session/request_permission", "params": {}})
"#;
    let codexsrc = r#"import json, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "m"}})
    elif meth in ("thread/start", "thread/resume"): send({"jsonrpc": "2.0", "id": 88, "method": "item/commandExecution/requestApproval", "params": {}})
"#;
    fs::write(&agy, agysrc).expect("agy");
    fs::write(&codex, codexsrc).expect("codex");
    unsafe {
        std::env::set_var("HANLIN_MOCK_AGY", &agy);
        std::env::set_var("HANLIN_MOCK_CODEX", &codex);
    }
    let t1 = Instant::now();
    let e1 = Session::connect(boot(Vendor::Agy, "m1", Policy::Inherit))
        .err()
        .expect("agy auth");
    assert!(t1.elapsed() < Duration::from_secs(3) && e1.class == Class::Policy);
    assert!(e1.detail.contains("auth"));

    let t2 = Instant::now();
    let e2 = Session::connect(boot(Vendor::Codex, "m2", Policy::Inherit))
        .err()
        .expect("codex auth");
    assert!(t2.elapsed() < Duration::from_secs(3) && e2.class == Class::Policy);
    assert!(e2.detail.contains("auth"));
    unsafe {
        std::env::remove_var("HANLIN_MOCK_AGY");
        std::env::remove_var("HANLIN_MOCK_CODEX");
    }
}

#[test]
fn execution() {
    let _guard = lockenv();
    for (vendor, mock) in [
        (Vendor::Codex, "HANLIN_MOCK_CODEX"),
        (Vendor::Agy, "HANLIN_MOCK_AGY"),
        (Vendor::Grok, "HANLIN_MOCK_GROK"),
    ] {
        for (case, terminal) in [
            ("silent", Delivery::Unknown),
            ("request rejected", Delivery::Failed),
            ("authentication required", Delivery::Auth),
            ("quota exhausted", Delivery::Limited),
            ("confirmed", Delivery::Completed),
        ] {
            controlled::run(vendor, mock, case, terminal);
        }
    }
}
