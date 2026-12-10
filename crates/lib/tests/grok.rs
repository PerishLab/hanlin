use hanlin::adaptor::{Boot, Event, Session};
use hanlin::engine::Request;
use hanlin::error::Class;
use hanlin::model::{Candidate, Delivery, Policy, Tier, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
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

fn boot(vendor: Vendor, model: &str, effort: Option<&str>, policy: Policy) -> Boot {
    Boot {
        vendor,
        model: model.to_owned(),
        effort: effort.map(str::to_owned),
        cwd: Path::new(".").to_path_buf(),
        primer: "rules-primer".to_owned(),
        resume: None,
        policy,
        env: Default::default(),
    }
}

#[test]
fn handoff() {
    let _guard = lockenv();
    let dir = tempdir().expect("tempdir");
    let grok = dir.path().join("grok.py");
    let rec = dir.path().join("rec.json");
    let src = r#"import json, os, sys
log = {"policy": os.environ.get("HANLIN_POLICY"), "effort": os.environ.get("HANLIN_EFFORT"), "calls": []}
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def save(): open(os.environ["HANLIN_TEST_REC"], "w").write(json.dumps(log))
first = None
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    log["calls"].append({"method": meth, "params": m.get("params")}); save()
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth == "session/new": send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "g-1", "models": {"currentModelId": "pre-default"}}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {"_meta": {"model": {"Ok": "grok-5-confirmed"}}}})
    elif meth == "session/set_config_option":
        assert isinstance(m["params"]["value"], str) and m["params"]["value"] == log["effort"]
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        text = m["params"]["prompt"][0]["text"]
        if text.startswith("{"):
            send({"jsonrpc": "2.0", "id": rid, "error": json.loads(text)})
            continue
        if first is None: first = rid
        else:
            send({"jsonrpc": "2.0", "id": first, "result": {"stopReason": "end_turn"}})
            send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
            first = None
"#;
    fs::write(&grok, src).expect("grok");
    unsafe {
        std::env::set_var("HANLIN_MOCK_GROK", &grok);
        std::env::set_var("HANLIN_TEST_REC", &rec);
    }
    let b = boot(Vendor::Grok, "grok-5", Some("high"), Policy::Autonomous);
    let mut sess = Session::connect(b).expect("connect");
    assert_eq!(sess.identity(), ("g-1", Some("grok-5-confirmed")));
    assert!(!sess.busy());

    assert_eq!(sess.send("first").expect("s1"), Delivery::Started);
    assert!(sess.busy());
    assert_eq!(sess.send("second").expect("s2"), Delivery::Queued);
    assert_eq!(
        event(&mut sess),
        Event::Accepted("prompt handoff".to_owned())
    );
    assert!(sess.busy());
    assert_eq!(event(&mut sess), Event::Completed(None));
    assert!(!sess.busy());
    sess.send(r#"{"code":-32000,"message":"action required"}"#)
        .expect("send");
    assert!(matches!(event(&mut sess), Event::Auth(_)));
    sess.send(r#"{"code":-32603,"data":{"status":429}}"#)
        .expect("send");
    assert!(matches!(event(&mut sess), Event::Limited(_)));
    sess.send(
        r#"{"code":-32000,"message":"error 429","data":{"error":{"type":"moderation_blocked"}}}"#,
    )
    .expect("send");
    assert!(
        matches!(event(&mut sess), Event::Failed(detail) if detail.starts_with("policy refusal:"))
    );
    sess.shutdown();

    let saved: Value = serde_json::from_str(&fs::read_to_string(&rec).expect("r")).expect("j");
    assert_eq!(saved["policy"], "autonomous");
    assert_eq!(saved["effort"], "high");
    let calls = saved["calls"].as_array().expect("calls");
    assert_eq!(calls[1]["method"], "session/new");
    assert_eq!(calls[1]["params"]["_meta"]["rules"], "rules-primer");
    assert_eq!(calls[1]["params"]["_meta"]["yoloMode"], true);
    assert_eq!(calls[2]["method"], "session/set_model");
    assert_eq!(calls[3]["method"], "session/set_config_option");
    assert_eq!(calls[3]["params"]["configId"], "reasoning_effort");
    assert_eq!(calls[3]["params"]["value"], "high");

    unsafe {
        std::env::remove_var("HANLIN_MOCK_GROK");
        std::env::remove_var("HANLIN_TEST_REC");
    }
}

#[test]
fn loadwithoutid() {
    let _guard = lockenv();
    let dir = tempdir().expect("tempdir");
    let grok = dir.path().join("grok.py");
    let rec = dir.path().join("rec.json");
    let src = r#"import json, os, sys
log = {"calls": []}
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    log["calls"].append({"method": meth, "params": m.get("params")})
    open(os.environ["HANLIN_TEST_REC"], "w").write(json.dumps(log))
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth == "session/load": send({"jsonrpc": "2.0", "id": rid, "result": {"models": {"currentModelId": "pre-model"}}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {}})
"#;
    fs::write(&grok, src).expect("grok");
    unsafe {
        std::env::set_var("HANLIN_MOCK_GROK", &grok);
        std::env::set_var("HANLIN_TEST_REC", &rec);
    }
    let mut b = boot(Vendor::Grok, "grok-5", None, Policy::Inherit);
    b.resume = Some("keep-sid-77".to_owned());
    let mut sess = Session::connect(b).expect("load");
    assert_eq!(sess.identity(), ("keep-sid-77", None));
    sess.shutdown();

    let saved: Value = serde_json::from_str(&fs::read_to_string(&rec).expect("r")).expect("j");
    let calls = saved["calls"].as_array().expect("calls");
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[1]["method"], "session/load");
    assert_eq!(calls[1]["params"]["sessionId"], "keep-sid-77");
    assert_eq!(calls[1]["params"]["_meta"], serde_json::json!({}));

    unsafe {
        std::env::remove_var("HANLIN_MOCK_GROK");
        std::env::remove_var("HANLIN_TEST_REC");
    }
}

