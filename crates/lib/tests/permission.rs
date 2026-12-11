use hanlin::adaptor::{Boot, Event, Session};
use hanlin::model::{Policy, Vendor};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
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

fn boot(vendor: Vendor, policy: Policy) -> Boot {
    Boot {
        vendor,
        model: "m".to_owned(),
        effort: None,
        cwd: Path::new(".").to_path_buf(),
        primer: "p".to_owned(),
        resume: None,
        policy,
        env: Default::default(),
    }
}

fn wipe() {
    unsafe {
        std::env::remove_var("HANLIN_MOCK_AGY");
        std::env::remove_var("HANLIN_MOCK_GROK");
        std::env::remove_var("HANLIN_TEST_REC");
        std::env::remove_var("HANLIN_CASE");
    }
}

fn record(path: &Path) -> Value {
    let start = Instant::now();
    loop {
        if let Ok(text) = fs::read_to_string(path)
            && let Ok(val) = serde_json::from_str(&text)
        {
            return val;
        }
        assert!(start.elapsed() < Duration::from_secs(3), "record timeout");
        thread::sleep(Duration::from_millis(20));
    }
}

#[rustfmt::skip]
const SRC: &str = r#"import json, os, sys
def send(o):
    sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
case = os.environ.get("HANLIN_CASE", "")
pid = None
for raw in sys.stdin:
    m = json.loads(raw)
    rid, meth = m.get("id"), m.get("method")
    if meth == "initialize":
        send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"):
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "s1"}})
    elif meth == "session/set_model":
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        pid = rid
        if case == "custom":
            send({"jsonrpc": "2.0", "id": 7, "method": "custom/prompt", "params": {}})
        else:
            params = {}
            if case == "options":
                params = {"options": [
                    {"optionId": "deny", "kind": "reject_once"},
                    {"optionId": "allow_once", "kind": "allow_once"},
                ]}
            send({"jsonrpc": "2.0", "id": 7, "method": "session/request_permission", "params": params})
    elif meth is None:
        open(os.environ["HANLIN_TEST_REC"], "w").write(json.dumps({"replies": [m]}))
        outcome = (m.get("result") or {}).get("outcome", {})
        if pid is not None and outcome.get("outcome") == "selected":
            send({"jsonrpc": "2.0", "id": pid, "result": {"stopReason": "end_turn"}})
            pid = None
"#;

fn cycle(vendor: Vendor, policy: Policy, case: &str) -> (Event, bool, Value) {
    wipe();
    let dir = tempdir().expect("tempdir");
    let script = dir.path().join("mock.py");
    let rec: PathBuf = dir.path().join("rec.json");
    fs::write(&script, SRC).expect("script");
    let key = if vendor == Vendor::Agy {
        "HANLIN_MOCK_AGY"
    } else {
        "HANLIN_MOCK_GROK"
    };
    unsafe {
        std::env::set_var(key, &script);
        std::env::set_var("HANLIN_TEST_REC", &rec);
        std::env::set_var("HANLIN_CASE", case);
    }
    let mut sess = Session::connect(boot(vendor, policy)).expect("connect");
    sess.send("go").expect("send");
    if case != "custom" {
        assert!(matches!(event(&mut sess), Event::Started(_)), "{vendor:?}");
    }
    let ev = event(&mut sess);
    let busy = sess.busy();
    let saved = record(&rec);
    sess.shutdown();
    wipe();
    (ev, busy, saved)
}

#[test]
fn granted() {
    let _guard = lockenv();
    for vendor in [Vendor::Agy, Vendor::Grok] {
        let (ev, busy, rec) = cycle(vendor, Policy::Autonomous, "options");
        assert!(matches!(ev, Event::Completed(_)), "{vendor:?} {ev:?}");
        assert!(!busy, "{vendor:?}");
        let reply = &rec["replies"][0];
        assert_eq!(reply["result"]["outcome"]["outcome"], "selected");
        assert_eq!(reply["result"]["outcome"]["optionId"], "allow_once");
        assert!(reply["result"].get("approved").is_none());
    }
}

#[test]
fn fallback() {
    let _guard = lockenv();
    for vendor in [Vendor::Agy, Vendor::Grok] {
        let (ev, busy, rec) = cycle(vendor, Policy::Autonomous, "empty");
        assert!(matches!(ev, Event::Completed(_)), "{vendor:?} {ev:?}");
        assert!(!busy, "{vendor:?}");
        let reply = &rec["replies"][0];
        assert_eq!(reply["result"]["outcome"]["outcome"], "selected");
        assert_eq!(reply["result"]["outcome"]["optionId"], "allow_once");
        assert_eq!(reply["result"]["approved"], true);
    }
}

#[test]
fn rejected() {
    let _guard = lockenv();
    for vendor in [Vendor::Agy, Vendor::Grok] {
        let (ev, busy, rec) = cycle(vendor, Policy::Inherit, "empty");
        assert!(!busy, "{vendor:?}");
        let Event::Auth(text) = ev else {
            panic!("{vendor:?} {ev:?}");
        };
        assert!(text.contains("inherit policy"), "{text}");
        assert!(text.contains("session/request_permission"), "{text}");
        assert_eq!(
            rec["replies"][0]["result"]["outcome"]["outcome"],
            "cancelled"
        );
    }
}

#[test]
fn unknown() {
    let _guard = lockenv();
    for vendor in [Vendor::Agy, Vendor::Grok] {
        let (ev, busy, rec) = cycle(vendor, Policy::Autonomous, "custom");
        assert!(!busy, "{vendor:?}");
        let text = match ev {
            Event::Unknown(t) | Event::Auth(t) | Event::Failed(t) => t,
            other => panic!("{vendor:?} {other:?}"),
        };
        assert!(text.contains("autonomous policy"), "{text}");
        assert!(text.contains("custom/prompt"), "{text}");
        assert!(!text.contains("inherit policy"), "{text}");
        assert_eq!(rec["replies"][0]["error"]["code"], -32601);
    }
}
