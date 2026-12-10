use hanlin::adaptor::{Boot, Event, Session};
use hanlin::error::Class;
use hanlin::model::{Policy, Vendor};

#[path = "policy/evidence.rs"]
mod evidence;
#[path = "policy/tokens.rs"]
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
    assert!(matches!(event(&mut sa), Event::Auth(_)));
    assert!(!sa.busy());
    sa.shutdown();

    let mut sc = Session::connect(boot(Vendor::Codex, "m2", Policy::Inherit)).expect("codex");
    assert_eq!(sc.identity().1, None);
    let crec: Value = serde_json::from_str(&fs::read_to_string(&rec).expect("r")).expect("j");
    assert_eq!(crec["policy"], "inherit");
    assert!(crec["params"].get("approvalPolicy").is_none());
    assert!(crec["params"].get("sandbox").is_none());
    sc.send("hi").expect("send");
    assert!(matches!(event(&mut sc), Event::Auth(_)));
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
    examples(&mut sc);
    sc.shutdown();
    unsafe {
        std::env::remove_var("HANLIN_MOCK_AGY");
        std::env::remove_var("HANLIN_MOCK_CODEX");
        std::env::remove_var("HANLIN_TEST_REC");
    }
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
            session.send("hi").expect("send");
            assert!(matches!(event(&mut session), Event::Completed(_)));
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

fn examples(session: &mut Session) {
    let refusal = "This content was flagged for possible cybersecurity risk... If you're doing authorized security work...";
    let ordinary = "The operator couldn't generate or iterate over the crate, migrate or enumerate its accurate records, or find the authorized author or authority";
    for (message, expected) in [
        (refusal, "policy"),
        ("Safety policy blocked (401, quota exceeded)", "policy"),
        (ordinary, "failed"),
        ("error log in crate x401, identifier 4290", "failed"),
        ("429", "limited"),
        ("RATE-limit exceeded", "limited"),
        ("quota exhausted", "limited"),
        ("Too many requests", "limited"),
        ("Usage cap reached", "limited"),
        ("401", "auth"),
        ("403", "auth"),
        ("unauthorized", "auth"),
        ("invalid API key", "auth"),
        ("authentication required", "auth"),
        ("please login", "auth"),
        ("not logged in", "auth"),
    ] {
        verdict(session, &json!({"message": message}).to_string(), expected);
    }
    for (code, message, expected) in [
        ("usageLimitExceeded", "401", "limited"),
        ("unauthorized", "429", "auth"),
        ("cyberPolicy", "429", "policy"),
    ] {
        let error = json!({"codexErrorInfo": code, "message": message});
        verdict(session, &error.to_string(), expected);
    }
    let upstream = r#"{"codexErrorInfo":{"httpConnectionFailed":{"httpStatusCode":429}}}"#;
    verdict(session, upstream, "limited");
    for (error, expected) in [
        (
            r#"{"rpc":{"code":-32000,"data":{"requestId":429}}}"#,
            "failed",
        ),
        (r#"{"rpc":{"code":-32603,"data":{"status":401}}}"#, "auth"),
    ] {
        verdict(session, error, expected);
    }
    let refusal = r#"{"message":"policy refusal: blocked"}"#;
    session.send(refusal).expect("send");
    let expected = Event::Failed("policy refusal: blocked".to_owned());
    assert_eq!(event(session), expected);
    session.send(r#"{"hold":true}"#).expect("start");
    verdict(
        session,
        r#"{"code":403,"message":"safety system"}"#,
        "policy",
    );
    assert!(!session.busy());
}

fn verdict(session: &mut Session, error: &str, expected: &str) {
    session.send(error).expect("send");
    let kind = match event(session) {
        Event::Auth(_) => "auth",
        Event::Limited(_) => "limited",
        Event::Failed(detail) if detail.starts_with("policy refusal:") => "policy",
        Event::Failed(_) => "failed",
        other => panic!("unexpected event for {error}: {other:?}"),
    };
    assert_eq!(kind, expected, "{error}");
}
