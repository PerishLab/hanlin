use crate::{boot, event, lockenv, next};
use hanlin::adaptor::{Event, Session};
use hanlin::model::{Delivery, Policy, Vendor};
use std::fs;
use std::thread;
use std::time::Duration;
use tempfile::tempdir;

#[test]
fn refusal() {
    let _guard = lockenv();
    let dir = tempdir().expect("tempdir");
    let agy = dir.path().join("agy.py");
    let codex = dir.path().join("codex.py");
    let log = dir.path().join("calls.json");
    let agysrc = r#"import json, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth == "session/new": send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "a-pol"}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        send({"jsonrpc": "2.0", "id": rid, "error": json.loads(m["params"]["prompt"][0]["text"])})
"#;
    let codexsrc = r#"import json, os, sys
calls = []
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth != "initialized":
        calls.append(meth)
        open(os.environ["HANLIN_TEST_REC"], "w").write(json.dumps(calls))
    if meth == "initialize": send({"id": rid, "result": {"userAgent": "m"}})
    elif meth == "thread/start": send({"id": rid, "result": {"thread": {"id": "c-pol"}}})
    elif meth == "turn/start": send({"id": rid, "result": {"turn": {"id": "t-1"}}})
    elif meth == "turn/steer":
        send({"id": rid, "error": {
            "code": -32600,
            "data": {"error": {
                "type": "invalid_request_error",
                "code": "invalid_prompt",
                "message": "Invalid prompt: we've limited access to this content for safety reasons."
            }}
        }})
"#;
    fs::write(&agy, agysrc).expect("agy");
    fs::write(&codex, codexsrc).expect("codex");
    unsafe {
        std::env::set_var("HANLIN_MOCK_AGY", &agy);
        std::env::set_var("HANLIN_MOCK_CODEX", &codex);
        std::env::set_var("HANLIN_TEST_REC", &log);
    }

    let mut sa = Session::connect(boot(Vendor::Agy, "m1", Policy::Autonomous)).expect("agy");
    sa.send(r#"{"code":-32000,"data":{"error":{"code":"PROHIBITED_CONTENT","message":"blocked by safety filter"}}}"#)
        .expect("send");
    let first = event(&mut sa);
    let Event::Policy(detail) = first else {
        panic!("expected policy event, got {first:?}");
    };
    assert!(detail.contains("stage=session/prompt"), "{detail}");
    assert!(detail.contains("code=PROHIBITED_CONTENT"), "{detail}");

    sa.send(r#"{"code":-32600,"data":{"error":{"code":"invalid_prompt","message":"Invalid prompt: flagged as potentially violating our usage policy"}}}"#)
        .expect("send");
    assert!(matches!(
        event(&mut sa),
        Event::Policy(detail) if detail.contains("code=invalid_prompt")
    ));
    sa.send(r#"{"code":-32600,"data":{"error":{"code":"invalid_prompt","message":"prompt must be a non-empty string"}}}"#)
        .expect("send");
    assert!(matches!(event(&mut sa), Event::Failed(_)));
    sa.send(r#"{"code":-32603,"data":{"status":429,"message":"Too many requests"}}"#)
        .expect("send");
    assert!(matches!(event(&mut sa), Event::Limited(_)));
    sa.send(r#"{"code":-32603,"data":{"httpStatusCode":429,"message":"moderation service rate limit exceeded"}}"#)
        .expect("send");
    assert!(matches!(event(&mut sa), Event::Limited(_)));
    sa.send(r#"{"code":-32600,"data":{"error":{"code":"invalid_prompt","message":"Invalid type for safety_identifier"}}}"#)
        .expect("send");
    assert!(matches!(event(&mut sa), Event::Failed(_)));
    sa.shutdown();

    let mut sc = Session::connect(boot(Vendor::Codex, "m2", Policy::Autonomous)).expect("codex");
    assert_eq!(sc.send("first").expect("start"), Delivery::Queued);
    assert!(matches!(next(&mut sc), Event::Started(_)));
    assert_eq!(sc.send("steer").expect("steer"), Delivery::Queued);
    let steered = next(&mut sc);
    let Event::Policy(detail) = steered else {
        panic!("expected policy event on steer, got {steered:?}");
    };
    assert!(detail.contains("stage=turn/steer"), "{detail}");
    assert!(detail.contains("code=invalid_prompt"), "{detail}");
    assert!(!sc.busy());
    thread::sleep(Duration::from_millis(100));
    sc.shutdown();

    let calls: Vec<String> =
        serde_json::from_str(&fs::read_to_string(&log).expect("log")).expect("json");
    assert_eq!(
        calls,
        vec!["initialize", "thread/start", "turn/start", "turn/steer"]
    );

    unsafe {
        std::env::remove_var("HANLIN_MOCK_AGY");
        std::env::remove_var("HANLIN_MOCK_CODEX");
        std::env::remove_var("HANLIN_TEST_REC");
    }
}
