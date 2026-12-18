use super::santi::{connect, drain, until};
use super::server::{Mode, Script, Server};
use super::sub;
use hanlin::adaptor::Event;
use hanlin::adaptor::meter::{Meter, parse};
use hanlin::adaptor::santi::meter::usage;
use hanlin::model::{Delivery, Lifecycle, State, Usage};
use hanlin::store::Store;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use tempfile::tempdir;

#[test]
fn aliases() {
    let raw = json!({
        "inputTokens": 10,
        "cacheReadInputTokens": 3,
        "cacheWriteTokens": 2,
        "outputTokens": 4,
        "reasoning_tokens": 1,
        "totalTokens": 17
    });
    let got = parse(&raw).expect("usage");
    assert_eq!(got.input, Some(10));
    assert_eq!(got.cached, Some(3));
    assert_eq!(got.written, Some(2));
    assert_eq!(got.output, Some(4));
    assert_eq!(got.reasoning, Some(1));
    assert_eq!(got.total, Some(17));
    let snake = json!({
        "input_tokens": 8,
        "cache_read_input_tokens": 1,
        "cache_creation_input_tokens": 6,
        "completionTokens": 2,
        "total_tokens": 10
    });
    let got = parse(&snake).expect("snake");
    assert_eq!(got.input, Some(8));
    assert_eq!(got.cached, Some(1));
    assert_eq!(got.written, Some(6));
    assert_eq!(got.output, Some(2));
    assert!(parse(&json!({"ignored": 1})).is_none());
}

#[test]
fn fallback() {
    let mut meter = Meter::default();
    meter.fallback(&json!({
        "inputTokens": 4,
        "cachedWriteTokens": 1,
        "totalTokens": 5
    }));
    let got = meter.settle().expect("fb");
    assert_eq!(got.input, Some(4));
    assert_eq!(got.written, Some(1));
    assert_eq!(got.total, Some(5));
    assert!(Meter::default().settle().is_none());
}

