use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

const FUTURE: &str = "2099-01-01T00:00:00.456+08:30";

fn invoke(input: &str, alias: &str, json: bool, success: bool) -> String {
    let dir = tempfile::tempdir().expect("directory");
    let home = dir.path().join("unused");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_hanlin"));
    if json {
        cmd.arg("--json");
    }
    let mut child = cmd
        .args(["quota", "--account", alias])
        .env("HANLIN_HOME", &home)
        .env("PATH", dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("write");
    let output = child.wait_with_output().expect("exit");
    let out = String::from_utf8(output.stdout).expect("stdout");
    let err = String::from_utf8(output.stderr).expect("stderr");
    assert!(!home.exists());
    assert!(!out.contains("SENTINEL") && !err.contains("SENTINEL"));
    assert_eq!(output.status.success(), success, "{out} {err}");
    assert_eq!(err.is_empty(), success);
    assert_eq!(out.is_empty(), !success);
    if success { out } else { err }
}

fn bucket(window: &str, fraction: Value) -> Value {
    json!({"window":window,"remaining_fraction":fraction,"reset_time":FUTURE,"id":"ID_SENTINEL"})
}

fn sample(buckets: Value) -> String {
    let groups = json!([
        {"name":"One","description":"DESCRIPTION_SENTINEL","buckets":buckets},
        {"name":"Two","buckets":[bucket("weekly",json!(0))]}
    ]);
    let command = json!({"name":"usage","data":{"groups":groups}});
    json!({"status":"SUCCESS","num_turns":0,"conversation_id":"SESSION_SENTINEL",
        "response":"BODY_SENTINEL","usage":{"total_tokens":100},"command":command})
    .to_string()
}

fn report(input: &str, account: &str) -> Value {
    serde_json::from_str(&invoke(input, account, true, true)).expect("report")
}

#[test]
fn windows() {
    let input = sample(json!([
        bucket("weekly", json!(0.01)),
        bucket("5h", json!(0.8)),
        bucket("day", json!(1))
    ]));
    let first = report(&input, "alpha");
    let second = report(
        &input
            .replace("SUCCESS", "success")
            .replace("DESCRIPTION", "NEW"),
        "beta",
    );
    assert_eq!(first["account"], "alpha");
    assert_eq!(second["account"], "beta");
    assert!(first["read_at_ms"].is_u64());
    assert_eq!(first["groups"], second["groups"]);
    let buckets = &first["groups"][0]["buckets"];
    assert_eq!(buckets[0]["remaining_fraction"], 0.01);
    assert_eq!(buckets[0]["reset_time"], FUTURE);
    assert_eq!(buckets[1]["remaining_fraction"], 0.8);
    assert_eq!(buckets[2]["remaining_fraction"], 1);
    let zero = &first["groups"][1]["buckets"][0];
    assert_eq!(zero["remaining_fraction"], 0);
    assert_eq!(zero["status"], "exhausted");
    let text = invoke(&input, "alpha", false, true);
    let (one, two) = text.split_once("group=\"Two\"").expect("groups");
    assert!(one.contains("group=\"One\"") && one.contains(FUTURE));
    assert!(one.contains("window=\"weekly\" remaining_fraction=0.01"));
    assert!(one.contains("window=\"5h\" remaining_fraction=0.8"));
    assert!(two.contains("window=\"weekly\" remaining_fraction=0 "));
}

#[test]
fn unknown() {
    let input = sample(json!([
        {"window":"a","reset_time":FUTURE},
        bucket("b",json!("SENTINEL")),
        bucket("c",json!(1.1)),
        {"window":"d","remaining_fraction":0.5},
        {"window":"e","remaining_fraction":1,"reset_time":"SENTINEL"},
        {"window":"f","remaining_fraction":1,"reset_time":"2000-01-01T00:00:00Z"},
        bucket("g",json!(0)),bucket("g",json!(0.75)),
        {"window":"h","remaining_fraction":1,"reset_time":"2099-02-29T00:00:00Z"}
    ]));
    let result = report(&input, "local");
    let text = invoke(&input, "local", false, true);
    for (index, state) in [
        "missing_fraction",
        "invalid_fraction",
        "out_of_range",
        "missing_reset",
        "invalid_reset",
        "expired",
        "conflict",
        "conflict",
        "invalid_reset",
    ]
    .iter()
    .enumerate()
    {
        let item = &result["groups"][0]["buckets"][index];
        assert_eq!(item["status"], *state);
        assert!(item["remaining_fraction"].is_null());
        assert!(text.contains(state));
    }
}

#[test]
fn precision() {
    let template = sample(json!([bucket("weekly", json!("TOKEN"))]));
    for (token, state) in [
        ("1.00000000000000001", "out_of_range"),
        ("0.100000000000000001e1", "out_of_range"),
        ("-1e-400", "out_of_range"),
        ("1e999999999999999999999", "out_of_range"),
        ("1e-400", "available"),
        ("1e-999999999999999999999", "available"),
        ("0.999999999999999999999999999", "available"),
        ("10.000E-1", "available"),
        ("0.00100e+3", "available"),
        ("-0.0000e-400", "exhausted"),
        ("null", "missing_fraction"),
        (r#"{"value":1,"id":"SENTINEL"}"#, "invalid_fraction"),
        (r#"[0.5,"SENTINEL"]"#, "invalid_fraction"),
        (r#""1e-400""#, "invalid_fraction"),
    ] {
        let input = template.replace("\"TOKEN\"", token);
        let output = invoke(&input, "local", true, true);
        let text = invoke(&input, "local", false, true);
        let expected = match state {
            "available" | "exhausted" => token,
            _ => "null",
        };
        let result: Value = serde_json::from_str(&output).expect("report");
        assert_eq!(
            result["groups"][0]["buckets"][0]["status"], state,
            "{token}"
        );
        assert!(output.contains(&format!("\"remaining_fraction\": {expected},")));
        let line = text.lines().nth(2).expect("first bucket");
        assert!(line.contains(&format!("remaining_fraction={expected} ")));
        assert!(line.ends_with(&format!("status={state}")));
    }
}

#[test]
fn seconds() {
    let template = sample(json!([bucket("weekly", json!(0.5))]));
    for time in ["60Z", "60.001+01:30", "59.Z", "59.1.2Z", "59.123SENTINELZ"] {
        let input = template.replacen(FUTURE, &format!("2099-01-01T12:34:{time}"), 1);
        let result = report(&input, "local");
        let first = &result["groups"][0]["buckets"][0];
        assert_eq!(first["status"], "invalid_reset");
        assert!(first["reset_time"].is_null() && first["remaining_fraction"].is_null());
        let text = invoke(&input, "local", false, true);
        assert!(text.contains("remaining_fraction=null reset_time=null status=invalid_reset"));
    }
}

#[test]
fn reject() {
    let input = sample(json!([bucket("weekly", json!(0.123456789))]));
    for bad in [
        String::new(),
        format!("SENTINEL{}", " ".repeat(1024 * 1024)),
        input.replace("SUCCESS", "FAILED"),
        input.replace("usage", "other"),
        input.replace("One", "Two"),
        input.replace("0.123456789", "NaN"),
        sample(json!([])),
        format!("{input}SENTINEL"),
    ] {
        for json in [true, false] {
            invoke(&bad, "local", json, false);
        }
    }
}
