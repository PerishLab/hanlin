mod block;
mod pause;

use super::server::{Mode, Server};
use hanlin::adaptor::{Boot, Event, Session};
use hanlin::model::{Delivery, Policy, Usage, Vendor};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

fn boot(url: &str, cwd: PathBuf, resume: Option<String>, effort: Option<&str>) -> Boot {
    let mut env = BTreeMap::new();
    env.insert("SANTI_BASE_URL".to_owned(), url.to_owned());
    env.insert("SANTI_API_KEY".to_owned(), "secret-tok-99".to_owned());
    env.insert("CUSTOM_FLAG".to_owned(), "enabled".to_owned());
    Boot {
        vendor: Vendor::Santi,
        model: "teamo/mimo/execution".to_owned(),
        effort: effort.map(str::to_owned),
        cwd,
        primer: "Seat charter primer text.".to_owned(),
        resume,
        policy: Policy::Autonomous,
        env,
    }
}

pub(super) fn connect(srv: &Server, dir: &TempDir) -> Session {
    Session::connect(boot(&srv.url, dir.path().to_path_buf(), None, None)).expect("connect")
}

pub(super) fn drain(session: &mut Session) -> Vec<Event> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut out = Vec::new();
    while Instant::now() < deadline {
        if let Some(ev) = session.poll() {
            let terminal = matches!(
                ev,
                Event::Completed(_)
                    | Event::Unknown(_)
                    | Event::Failed(_)
                    | Event::Limited(_)
                    | Event::Auth(_)
            );
            out.push(ev);
            if terminal {
                break;
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    out
}

fn fixture() -> Value {
    let first = json!({"turn": "t-1", "round": {"usage": {"input": 100, "cached": 20, "output": 30, "reasoning": 5}}});
    let second = json!({"id": "final", "turn": "t-1", "round": {"calls": [], "usage": {"input": 50, "output": 15, "reasoning": 10}}});
    let other = json!({"turn": "t-other", "round": {"usage": {"input": 999, "output": 999}}});
    json!({
        "turns": [{"id": "t-1", "status": "completed", "finish": {"span": "final"}}],
        "thinking": [first, second, other]
    })
}

fn expected() -> Event {
    Event::Completed(Some(Usage {
        input: Some(150),
        cached: None,
        output: Some(45),
        reasoning: Some(15),
        written: None,
        total: Some(195),
    }))
}

#[test]
fn fresh() {
    let transitions = json!([{"state": "driving", "turn": "t-1"}]);
    let srv = Server::start(Mode::Complete {
        runtime: fixture(),
        transitions,
    });
    let dir = tempdir().expect("dir");
    let mut sess = Session::connect(boot(&srv.url, dir.path().to_path_buf(), None, Some("high")))
        .expect("connect");
    assert_eq!(sess.identity().0, "str-fresh");
    assert_eq!(
        sess.send("implement feature").expect("send"),
        Delivery::Queued
    );
    assert!(sess.busy());
    let events = drain(&mut sess);
    assert!(!sess.busy());
    assert!(matches!(events.first(), Some(Event::Started(s)) if s.contains("str-fresh")));
    assert_eq!(events.last(), Some(&expected()));
    let ev = sess.evidence();
    assert!(!format!("{ev:?}").contains("secret-tok-99"));
    sess.shutdown();
    let calls = srv.calls();
    assert!(!calls.iter().any(|c| c.method == "DELETE"));
    let create = calls
        .iter()
        .find(|c| c.method == "POST" && c.path == "/api/v1/strands")
        .expect("create");
    assert_eq!(create.auth.as_deref(), Some("Bearer secret-tok-99"));
    assert_eq!(
        create.body,
        Some(
            json!({"inference": {"scenario": "teamo/mimo/execution", "reasoning_effort": "high"}})
        )
    );
    let envs: Vec<(&str, &str)> = calls
        .iter()
        .filter(|c| c.path == "/api/v1/strands/str-fresh/environment")
        .filter_map(|c| c.body.as_ref())
        .filter_map(|b| Some((b.get("name")?.as_str()?, b.get("value")?.as_str()?)))
        .collect();
    assert!(envs.contains(&("HANLIN_DEPTH", "1")));
    assert!(envs.contains(&("CUSTOM_FLAG", "enabled")));
    let cwd = dir.path().display().to_string();
    assert!(envs.contains(&("HANLIN_CWD", cwd.as_str())));
    assert!(!envs.iter().any(|(k, _)| *k == "SANTI_API_KEY"));
    let posted = calls
        .iter()
        .find(|c| c.path == "/api/v1/strands/str-fresh/send")
        .and_then(|c| c.body.as_ref())
        .and_then(|b| b.pointer("/content/0/text"))
        .and_then(Value::as_str)
        .expect("prompt text");
    assert!(posted.contains(&cwd));
    assert!(posted.contains("Seat charter primer text."));
    assert!(posted.contains("implement feature"));
}

#[test]
fn resume() {
    let srv = Server::start(Mode::Complete {
        runtime: json!({"thinking": []}),
        transitions: json!([]),
    });
    let dir = tempdir().expect("dir");
    let mut cfg = boot(
        &srv.url,
        dir.path().to_path_buf(),
        Some("str-reused".to_owned()),
        None,
    );
    cfg.model = "teamo/deepseek/code.review".to_owned();
    let mut sess = Session::connect(cfg).expect("resume");
    assert_eq!(sess.identity().0, "str-reused");
    sess.shutdown();
    let calls = srv.calls();
    assert!(!calls.iter().any(|c| c.path == "/api/v1/strands"));
    assert!(
        !calls
            .iter()
            .any(|c| c.path.ends_with("/stop") || c.method == "DELETE")
    );
    let patch = calls
        .iter()
        .find(|c| c.method == "PATCH" && c.path == "/api/v1/strands/str-reused/inference")
        .expect("patch");
    assert_eq!(
        patch.body,
        Some(json!({"scenario": "teamo/deepseek/code.review", "reasoning_effort": null}))
    );
}

#[test]
fn errors() {
    let dir = tempdir().expect("dir");
    for (code, isauth) in [(401, true), (403, true), (429, false)] {
        let srv = Server::start(Mode::Status(code, r#"{"error":"denied"}"#.to_owned()));
        let mut sess = connect(&srv, &dir);
        sess.send("work").expect("send");
        let events = drain(&mut sess);
        sess.shutdown();
        if isauth {
            assert!(matches!(events.last(), Some(Event::Auth(_))), "{events:?}");
        } else {
            assert!(
                matches!(events.last(), Some(Event::Limited(_))),
                "{events:?}"
            );
        }
    }
    let srv = Server::start(Mode::Failed {
        runtime: json!({
            "thinking": [{"turn": "t-1", "round": {"code": 429}, "error": "quota exceeded"}]
        }),
        receipt: json!({"inbox": "inb-42", "state": "failed", "transitions": [{"turn": "t-1"}]}),
    });
    let mut sess = connect(&srv, &dir);
    sess.send("work").expect("send");
    let events = drain(&mut sess);
    sess.shutdown();
    assert!(
        matches!(events.last(), Some(Event::Limited(msg)) if msg.contains("429")),
        "{events:?}"
    );
}

#[test]
fn redacts() {
    let token = "secret-tok-99";
    let body = format!("{}{}tail", "x".repeat(195), token);
    let srv = Server::start(Mode::Denied(500, body));
    let dir = tempdir().expect("dir");
    let err = Session::connect(boot(&srv.url, dir.path().to_path_buf(), None, None))
        .err()
        .expect("denied create");
    let detail = format!("{err:?}");
    assert!(!detail.contains("secret"), "{detail}");
}

#[test]
fn retries() {
    let srv = Server::start(Mode::Flaky);
    let dir = tempdir().expect("dir");
    let mut sess = connect(&srv, &dir);
    sess.send("work").expect("send");
    let events = drain(&mut sess);
    sess.shutdown();
    assert_eq!(events.last(), Some(&Event::Completed(None)), "{events:?}");
    let calls = srv.calls();
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.method == "GET" && c.path == "/api/v1/receipts/inb-42")
            .count(),
        4
    );
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.method == "POST" && c.path.ends_with("/send"))
            .count(),
        1
    );
}