#[test]
fn santirounds() {
    let first = r#"{"turn":"t-1","round":{"usage":{"input":100,"cached":20,"cache_write":5,"output":30,"reasoning":5}}}"#;
    let second = r#"{"turn":"t-1","rounds":[{"usage":{"input":50,"cache_write_tokens":3,"output":15,"reasoning":10,"total_tokens":70}}]}"#;
    let other = r#"{"turn":"t-other","round":{"usage":{"input":999,"output":999}}}"#;
    let runtime = json!({"thinking": [
        serde_json::from_str::<Value>(first).unwrap(),
        serde_json::from_str::<Value>(second).unwrap(),
        serde_json::from_str::<Value>(other).unwrap()
    ]});
    let mut ids = BTreeSet::new();
    ids.insert("t-1".to_owned());
    let got = usage(&runtime, &ids).expect("sum");
    assert_eq!(got.input, Some(150));
    assert_eq!(got.cached, None);
    assert_eq!(got.written, Some(8));
    assert_eq!(got.output, Some(45));
    assert_eq!(got.reasoning, Some(15));
    assert_eq!(got.total, Some(200));
    let empty =
        serde_json::from_str(r#"{"thinking":[{"turn":"t-1","round":{"code":0}}]}"#).unwrap();
    assert!(usage(&empty, &ids).is_none());
}

#[test]
fn gaps() {
    let ids = BTreeSet::from(["t-1".to_owned()]);
    let valid = json!({"usage": {"input": 1, "output": 2, "cached": 0, "total": 3}});
    for gap in [json!({}), json!({"usage": null}), json!({"usage": {}})] {
        let runtime = json!({"thinking": [
            {"turn": "t-1", "round": valid, "rounds": [gap, valid]}
        ]});
        assert_eq!(usage(&runtime, &ids), None);
    }
    let runtime = json!({"thinking": [{"turn": "t-1", "round": valid}]});
    assert_eq!(usage(&runtime, &BTreeSet::new()), None);
}

#[test]
fn missing() {
    let first = json!({"turn": "t-1", "round": {"usage": {"input": 1, "output": 2}}});
    let srv = Server::start(Mode::Complete {
        runtime: json!({
            "turns": [{"id": "t-1", "status": "completed", "finish": {"span": "final"}}],
            "thinking": [
                first,
                {"id": "final", "turn": "t-1", "round": {"code": 0, "calls": []}}
            ]
        }),
        transitions: json!([{"state": "driving", "turn": "t-1"}]),
    });
    let dir = tempdir().expect("dir");
    let mut session = connect(&srv, &dir);
    session.send("work").expect("send");
    assert_eq!(drain(&mut session).last(), Some(&Event::Completed(None)));
    session.shutdown();
}

fn aggregate(rounds: Value) -> Option<Usage> {
    let runtime = json!({"thinking": [{"turn": "t", "rounds": rounds}]});
    usage(&runtime, &BTreeSet::from(["t".to_owned()]))
}

#[test]
fn conflicts() {
    for invalid in [json!(null), json!(-1), json!(1.5), json!("0"), json!(3)] {
        let raw = json!({
            "input": 5, "input_tokens": 5, "outputTokens": 1,
            "cached": invalid, "cached_tokens": 0,
            "cache_write": 0, "cacheWriteTokens": invalid,
            "reasoning": 0, "reasoning_tokens": 0,
            "total": 6, "total_tokens": invalid
        });
        let got = aggregate(json!([{"usage": raw}])).expect("independent fields");
        assert_eq!(got.input, Some(5));
        assert_eq!(got.output, Some(1));
        assert_eq!(got.cached, None);
        assert_eq!(got.written, None);
        assert_eq!(got.reasoning, Some(0));
        assert_eq!(got.total, None);
    }
}

#[test]
fn totals() {
    let second = json!({"usage": {"input": 2, "output": 1}});
    let cases = [
        (json!({}), None, None),
        (json!({"input": -1, "total": 0}), None, Some(3)),
        (json!({"input": 3, "total": -1}), Some(5), None),
        (json!({"input": 3, "total": u64::MAX}), Some(5), None),
        (json!({"input": u64::MAX, "total": 5}), None, Some(8)),
        (json!({"input": u64::MAX}), None, None),
    ];
    for (mut raw, input, total) in cases {
        raw["output"] = json!(1);
        let got = aggregate(json!([{"usage": raw}, second])).expect("output");
        assert_eq!(got.input, input);
        assert_eq!(got.output, Some(2));
        assert_eq!(got.total, total);
    }
    let large = json!({"input": u64::MAX, "output": 1});
    let got = aggregate(json!([{"usage": large}])).expect("operands");
    assert_eq!(got.input, Some(u64::MAX));
    assert_eq!(got.total, None);
}

#[test]
fn zero() {
    let raw = json!({"input": 0, "output": 0, "cached": 0, "cache_write": 0, "reasoning": 0});
    let runtime = json!({"thinking": [
        {"turn": "t", "round": {"usage": raw}, "rounds": [{"usage": raw}]}
    ]});
    let got = usage(&runtime, &BTreeSet::from(["t".to_owned()])).expect("reported");
    assert_eq!(got.input, Some(0));
    assert_eq!(got.output, Some(0));
    assert_eq!(got.cached, Some(0));
    assert_eq!(got.written, Some(0));
    assert_eq!(got.reasoning, Some(0));
    assert_eq!(got.total, Some(0));
}

#[test]
fn continuation() {
    let srv = Server::start(Mode::Chain(Script::handoff()));
    let dir = tempdir().expect("dir");
    let home = dir.path();
    let (id, daemon) = srv.serve(home, "continuation");
    until(|| srv.continued());
    let store = Store::read(home).expect("ledger");
    let ledger = store.ledger();
    let seat = &ledger.formations["continuation"].seats["author"];
    let binding = seat.current.expect("active binding");
    assert_eq!(seat.history.last().unwrap().lifecycle, Lifecycle::Active);
    assert_eq!(ledger.obligations[&id].state, State::Pending);
    assert!(ledger.observations.iter().all(|item| {
        item.detail != "reminder"
            && !matches!(
                item.delivery,
                Delivery::Completed | Delivery::Failed | Delivery::Unknown
            )
    }));
    Store::mutate(home, |s| s.submit(sub(id, binding, "done"))).expect("submit work");
    srv.release();
    let expected = Usage {
        input: Some(60),
        cached: Some(6),
        written: Some(9),
        output: Some(12),
        reasoning: Some(6),
        total: Some(72),
    };
    until(|| {
        Store::read(home)
            .expect("ledger")
            .ledger()
            .observations
            .iter()
            .any(|item| {
                item.delivery == Delivery::Completed && item.usage.as_ref() == Some(&expected)
            })
    });
    let calls = srv.calls();
    assert_eq!(
        calls.iter().filter(|c| c.path.ends_with("/send")).count(),
        1
    );
    Store::mutate(home, |s| s.close("continuation")).expect("close");
    assert!(daemon.join().expect("serve thread").expect("serve"));
}

#[test]
fn shutdown() {
    let srv = Server::start(Mode::Chain(Script::handoff()));
    let dir = tempdir().expect("dir");
    let mut sess = connect(&srv, &dir);
    sess.send("work").expect("send");
    until(|| matches!(sess.poll(), Some(Event::Started(_))));
    until(|| srv.continued());
    assert!(sess.poll().is_none());
    assert!(sess.busy());
    sess.shutdown();
    let calls = srv.calls();
    assert!(calls.iter().any(|c| c.path.ends_with("/activity")));
    assert!(calls.iter().any(|c| c.path == "/api/v1/turns/turn-2/stop"));
    assert!(!srv.stopped(), "{calls:?}");
}

#[test]
fn projection() {
    let (_, events) = dispatch(Script::projection());
    assert!(
        matches!(events.last(), Some(Event::Completed(Some(usage))) if usage.input == Some(60)),
        "{events:?}"
    );
}

#[test]
fn overflow() {
    let (srv, events) = dispatch(Script::overflow());
    assert!(
        matches!(events.last(), Some(Event::Failed(detail)) if detail.contains("exceeded 8 continuation hops") && detail.contains("turn-9")),
        "{events:?}"
    );
    let calls = srv.calls();
    assert!(calls.iter().any(|c| c.path == "/api/v1/turns/turn-10/stop"));
    assert!(!srv.stopped());
}

#[test]
fn stranded() {
    let (srv, events) = dispatch(Script::stranded());
    assert!(
        matches!(events.last(), Some(Event::Failed(detail)) if detail.contains("spawned no continuation")),
        "{events:?}"
    );
    assert!(
        srv.calls()
            .iter()
            .filter(|c| c.path.ends_with("/activity"))
            .count()
            >= 16
    );
}

#[test]
fn diagnosis() {
    let (_, events) = dispatch(Script::failure(json!("provider HTTP 429")));
    assert!(
        matches!(events.last(), Some(Event::Limited(detail)) if detail.contains("provider HTTP 429")),
        "{events:?}"
    );
    let (_, events) = dispatch(Script::failure(json!("backend did not return an answer")));
    assert!(
        matches!(events.last(), Some(Event::Failed(detail)) if detail.contains("backend did not return an answer")),
        "{events:?}"
    );
}

fn dispatch(script: Script) -> (Server, Vec<Event>) {
    let srv = Server::start(Mode::Chain(script));
    let dir = tempdir().expect("dir");
    let mut session = connect(&srv, &dir);
    session.send("work").expect("send");
    let events = drain(&mut session);
    session.shutdown();
    (srv, events)
}
