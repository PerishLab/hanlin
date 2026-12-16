use super::server::{Mode, Server};
use hanlin::adaptor::{Boot, Event, Session};
use hanlin::engine::Request;
use hanlin::error::Class;
use hanlin::model::{Candidate, Policy, Tier, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::tempdir;

fn boot(url: &str, cwd: PathBuf) -> Boot {
    let mut env = BTreeMap::new();
    env.insert("SANTI_BASE_URL".to_owned(), url.to_owned());
    env.insert("SANTI_API_KEY".to_owned(), "secret-tok-99".to_owned());
    Boot {
        vendor: Vendor::Santi,
        model: "teamo/mimo/execution".to_owned(),
        effort: None,
        cwd,
        primer: String::new(),
        resume: None,
        policy: Policy::Autonomous,
        env,
    }
}

fn drain(session: &mut Session) -> Vec<Event> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut out = Vec::new();
    while Instant::now() < deadline {
        if let Some(ev) = session.poll() {
            let terminal = matches!(
                ev,
                Event::Completed(_)
                    | Event::Unknown(_)
                    | Event::Failed(_)
                    | Event::Policy(_)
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

#[test]
fn secrets() {
    let dir = tempdir().expect("dir");
    Store::mutate(dir.path(), |s| {
        s.define(Spec {
            name: "santi".to_owned(),
            summary: "test".to_owned(),
            tier: Some(Tier::Standard),
            charter: None,
            supply: vec![Candidate {
                vendor: Vendor::Santi,
                model: "teamo/mimo/execution".to_owned(),
                effort: None,
                healthy: true,
            }],
            policy: None,
        })?;
        for key in [
            "SANTI_API_KEY",
            "santi_api_key",
            "SANTI_API_KEY_FILE",
            "SANTI_OPERATOR_TOKEN_FILE",
        ] {
            let mut vars = BTreeMap::new();
            vars.insert(key.to_owned(), "secret-val".to_owned());
            let err = s.environ("santi", vars, false).expect_err(key);
            assert_eq!(err.class, Class::Input);
        }
        let mut safe = BTreeMap::new();
        safe.insert("FOO".to_owned(), "bar".to_owned());
        s.environ("santi", safe, false)?;
        Ok(())
    })
    .expect("reject");
    let raw = fs::read_to_string(dir.path().join("ledger.json")).expect("ledger");
    assert!(!raw.contains("SANTI_API_KEY"));
    let poisoned = raw.replace(
        r#""FOO": "bar""#,
        r#""FOO": "bar", "SANTI_API_KEY": "leaked-val""#,
    );
    fs::write(dir.path().join("ledger.json"), poisoned).expect("write");
    Store::mutate(dir.path(), |s| {
        s.create(
            "f1",
            "goal",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        let bound = s.bind(Request {
            formation: "f1".to_owned(),
            seat: "author".to_owned(),
            worker: "wa".to_owned(),
            role: None,
            template: "santi".to_owned(),
            tier: Some(Tier::Standard),
            pin: None,
            entry: "resident".to_owned(),
            confirmed: None,
            session: None,
            cwd: None,
            distinct: false,
        })?;
        assert_eq!(
            bound.snapshot.env.get("FOO").map(String::as_str),
            Some("bar")
        );
        assert!(!bound.snapshot.env.contains_key("SANTI_API_KEY"));
        Ok(())
    })
    .expect("strip");
}

#[test]
fn redacted() {
    let dir = tempdir().expect("dir");
    let echo = r#"{"error":"invalid bearer secret-tok-99"}"#.to_owned();
    let srv = Server::start(Mode::Denied(401, echo.clone()));
    let err = Session::connect(boot(&srv.url, dir.path().to_path_buf()))
        .err()
        .expect("connect 401");
    assert!(!err.detail.contains("secret-tok-99"), "{}", err.detail);
    assert!(err.detail.contains("[REDACTED]"), "{}", err.detail);

    let srv = Server::start(Mode::Status(401, echo));
    let mut sess = Session::connect(boot(&srv.url, dir.path().to_path_buf())).expect("connect");
    sess.send("work").expect("send");
    let events = drain(&mut sess);
    sess.shutdown();
    assert!(
        matches!(events.last(), Some(Event::Auth(msg)) if !msg.contains("secret-tok-99") && msg.contains("[REDACTED]")),
        "{events:?}"
    );

    let srv = Server::start(Mode::Failed {
        runtime: json!({
            "thinking": [{"turn": "t-1", "error": "rejected token secret-tok-99"}]
        }),
        receipt: json!({"inbox": "inb-42", "state": "failed", "transitions": [{"turn": "t-1"}]}),
    });
    let mut sess = Session::connect(boot(&srv.url, dir.path().to_path_buf())).expect("connect");
    sess.send("work").expect("send");
    let events = drain(&mut sess);
    sess.shutdown();
    assert!(
        matches!(events.last(), Some(Event::Failed(msg)) if !msg.contains("secret-tok-99") && msg.contains("[REDACTED]")),
        "{events:?}"
    );
}

#[test]
fn truncated() {
    let dir = tempdir().expect("dir");
    for code in [401, 403, 429, 500, 200] {
        let srv = Server::start(Mode::Truncated(code));
        let mut sess = Session::connect(boot(&srv.url, dir.path().to_path_buf())).expect("connect");
        sess.send("work").expect("send");
        let events = drain(&mut sess);
        sess.shutdown();
        match code {
            401 | 403 => assert!(
                matches!(events.last(), Some(Event::Auth(_))),
                "{code}: {events:?}"
            ),
            429 => assert!(
                matches!(events.last(), Some(Event::Limited(_))),
                "{code}: {events:?}"
            ),
            500 => assert!(
                matches!(events.last(), Some(Event::Failed(_))),
                "{code}: {events:?}"
            ),
            200 => {
                assert!(
                    matches!(events.last(), Some(Event::Unknown(_))),
                    "{code}: {events:?}"
                );
                let sends = srv
                    .calls()
                    .into_iter()
                    .filter(|c| c.method == "POST" && c.path.ends_with("/send"))
                    .count();
                assert_eq!(sends, 1);
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn cadence() {
    let dir = tempdir().expect("dir");
    for mode in [Mode::Heartbeat, Mode::Noisy] {
        let srv = Server::start(mode);
        let mut sess = Session::connect(boot(&srv.url, dir.path().to_path_buf())).expect("connect");
        sess.send("work").expect("send");
        let events = drain(&mut sess);
        sess.shutdown();
        assert!(
            matches!(events.last(), Some(Event::Completed(_))),
            "{events:?}"
        );
    }
}

#[test]
fn transient() {
    let dir = tempdir().expect("dir");
    let srv = Server::start(Mode::Flaky);
    let mut sess = Session::connect(boot(&srv.url, dir.path().to_path_buf())).expect("connect");
    sess.send("work").expect("send");
    let events = drain(&mut sess);
    sess.shutdown();
    assert!(
        matches!(events.last(), Some(Event::Completed(_))),
        "{events:?}"
    );
    let checks = srv
        .calls()
        .into_iter()
        .filter(|c| c.method == "GET" && c.path.starts_with("/api/v1/receipts/"))
        .count();
    assert!(
        checks >= 2,
        "expected retry after transient receipt miss: {checks}"
    );
}
