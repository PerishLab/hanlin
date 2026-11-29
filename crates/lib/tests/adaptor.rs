use hanlin::adaptor::{Boot, Event, Session};
use hanlin::error::Class;
use hanlin::model::{Policy, Vendor};
use serde_json::Value;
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

fn nextevent(sess: &mut Session) -> Event {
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
    }
}

#[test]
fn inheritpermission() {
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
    assert!(matches!(nextevent(&mut sa), Event::Auth(_)));
    assert!(!sa.busy());
    sa.shutdown();

    let mut sc = Session::connect(boot(Vendor::Codex, "m2", Policy::Inherit)).expect("codex");
    assert_eq!(sc.identity().1, None);
    let crec: Value = serde_json::from_str(&fs::read_to_string(&rec).expect("r")).expect("j");
    assert_eq!(crec["policy"], "inherit");
    assert!(crec["params"].get("approvalPolicy").is_none());
    assert!(crec["params"].get("sandbox").is_none());
    sc.send("hi").expect("send");
    assert!(matches!(nextevent(&mut sc), Event::Auth(_)));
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
"#;
    fs::write(&agy, agysrc).expect("agy");
    fs::write(&codex, codexsrc).expect("codex");
    unsafe {
        std::env::set_var("HANLIN_MOCK_AGY", &agy);
        std::env::set_var("HANLIN_MOCK_CODEX", &codex);
        std::env::set_var("HANLIN_TEST_REC", &rec);
    }
    let mut sa = Session::connect(boot(Vendor::Agy, "m1", Policy::Autonomous)).expect("agy");
    assert_eq!(sa.identity().1, Some("from-open"));
    let arec: Value = serde_json::from_str(&fs::read_to_string(&rec).expect("r")).expect("j");
    assert_eq!(arec["policy"], "autonomous");
    sa.shutdown();

    let mut sc = Session::connect(boot(Vendor::Codex, "m2", Policy::Autonomous)).expect("codex");
    assert_eq!(sc.identity().1, Some("confirmed-c2"));
    let crec: Value = serde_json::from_str(&fs::read_to_string(&rec).expect("r")).expect("j");
    assert_eq!(crec["policy"], "autonomous");
    assert_eq!(crec["params"]["approvalPolicy"], "never");
    assert_eq!(crec["params"]["sandbox"], "danger-full-access");
    sc.shutdown();
    unsafe {
        std::env::remove_var("HANLIN_MOCK_AGY");
        std::env::remove_var("HANLIN_MOCK_CODEX");
        std::env::remove_var("HANLIN_TEST_REC");
    }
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
