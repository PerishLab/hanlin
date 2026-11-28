#![cfg(unix)]

use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::tempdir;

const WORKER: &str = r#"import json, os, re, subprocess, sys, time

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
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "pgid-sess"}})
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif method == "session/prompt":
        with open("worker.pgid", "w") as f:
            f.write(str(os.getpgid(0)))
        text = msg["params"]["prompt"][0]["text"]
        m = re.search(r"`([^`]+obligation submit[^`]+)`", text)
        assert m, text
        time.sleep(0.4)
        cmd = m.group(1).replace("<concise-result-or-path>", "artifact:pgid")
        subprocess.run(cmd, shell=True, check=True)
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

const DRIVER: &str = r#"import os, signal, subprocess, sys

proc = subprocess.Popen(sys.argv[2:], start_new_session=True)
with open(sys.argv[1], "w") as f:
    f.write(str(proc.pid))
rc = proc.wait()
try:
    os.killpg(proc.pid, signal.SIGKILL)
except ProcessLookupError:
    pass
sys.exit(rc)
"#;

fn run(home: &Path, worker: &Path, args: &[&str]) -> Value {
    let bin = env!("CARGO_BIN_EXE_hanlin");
    let out = Command::new(bin)
        .env("HANLIN_MOCK_AGY", worker)
        .args(["--home", home.to_str().expect("utf8"), "--json"])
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
fn survival() {
    let dir = tempdir().expect("tempdir");
    let (home, work) = (dir.path().join("state"), dir.path().join("work"));
    let (worker, driver) = (dir.path().join("worker.py"), dir.path().join("driver.py"));
    fs::create_dir_all(&work).expect("work");
    fs::write(&worker, WORKER).expect("write worker");
    fs::write(&driver, DRIVER).expect("write driver");

    run(
        &home,
        &worker,
        &[
            "template",
            "set",
            "--name",
            "pgid",
            "--supply",
            "agy:gemini-4-argon-medium",
        ],
    );

    let pgidfile = dir.path().join("launcher.pgid");
    let bin = env!("CARGO_BIN_EXE_hanlin");
    let out = Command::new("python3")
        .arg("-u")
        .arg(&driver)
        .arg(&pgidfile)
        .arg(bin)
        .env("HANLIN_MOCK_AGY", &worker)
        .args([
            "--home",
            home.to_str().expect("utf8"),
            "--json",
            "commission",
            "--formation",
            "f-pgid",
            "--goal",
            "survive killpg",
            "--cwd",
            work.to_str().expect("utf8"),
            "--template",
            "pgid",
            "--summary",
            "complete after killpg",
            "--idle",
            "5",
        ])
        .output()
        .expect("run driver");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let view = run(
        &home,
        &worker,
        &[
            "wait",
            "--formation",
            "f-pgid",
            "--settled",
            "--timeout",
            "5",
        ],
    );
    assert!(view["waiting"].as_array().expect("waiting").is_empty());
    assert!(view["unknowns"].as_array().expect("unknowns").is_empty());
    let reviews = view["reviews"].as_array().expect("reviews");
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0]["state"], "submitted");
    let launcher = fs::read_to_string(&pgidfile).expect("launcher pgid");
    let spawned = fs::read_to_string(work.join("worker.pgid")).expect("worker pgid");
    assert_ne!(launcher.trim(), spawned.trim());
}