#[test]
fn inheritandcodexeffort() {
    let _guard = lockenv();
    let dir = tempdir().expect("tempdir");
    let ghand = dir.path().join("ghand.py");
    let gturn = dir.path().join("gturn.py");
    let codex = dir.path().join("codex.py");
    let rec = dir.path().join("rec.json");
    let hsrc = r#"import json, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth == "session/new": send({"jsonrpc": "2.0", "id": 77, "method": "session/request_permission", "params": {}})
"#;
    let tsrc = r#"import json, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth == "session/new": send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "g-auth"}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {"modelId": "grok-5"}})
    elif meth == "session/prompt": send({"jsonrpc": "2.0", "id": 88, "method": "session/request_permission", "params": {}})
"#;
    let csrc = r#"import json, os, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "m"}})
    elif meth == "thread/start":
        open(os.environ["HANLIN_TEST_REC"], "w").write(json.dumps({"effort": os.environ.get("HANLIN_EFFORT")}))
        send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "c-eff"}, "model": "gpt-6.2-sol"}})
"#;
    fs::write(&ghand, hsrc).expect("ghand");
    fs::write(&gturn, tsrc).expect("gturn");
    fs::write(&codex, csrc).expect("codex");
    unsafe {
        std::env::set_var("HANLIN_MOCK_GROK", &ghand);
        std::env::set_var("HANLIN_MOCK_CODEX", &codex);
        std::env::set_var("HANLIN_TEST_REC", &rec);
    }
    let err = Session::connect(boot(Vendor::Grok, "grok-5", None, Policy::Inherit))
        .err()
        .expect("handshake auth");
    assert_eq!(err.class, Class::Policy);
    assert!(err.detail.contains("auth"));

    unsafe {
        std::env::set_var("HANLIN_MOCK_GROK", &gturn);
    }
    let mut sg = Session::connect(boot(Vendor::Grok, "grok-5", None, Policy::Inherit)).expect("gt");
    assert_eq!(sg.identity(), ("g-auth", Some("grok-5")));
    sg.send("run").expect("send");
    assert!(matches!(event(&mut sg), Event::Auth(_)));
    assert!(!sg.busy());
    sg.shutdown();

    let mut sc = Session::connect(boot(
        Vendor::Codex,
        "gpt-6.2-sol",
        Some("xhigh"),
        Policy::Autonomous,
    ))
    .expect("codex");
    let crec: Value = serde_json::from_str(&fs::read_to_string(&rec).expect("r")).expect("j");
    assert_eq!(crec["effort"], "xhigh");
    sc.shutdown();

    unsafe {
        std::env::remove_var("HANLIN_MOCK_GROK");
        std::env::remove_var("HANLIN_MOCK_CODEX");
        std::env::remove_var("HANLIN_TEST_REC");
    }
}

