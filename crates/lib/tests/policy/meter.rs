use hanlin::adaptor::meter::{Meter, parse};
use hanlin::adaptor::santi::meter::usage;
use serde_json::{Value, json};
use std::collections::BTreeSet;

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
    assert_eq!(got.cached, Some(20));
    assert_eq!(got.written, Some(8));
    assert_eq!(got.output, Some(45));
    assert_eq!(got.reasoning, Some(15));
    assert_eq!(got.total, Some(70));
    let empty =
        serde_json::from_str(r#"{"thinking":[{"turn":"t-1","round":{"code":0}}]}"#).unwrap();
    assert!(usage(&empty, &ids).is_none());
}
