use crate::{boot, event, lockenv};
use hanlin::adaptor::{Boot, Event, Evidence, Session};
use hanlin::error::Class;
use hanlin::model::{Policy, Vendor};
use std::collections::BTreeMap;
use std::fs;
use tempfile::tempdir;

const AGYEV: &str = r#"import json, os, sys
mode = os.environ.get("HANLIN_EV_MODE", "stop")
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize":
        if mode == "bootcrash":
            sys.stderr.write("bad config\n"); sys.stderr.flush(); sys.exit(3)
        send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"):
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "a-ev"}})
    elif meth == "session/set_model":
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "working on patch"}}}})
        if mode == "crash":
            sys.stderr.write("fatal: upstream reset\n"); sys.stderr.flush(); sys.exit(7)
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "max_tokens"}})
"#;

const CODEXEV: &str = r#"import json, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "m"}})
    elif meth == "thread/start": send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "c-ev"}}})
    elif meth == "turn/start":
        send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": "t-1"}}})
        send({"jsonrpc": "2.0", "method": "item/agentMessage/delta", "params": {"threadId": "c-ev", "delta": "checking diff"}})
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "c-ev", "turn": {"id": "t-1", "status": "failed", "error": {"message": "context overflow", "additionalDetails": "limit 128k"}}}})
"#;

const GROKEV: &str = r#"import json, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth == "session/new": send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "g-ev"}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": [{"type": "text", "text": "cannot proceed"}]}}})
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "refusal"}})
"#;

#[test]
fn formatting() {
    let empty = Evidence::default();
    assert_eq!(empty.format(), None);
    assert_eq!(empty.attach("base".to_owned()), "base");
    let huge = "a".repeat(400);
    let ev = Evidence {
        vendor: Some(Vendor::Agy),
        session: Some("s-1".to_owned()),
        stop: Some("end_turn".to_owned()),
        exit: Some("exit 2".to_owned()),
        stderr: Some("line1\n\"quoted\"\tline2".to_owned()),
        output: Some(huge),
    };
    let text = ev.attach("halted".to_owned());
    assert!(text.starts_with("halted (stop=end_turn; exit=exit 2; session=agy:s-1; "));
    assert!(text.contains("stderr=\"line1 'quoted' line2\""));
    assert!(text.contains("last=\"") && text.ends_with("...\")"));
}

#[test]
fn capture() {
    let _guard = lockenv();
    let dir = tempdir().expect("tempdir");
    let agy = dir.path().join("agy.py");
    let codex = dir.path().join("codex.py");
    let grok = dir.path().join("grok.py");
    fs::write(&agy, AGYEV).expect("agy");
    fs::write(&codex, CODEXEV).expect("codex");
    fs::write(&grok, GROKEV).expect("grok");
    unsafe {
        std::env::set_var("HANLIN_MOCK_AGY", &agy);
        std::env::set_var("HANLIN_MOCK_CODEX", &codex);
        std::env::set_var("HANLIN_MOCK_GROK", &grok);
        std::env::set_var("HANLIN_EV_MODE", "stop");
    }

    let mut sa = Session::connect(boot(Vendor::Agy, "m1", Policy::Autonomous)).expect("agy");
    sa.send("hi").expect("send");
    assert_eq!(event(&mut sa), Event::Completed(None));
    let ev = sa.evidence();
    assert_eq!(ev.stop.as_deref(), Some("max_tokens"));
    assert_eq!(ev.output.as_deref(), Some("working on patch"));
    assert_eq!(ev.session.as_deref(), Some("a-ev"));
    sa.shutdown();

    unsafe { std::env::set_var("HANLIN_EV_MODE", "crash") };
    let mut sc = Session::connect(boot(Vendor::Agy, "m1", Policy::Autonomous)).expect("agy");
    sc.send("hi").expect("send");
    assert!(matches!(event(&mut sc), Event::Unknown(_)));
    let ev = sc.evidence();
    assert_eq!(ev.exit.as_deref(), Some("exit 7"));
    assert_eq!(ev.stderr.as_deref(), Some("fatal: upstream reset"));
    assert_eq!(ev.output.as_deref(), Some("working on patch"));
    sc.shutdown();

    unsafe { std::env::set_var("HANLIN_EV_MODE", "bootcrash") };
    let err = Session::connect(boot(Vendor::Agy, "m1", Policy::Autonomous))
        .err()
        .expect("boot crash");
    assert!(err.detail.contains("exit=exit 3"), "{}", err.detail);
    assert!(
        err.detail.contains("stderr=\"bad config\""),
        "{}",
        err.detail
    );

    let mut cx = Session::connect(boot(Vendor::Codex, "m2", Policy::Autonomous)).expect("codex");
    cx.send("hi").expect("send");
    match event(&mut cx) {
        Event::Failed(detail) => {
            assert!(
                detail.contains("turn failed: context overflow (limit 128k)"),
                "{detail}"
            );
        }
        other => panic!("unexpected event: {other:?}"),
    }
    let ev = cx.evidence();
    assert_eq!(ev.stop.as_deref(), Some("failed"));
    assert_eq!(ev.output.as_deref(), Some("checking diff"));
    cx.shutdown();

    let mut gx = Session::connect(boot(Vendor::Grok, "m3", Policy::Autonomous)).expect("grok");
    gx.send("hi").expect("send");
    assert_eq!(event(&mut gx), Event::Completed(None));
    let ev = gx.evidence();
    assert_eq!(ev.stop.as_deref(), Some("refusal"));
    assert_eq!(ev.output.as_deref(), Some("cannot proceed"));
    assert_eq!(ev.session.as_deref(), Some("g-ev"));
    gx.shutdown();

    unsafe {
        std::env::remove_var("HANLIN_MOCK_AGY");
        std::env::remove_var("HANLIN_MOCK_CODEX");
        std::env::remove_var("HANLIN_MOCK_GROK");
        std::env::remove_var("HANLIN_EV_MODE");
    }
}

#[test]
fn layers() {
    let dir = tempdir().expect("temp");
    for vendor in [Vendor::Agy, Vendor::Codex, Vendor::Grok, Vendor::Santi] {
        for depth in ["0", "2", "3", "-1", "invalid", ""] {
            let mut env = BTreeMap::new();
            env.insert("HANLIN_DEPTH".to_owned(), depth.to_owned());
            if vendor == Vendor::Santi {
                env.insert("SANTI_BASE_URL".to_owned(), "http://127.0.0.1:9".to_owned());
            }
            let err = match Session::connect(Boot {
                vendor,
                model: "m".to_owned(),
                effort: None,
                cwd: dir.path().to_path_buf(),
                primer: String::new(),
                resume: None,
                policy: Policy::Autonomous,
                env,
            }) {
                Err(err) => err,
                Ok(_) => panic!("opened {vendor:?} depth {depth}"),
            };
            assert_eq!(err.class, Class::Policy, "{vendor:?} {depth}");
            assert!(
                err.detail.contains("only depth 1 sessions are opened"),
                "{}",
                err.detail
            );
        }
    }
}