#[rustfmt::skip]
fn cand(vendor: Vendor, model: &str, healthy: bool) -> Candidate {
    Candidate { vendor, model: model.to_owned(), effort: None, healthy }
}
#[rustfmt::skip]
fn req(form: &str, seat: &str, worker: &str, tpl: &str) -> Request {
    Request {
        formation: form.to_owned(), seat: seat.to_owned(), worker: worker.to_owned(), role: None,
        template: tpl.to_owned(), tier: None, pin: None, entry: "resident".to_owned(),
        confirmed: None, session: None, cwd: None, distinct: false,
    }
}
#[rustfmt::skip]
fn triad() -> Vec<(String, String)> {
    vec![
        ("a1".to_owned(), "author".to_owned()), ("a2".to_owned(), "author".to_owned()),
        ("verifier".to_owned(), "verifier".to_owned()),
    ]
}
#[rustfmt::skip]
fn pool(store: &mut Store, name: &str, supply: Vec<Candidate>) {
    store.define(Spec {
        name: name.to_owned(), summary: "t".to_owned(), tier: Some(Tier::Standard),
        supply, charter: None, policy: Some(Policy::Autonomous),
    }).expect("pool");
}
#[rustfmt::skip]
fn trio(s: &mut Store, form: &str, tpl: &str) -> (Vendor, Vendor, Vendor) {
    s.setdistinct(form, true).expect("distinct");
    (
        s.bind(req(form, "a1", "w1", tpl)).expect("a1").snapshot.vendor,
        s.bind(req(form, "a2", "w2", tpl)).expect("a2").snapshot.vendor,
        s.bind(req(form, "verifier", "wv", tpl)).expect("v").snapshot.vendor,
    )
}
#[test]
#[rustfmt::skip]
fn reservation() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        let dual = vec![cand(Vendor::Agy, "m1", true), cand(Vendor::Codex, "m2", true)];
        let three = vec![cand(Vendor::Agy, "m1", true), cand(Vendor::Codex, "m2", true), cand(Vendor::Grok, "m3", true)];
        pool(s, "dual", dual);
        s.create("f1", "g", triad())?;
        assert_eq!(trio(s, "f1", "dual"), (Vendor::Agy, Vendor::Agy, Vendor::Codex));
        pool(s, "sick", three.clone());
        s.health("sick", Vendor::Grok, false)?;
        s.create("f2", "g", triad())?;
        assert_eq!(trio(s, "f2", "sick"), (Vendor::Agy, Vendor::Agy, Vendor::Codex));
        pool(s, "full", three);
        s.create("f3", "g", triad())?;
        assert_eq!(trio(s, "f3", "full"), (Vendor::Agy, Vendor::Codex, Vendor::Grok));
        s.create("f4", "g", triad())?;
        s.setdistinct("f4", true)?;
        s.bind(req("f4", "a1", "w0", "dual"))?;
        let mut vp = req("f4", "verifier", "wv", "dual");
        vp.pin = Some((Vendor::Codex, "m2".to_owned(), None));
        s.bind(vp)?;
        assert_eq!(s.bind(req("f4", "a2", "w2", "dual"))?.snapshot.vendor, Vendor::Agy);
        pool(s, "mono", vec![cand(Vendor::Agy, "m1", true)]);
        s.create("fe", "g", vec![("author".to_owned(), "author".to_owned()), ("verifier".to_owned(), "verifier".to_owned())])?;
        s.bind(req("fe", "author", "wa", "mono"))?;
        s.setdistinct("fe", true)?;
        let err = s.bind(req("fe", "verifier", "wv", "mono")).expect_err("mono");
        assert_eq!(err.class, Class::Policy);
        assert!(err.detail.contains("no distinct-vendor healthy candidate"));
        pool(s, "dead", vec![cand(Vendor::Agy, "m1", false)]);
        s.create("fd", "g", vec![("author".to_owned(), "author".to_owned())])?;
        let dead = s.bind(req("fd", "author", "wa", "dead")).expect_err("dead");
        assert_eq!(dead.class, Class::Policy);
        assert!(dead.detail.contains("no healthy candidate in template"));
        Ok(())
    }).expect("reservepick");
}
