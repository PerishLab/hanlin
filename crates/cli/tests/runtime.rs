use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;
use tempfile::tempdir;

const AGY: &str = r#"import json, re, subprocess, sys, time

pending = None
turn = 0

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

for raw in sys.stdin:
    msg = json.loads(raw)
    rid = msg.get("id")
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif method in ("session/new", "session/load"):
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "agy-sess-1"}})
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif method == "session/prompt":
        text = msg["params"]["prompt"][0]["text"]
        if pending is not None:
            old_id, cmd = pending
            send({"jsonrpc": "2.0", "id": old_id, "result": {"stopReason": "end_turn"}})
            subprocess.run(cmd, shell=True, check=True)
            pending = None
            send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
            continue
        m = re.search(r"`([^`]+obligation submit[^`]+)`", text)
        assert m, text
        turn += 1
        art = "artifact:v1" if turn == 1 else "artifact:v2"
        cmd = m.group(1).replace("<concise-result-or-path>", art)
        if turn == 1:
            pending = (rid, cmd)
        else:
            subprocess.run(cmd, shell=True, check=True)
            send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

const CODEX: &str = r#"import json, re, subprocess, sys

round_num = 0

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

for raw in sys.stdin:
    msg = json.loads(raw)
    rid = msg.get("id")
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}})
    elif method in ("thread/start", "thread/resume"):
        model = msg["params"].get("model", "gpt-6.2-sol")
        send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "codex-th-1"}, "model": model}})
    elif method == "turn/start":
        tid = f"turn-{rid}"
        send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": tid}}})
        text = msg["params"]["input"][0]["text"]
        m = re.search(r"`([^`]+obligation judge[^`]+)`", text)
        assert m, text
        round_num += 1
        base = m.group(1)
        if round_num == 1:
            cmd = base.replace("<true|false>", "false").replace("<findings>", "needs-v2")
        else:
            cmd = base.replace("<true|false>", "true").replace("<findings>", "verified-v2").replace(" --repair author", "")
        subprocess.run(cmd, shell=True, check=True)
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-th-1", "turn": {"id": tid, "status": "completed"}}})
"#;

const CRASH: &str = r#"import json, sys

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

for raw in sys.stdin:
    msg = json.loads(raw)
    rid = msg.get("id")
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "crash-sess"}})
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif method == "session/prompt":
        sys.exit(1)
"#;

fn invoke(home: &Path, agy: &Path, codex: &Path, args: &[&str]) -> Value {
    let bin = env!("CARGO_BIN_EXE_hanlin");
    let out = Command::new(bin)
        .env("HANLIN_MOCK_AGY", agy)
        .env("HANLIN_MOCK_CODEX", codex)
        .arg("--home")
        .arg(home)
        .arg("--json")
        .args(args)
        .output()
        .expect("run hanlin");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("json")
}

#[test]
fn closedloop() {
    let dir = tempdir().expect("tempdir");
    let home = dir.path().join("state");
    let work = dir.path().join("work");
    fs::create_dir_all(&work).expect("work");
    let agy = dir.path().join("agy.py");
    let codex = dir.path().join("codex.py");
    fs::write(&agy, AGY).expect("write agy");
    fs::write(&codex, CODEX).expect("write codex");

    invoke(
        &home,
        &agy,
        &codex,
        &[
            "template",
            "set",
            "--name",
            "scholar",
            "--supply",
            "agy:gemini-4-argon-medium",
            "--supply",
            "codex:gpt-6.2-sol",
        ],
    );

    invoke(
        &home,
        &agy,
        &codex,
        &[
            "commission",
            "--formation",
            "f-live",
            "--goal",
            "ship widget",
            "--cwd",
            work.to_str().expect("utf8"),
            "--template",
            "scholar",
            "--summary",
            "implement widget",
            "--verify",
            "--idle",
            "5",
        ],
    );

    thread::sleep(Duration::from_millis(300));
    invoke(
        &home,
        &agy,
        &codex,
        &[
            "post",
            "--formation",
            "f-live",
            "--author",
            "coordinator",
            "--key",
            "steer-1",
            "--body",
            "keep implementation minimal",
            "--mention",
            "author",
        ],
    );

    let view = invoke(
        &home,
        &agy,
        &codex,
        &[
            "wait",
            "--formation",
            "f-live",
            "--settled",
            "--timeout",
            "15",
        ],
    );
    assert!(view["waiting"].as_array().expect("waiting").is_empty());
    assert!(view["unknowns"].as_array().expect("unknowns").is_empty());
    let reviews = view["reviews"].as_array().expect("reviews");
    assert_eq!(reviews.len(), 4);
    assert_eq!(reviews.last().expect("last")["state"], "approved");
}

#[test]
fn disconnect() {
    let dir = tempdir().expect("tempdir");
    let home = dir.path().join("state");
    let work = dir.path().join("work");
    fs::create_dir_all(&work).expect("work");
    let agy = dir.path().join("crash.py");
    let codex = dir.path().join("codex.py");
    fs::write(&agy, CRASH).expect("write crash");
    fs::write(&codex, CODEX).expect("write codex");

    invoke(
        &home,
        &agy,
        &codex,
        &[
            "template",
            "set",
            "--name",
            "fragile",
            "--supply",
            "agy:gemini-4-carbon-low",
        ],
    );

    invoke(
        &home,
        &agy,
        &codex,
        &[
            "commission",
            "--formation",
            "f-drop",
            "--goal",
            "test drop",
            "--cwd",
            work.to_str().expect("utf8"),
            "--template",
            "fragile",
            "--summary",
            "trigger mid-turn eof",
            "--idle",
            "3",
        ],
    );

    let view = invoke(
        &home,
        &agy,
        &codex,
        &[
            "wait",
            "--formation",
            "f-drop",
            "--settled",
            "--timeout",
            "10",
        ],
    );
    assert_eq!(view["unknowns"].as_array().expect("unknowns").len(), 1);
    assert_eq!(view["unknowns"][0]["delivery"], "unknown");
    assert_eq!(view["waiting"].as_array().expect("waiting").len(), 1);
    assert_eq!(view["seats"][0]["active"]["lifecycle"], "stale");
}
