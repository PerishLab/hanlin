mod report;

use super::{Env, ledger, stalled};
use serde_json::Value;
use std::fs;
use std::process::Command;

pub(super) const AGY: &str = r#"import json, os, pathlib, sys
mode = os.environ["HANLIN_MOCK_MODE"]
args = sys.argv[1:]
log = pathlib.Path(args[args.index("--log-file") + 1]) if "--log-file" in args else pathlib.Path("../agy.log")
notice = "Individual quota reached. Please upgrade your subscription to increase your limits."
duration = {"quota-first": "24h35m26s", "quota-reminder": "24h35m25s"}.get(mode)
if duration:
    notice += " Resets in " + duration + "."
elif mode == "quota-ambiguous-reset":
    notice += " Resets in approximately 24h."
quota = f"E1212 10:55:30.329140    1390 errorreport.go:282] agent executor error: generating and executing: transport error (ResourceExhausted, HTTP 429): {notice}: RESOURCE_EXHAUSTED (code 429): {notice}"
def send(**frame): print(json.dumps(dict(jsonrpc="2.0", **frame)), flush=True)
turn = 0
for line in sys.stdin:
    req = json.loads(line)
    mid, method = req.get("id"), req.get("method")
    if method == "initialize": send(id=mid, result={"protocolVersion": 1})
    elif method in ("session/new", "session/load"): send(id=mid, result={"sessionId": "fixture"})
    elif method == "session/set_model": send(id=mid, result={})
    elif method == "session/prompt":
        turn += 1
        pathlib.Path("partial.txt").write_text("partial work", encoding="utf-8")
        limited = mode.startswith("quota-") and (mode != "quota-reminder" or turn == 2)
        if limited or mode == "disconnect":
            newline = "\r\n" if mode == "quota-first" else "\n"
            with log.open("a", encoding="utf-8", newline=newline) as file: print(quota, file=file)
        elif mode == "short":
            send(id=mid, error={"code": -32001, "message": "Slow down", "data": {"status": 429, "retryAfterSeconds": 2}})
            continue
        elif mode == "auth":
            send(id=mid, error={"code": -32000, "message": "Authentication required"})
            continue
        text = quota if mode == "quoted" else notice if limited or mode in ("refusal", "disconnect") else "working"
        send(method="session/update", params={"sessionId": "fixture", "update": {
            "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}})
        if mode == "disconnect": sys.exit(7)
        send(id=mid, result={"stopReason": "refusal" if mode == "refusal" else "end_turn",
                            "usage": {"inputTokens": turn * 3, "outputTokens": turn}})
"#;

fn replay(mode: &str) -> (Value, Vec<Value>) {
    let env = Env::new(mode);
    fs::write(&env.agy, AGY).expect("fixture");
    assert!(
        Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&env.work)
            .status()
            .expect("git init")
            .success()
    );
    env.template("solo", &["agy:gemini-4-carbon-low"]);
    env.launch(mode, "solo", false);
    let view = env.wait(mode, "10");
    let raw = ledger(&env.home);
    let events: Vec<_> = raw["observations"]
        .as_array()
        .expect("observations")
        .iter()
        .filter(|event| event["seat"] == "author")
        .cloned()
        .collect();
    let sequence: Vec<_> = events
        .iter()
        .map(|event| event["delivery"].as_str().expect("delivery"))
        .collect();
    eprintln!("{mode}: {}", sequence.join(" -> "));
    assert_eq!(
        fs::read_to_string(env.work.join("partial.txt")).expect("partial work"),
        "partial work"
    );
    (view, events)
}

#[test]
fn first() {
    check("quota-first", 1, Some(88_526_000));
}

#[test]
fn reminder() {
    check("quota-reminder", 2, Some(88_525_000));
}

#[test]
fn ambiguous() {
    check("quota-ambiguous-reset", 1, None);
}

fn check(mode: &str, turns: usize, reset_ms: Option<u64>) {
    let (view, events) = replay(mode);
    stalled(&view, "limited", "Individual quota reached");
    assert_eq!(events.len(), turns * 3 + 1);
    for (index, triplet) in events[..turns * 3].chunks_exact(3).enumerate() {
        assert_eq!(triplet[0]["delivery"], "queued");
        assert_eq!(
            triplet[0]["detail"],
            if index == 0 { "dispatched" } else { "reminder" }
        );
        assert_eq!(triplet[1]["delivery"], "started");
        assert_eq!(triplet[2]["delivery"], "completed");
        assert_eq!(triplet[2]["usage"]["input"], (index + 1) * 3);
        assert_eq!(triplet[2]["usage"]["output"], index + 1);
        assert!(triplet[2]["elapsed_ms"].is_u64());
        assert_eq!(triplet[2]["obligation"], view["waiting"][0]["id"]);
    }
    let limit = &view["unknowns"][0];
    let reset = reset_ms.map_or_else(|| "unknown".to_owned(), |ms| ms.to_string());
    let detail = limit["detail"].as_str().expect("detail");
    assert!(detail.starts_with(&format!(
        "agy ACP server log (HTTP 429, scope=individual, reset_after_ms={reset})"
    )));
    assert_eq!(
        limit["at"].as_u64().expect("observed at"),
        events[turns * 3 - 1]["at"].as_u64().expect("turn ended at")
    );
    assert!(detail.contains("stop=end_turn"));
    assert!(detail.contains("git=dirty"));
}

#[test]
fn other() {
    for (mode, (delivery, needle), turns) in [
        ("quoted", ("failed", "Individual quota reached"), 2),
        ("short", ("limited", "Slow down"), 0),
        ("auth", ("auth", "Authentication required"), 0),
        ("refusal", ("failed", "stop=refusal"), 2),
        (
            "disconnect",
            ("unknown", "agy acp closed while turn active"),
            0,
        ),
    ] {
        let (view, events) = replay(mode);
        stalled(&view, delivery, needle);
        assert!(events.iter().all(|item| {
            !item["detail"]
                .as_str()
                .expect("detail")
                .starts_with("agy ACP server log")
        }));
        assert_eq!(
            events
                .iter()
                .filter(|item| item["delivery"] == "completed")
                .count(),
            turns
        );
    }
}
