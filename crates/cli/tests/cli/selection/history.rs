use super::{Host, SUPPLY, Value, fs, json, s};

fn text(host: &Host) -> String {
    let output = host
        .command()
        .args(["--home", s(&host.home)])
        .args(SUPPLY.split('|'))
        .output()
        .expect("query");
    assert!(output.status.success());
    String::from_utf8(output.stdout).expect("text")
}

#[test]
fn history() {
    let host = Host::new(true);
    host.run("formation|create|--id|trial|--goal|history|--seat|author:author");
    host.run("template|set|--name|craft|--supply|codex:chosen@low|--supply|grok:other|--env|TRACE=private");
    let bind = "seat|bind|--formation|trial|--seat|author|--worker|private|--tier|standard|--template|craft|--vendor|codex";
    host.run(bind);
    host.run(bind);
    host.run("template|set|--name|craft|--supply|grok:other");
    let path = host.home.join("ledger.json");
    let before = fs::read(&path).expect("ledger");
    let report = host.run(SUPPLY);
    let rows = report["bindings"].as_array().expect("history");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0]["candidate"],
        json!({
            "vendor":"codex", "model":"chosen", "family":"gpt", "effort":"low"
        })
    );
    let choice = &rows[0]["selection"];
    assert_eq!(choice["eligible"], 1);
    assert_eq!(choice["excluded"], json!({"vendor": 1}));
    assert_eq!(choice["source"], "request");
    assert_eq!(report["summary"]["ratio"], 0.0);
    let output = text(&host);
    assert!(output.contains("source=request constraint=vendor:codex"));
    assert!(output.contains(r#"candidate="codex:chosen@low" family="gpt""#));
    assert!(output.contains(r#"eligible=1 excluded={"vendor":1}"#));
    assert!(!output.contains("private"));
    assert!(!report.to_string().contains("private"));
    host.deny("formation|supply|--id|missing", "unknown formation");
    assert_eq!(fs::read(&path).expect("read only"), before);

    let mut ledger: Value = serde_json::from_slice(&before).expect("ledger JSON");
    let bound = &mut ledger["formations"]["trial"]["seats"]["author"]["history"][0];
    bound.as_object_mut().expect("binding").remove("selection");
    let legacy = serde_json::to_vec(&ledger).expect("legacy");
    fs::write(&path, &legacy).expect("fixture");
    let report = host.run(SUPPLY);
    assert_eq!(report["bindings"][0]["selection"], Value::Null);
    assert_eq!(
        report["bindings"][0]["recorded"],
        json!({"vendor": "codex"})
    );
    assert_eq!(report["summary"]["unknown"], 1);
    assert_eq!(report["summary"]["known"], 0);
    assert_eq!(report["summary"]["ratio"], Value::Null);
    assert!(text(&host).contains("ratio=unknown"));
    assert_eq!(fs::read(&path).expect("read only"), legacy);
}

#[test]
fn relaxed() {
    let host = Host::new(true);
    host.run("template|set|--name|standby|--supply|codex:primary|--supply|grok:backup");
    host.run("formation|create|--id|trial|--goal|review|--seat|verifier:verifier");
    host.run("obligation|assign|--formation|trial|--seat|verifier|--duty|verify|--summary|v");
    let initial = host.run(&format!(
        "seat|bind|--tier|standard|--formation|trial|--seat|verifier|--worker|w|--template|standby|--vendor|codex|--cwd|{}",
        s(&host.work)
    ));
    fs::write(host.home.join("codex.py"), LIMITED).expect("mock");
    super::daemon(&host);
    let report = host.run(SUPPLY);
    let rows = &report["bindings"];
    assert_eq!(
        rows[0]["selection"]["constraint"],
        json!({"vendor":"codex"})
    );
    let next = &rows[1]["selection"];
    assert_eq!(next["previous"], initial["id"]);
    assert_eq!(next["route"], "reroute");
    assert_eq!(next["source"], "relaxed");
    assert_eq!(next["relaxed"], "codex");
    assert_eq!(next["constraint"], Value::Null);
    assert_eq!(next["eligible"], 1);
    assert_eq!(next["excluded"], json!({"failed":1}));
    assert_eq!(report["summary"]["ratio"], 0.5);
}

const LIMITED: &str = r#"import json, sys
def send(**data): print(json.dumps(data), flush=True)
for raw in sys.stdin:
    msg = json.loads(raw)
    rid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        send(id=rid, result={})
    elif method == "thread/start":
        send(id=rid, result={"thread": {"id": "mock"}})
    elif method == "turn/start":
        send(id=rid, result={"turn": {"id": "turn"}})
        send(method="turn/completed", params={"threadId": "mock", "turn": {
            "id": "turn", "status": "failed", "error": {"message": "quota exceeded"}}})
"#;
