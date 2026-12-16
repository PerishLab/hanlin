use crate::server::{Mode, Server};
use hanlin::adaptor::{Boot, Event, Session};
use hanlin::model::{Policy, Vendor};
use serde_json::json;
use std::collections::BTreeMap;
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

fn finish(session: &mut Session) -> Event {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(ev) = session.poll()
            && matches!(
                ev,
                Event::Completed(_)
                    | Event::Unknown(_)
                    | Event::Failed(_)
                    | Event::Policy(_)
                    | Event::Limited(_)
                    | Event::Auth(_)
            )
        {
            return ev;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("santi event timeout")
}

fn check(mode: Mode, cwd: PathBuf) -> Event {
    let srv = Server::start(mode);
    let mut sess = Session::connect(boot(&srv.url, cwd)).expect("connect");
    sess.send("work").expect("send");
    let ev = finish(&mut sess);
    sess.shutdown();
    ev
}

#[test]
fn refusal() {
    let dir = tempdir().expect("dir");
    let cwd = dir.path().to_path_buf();

    let flagged = r#"{"error":{"type":"invalid_request_error","code":"invalid_prompt","message":"Invalid prompt: we've limited access to this content for safety reasons. token=secret-tok-99"}}"#.to_owned();
    let Event::Policy(msg) = check(Mode::Status(400, flagged), cwd.clone()) else {
        panic!("expected policy event on 400 invalid_prompt");
    };
    assert!(msg.contains("stage=send"), "{msg}");
    assert!(msg.contains("code=invalid_prompt"), "{msg}");
    assert!(!msg.contains("secret-tok-99"), "{msg}");
    assert!(msg.contains("[REDACTED]"), "{msg}");

    let anthropic = r#"{"error":{"type":"invalid_request_error","message":"Output blocked by content filtering policy"}}"#.to_owned();
    let Event::Policy(msg) = check(Mode::Status(400, anthropic), cwd.clone()) else {
        panic!("expected policy event on content filtering policy");
    };
    assert!(msg.contains("stage=send"), "{msg}");

    let malformed = r#"{"error":{"type":"invalid_request_error","code":"invalid_prompt","message":"prompt must be a non-empty string"}}"#.to_owned();
    assert!(matches!(
        check(Mode::Status(400, malformed), cwd.clone()),
        Event::Failed(_)
    ));

    let forbidden = r#"{"error":{"code":"policy_violation","message":"Request blocked by safety policy (secret-tok-99)"}}"#.to_owned();
    let Event::Policy(msg) = check(Mode::Status(403, forbidden), cwd.clone()) else {
        panic!("expected policy event on 403 policy_violation");
    };
    assert!(msg.contains("code=policy_violation"), "{msg}");
    assert!(!msg.contains("secret-tok-99"), "{msg}");
    assert!(msg.contains("[REDACTED]"), "{msg}");

    let server = r#"{"error":{"message":"upstream safety policy service unavailable"}}"#.to_owned();
    assert!(matches!(
        check(Mode::Status(500, server), cwd.clone()),
        Event::Failed(_)
    ));

    let mode = Mode::Failed {
        runtime: json!({
            "thinking": [{
                "turn": "t-1",
                "error": {
                    "code": "invalid_prompt",
                    "message": "Invalid prompt: flagged as potentially violating our usage policy (secret-tok-99)"
                }
            }]
        }),
        receipt: json!({"inbox": "inb-42", "state": "failed", "transitions": [{"turn": "t-1"}]}),
    };
    let Event::Policy(msg) = check(mode, cwd.clone()) else {
        panic!("expected policy event on async failed turn");
    };
    assert!(msg.contains("stage=turn"), "{msg}");
    assert!(msg.contains("code=invalid_prompt"), "{msg}");
    assert!(!msg.contains("secret-tok-99"), "{msg}");
    assert!(msg.contains("[REDACTED]"), "{msg}");

    let throttled = r#"{"error":{"message":"moderation service rate limit exceeded"}}"#.to_owned();
    assert!(matches!(
        check(Mode::Status(429, throttled), cwd.clone()),
        Event::Limited(_)
    ));
    let schema = r#"{"error":{"type":"invalid_request_error","code":"invalid_prompt","message":"Invalid type for safety_identifier"}}"#.to_owned();
    assert!(matches!(
        check(Mode::Status(400, schema), cwd.clone()),
        Event::Failed(_)
    ));
    let settings = r#"{"error":{"type":"invalid_request_error","code":"invalid_prompt","message":"Invalid value for safety settings"}}"#.to_owned();
    assert!(matches!(
        check(Mode::Status(400, settings), cwd.clone()),
        Event::Failed(_)
    ));

    let unavailable = Mode::Failed {
        runtime: json!({}),
        receipt: json!({
            "inbox": "inb-503",
            "state": "failed",
            "code": 503,
            "error": {"code": "policy_violation", "message": "moderation service unavailable"},
            "transitions": [{"turn": "t-503"}]
        }),
    };
    assert!(matches!(check(unavailable, cwd.clone()), Event::Failed(_)));

    let ratelimited = Mode::Failed {
        runtime: json!({}),
        receipt: json!({
            "inbox": "inb-429",
            "state": "failed",
            "code": 429,
            "error": {"message": "moderation service rate limit exceeded"},
            "transitions": [{"turn": "t-429"}]
        }),
    };
    assert!(matches!(check(ratelimited, cwd.clone()), Event::Limited(_)));

    let invalid = Mode::Failed {
        runtime: json!({
            "thinking": [{
                "turn": "t-bad",
                "error": {
                    "code": "invalid_prompt",
                    "message": "Invalid type for safety_identifier"
                }
            }]
        }),
        receipt: json!({"inbox": "inb-bad", "state": "failed", "transitions": [{"turn": "t-bad"}]}),
    };
    assert!(matches!(check(invalid, cwd), Event::Failed(_)));
}