#[test]
fn disconnect() {
    let srv = Server::start(Mode::Drop);
    let dir = tempdir().expect("dir");
    let mut sess = connect(&srv, &dir);
    sess.send("work").expect("send");
    let events = drain(&mut sess);
    sess.shutdown();
    assert!(
        matches!(events.last(), Some(Event::Unknown(msg)) if msg.contains("str-fresh") && msg.contains("inb-42")),
        "{events:?}"
    );
    let sends = srv
        .calls()
        .into_iter()
        .filter(|c| c.method == "POST" && c.path.ends_with("/send"))
        .count();
    assert_eq!(sends, 1);
}

#[test]
fn oversized() {
    let mut runtime = fixture();
    runtime["messages"] = json!(["x".repeat(40_000)]);
    let transitions = json!([{"state": "driving", "turn": "t-1"}]);
    let mode = Mode::Complete {
        runtime,
        transitions,
    };
    let srv = Server::start(mode);
    let dir = tempdir().expect("dir");
    let mut sess = connect(&srv, &dir);
    assert_eq!(sess.send("go").expect("send"), Delivery::Queued);
    let events = drain(&mut sess);
    assert_eq!(events.last(), Some(&expected()), "{events:?}");
    sess.shutdown();
}

#[test]
fn interrupt() {
    for (mode, lookup) in [
        (Mode::Driving, false),
        (Mode::Turnless, true),
        (Mode::Stalled, false),
    ] {
        let srv = Server::start(mode);
        let dir = tempdir().expect("dir");
        let mut sess = connect(&srv, &dir);
        assert_eq!(sess.send("go").expect("send"), Delivery::Queued);
        until(|| matches!(sess.poll(), Some(Event::Started(_))));
        assert!(sess.busy());
        let start = Instant::now();
        sess.shutdown();
        assert!(start.elapsed() < Duration::from_secs(3));
        sess.shutdown();
        let calls = srv.calls();
        assert_eq!(
            calls
                .iter()
                .filter(|c| c.method == "POST" && c.path == "/api/v1/turns/turn-1/stop")
                .filter(|c| c.auth.as_deref() == Some("Bearer secret-tok-99"))
                .count(),
            1
        );
        assert_eq!(calls.iter().any(|c| c.path.ends_with("/activity")), lookup);
        assert!(!calls.iter().any(|c| c.method == "DELETE"), "{calls:?}");
    }
}

#[test]
fn late() {
    let srv = Server::start(Mode::Delayed);
    let dir = tempdir().expect("dir");
    let mut sess = connect(&srv, &dir);
    sess.send("go").expect("send");
    until(|| srv.calls().iter().any(|c| c.path.ends_with("/send")));
    sess.shutdown();
    assert!(srv.calls().iter().any(|c| c.path.ends_with("/activity")));
    assert!(!srv.stopped());
    srv.release();
    until(|| srv.stopped());
}

pub fn until(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for Santi");
        thread::sleep(Duration::from_millis(10));
    }
}
