use serde_json::Value;
use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::{TempDir, tempdir};

struct Host {
    _dir: TempDir,
    home: PathBuf,
    work: PathBuf,
}

impl Host {
    fn new(subdir: bool) -> Self {
        let dir = tempdir().expect("tempdir");
        let home = if subdir {
            dir.path().join("state")
        } else {
            dir.path().to_path_buf()
        };
        let work = dir.path().join("work");
        fs::create_dir_all(&work).expect("work");
        Self {
            _dir: dir,
            home,
            work,
        }
    }

    fn call(&self, args: &[&str]) -> Output {
        let bin = env!("CARGO_BIN_EXE_hanlin");
        Command::new(bin)
            .arg("--home")
            .arg(&self.home)
            .arg("--json")
            .args(args)
            .output()
            .expect("spawn hanlin")
    }

    fn run(&self, line: &str) -> Value {
        let args: Vec<&str> = line.split('|').collect();
        let out = self.call(&args);
        assert!(
            out.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn comm(&self, form: &str, cwd: &Path, tpl: &str, extra: &[&str]) -> Output {
        let bin = env!("CARGO_BIN_EXE_hanlin");
        Command::new(bin)
            .args(["--home", self.home.to_str().expect("utf8"), "--json"])
            .args(["commission", "--formation", form, "--goal", "g", "--cwd"])
            .arg(cwd)
            .args(["--template", tpl, "--summary", "s"])
            .args(extra)
            .output()
            .expect("spawn hanlin")
    }
}

fn checkerr(out: Output, needle: &str) {
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains(needle));
}

#[test]
fn workflow() {
    let h = Host::new(false);
    let tpl = h.run("template|set|--name|scholar|--summary|core pool|--supply|agy:gemini-4-hydrogen-high|--supply|codex:gpt-6.2-sol");
    assert_eq!(tpl["name"], "scholar");

    h.run("formation|create|--id|alpha|--goal|deliver m1|--seat|author:author|--seat|verifier:verifier");
    let b1 = h.run("seat|bind|--formation|alpha|--seat|author|--worker|w-author|--template|scholar|--entry|agy-acp");
    let bid1 = b1["id"].as_u64().expect("id").to_string();

    let ob1 = h.run(
        "obligation|assign|--formation|alpha|--seat|author|--duty|implement|--summary|build store",
    );
    let oid1 = ob1["id"].as_u64().expect("oid").to_string();
    h.run(&format!(
        "obligation|submit|--obligation|{oid1}|--binding|{bid1}|--artifact|commit:111"
    ));

    let ob2 = h.run(&format!("obligation|assign|--formation|alpha|--seat|verifier|--duty|verify|--summary|audit commit:111|--against|{oid1}"));
    let oid2 = ob2["id"].as_u64().expect("oid2").to_string();

    let b2 = h.run("seat|bind|--formation|alpha|--seat|verifier|--worker|w-verifier|--template|scholar|--entry|codex-app");
    assert_eq!(b2["snapshot"]["vendor"], "codex");
    let bid2 = b2["id"].as_u64().expect("id2").to_string();

    h.run(&format!("obligation|judge|--obligation|{oid2}|--binding|{bid2}|--approved|true|--detail|all invariants hold"));
    let closed = h.run("formation|close|--id|alpha");
    assert_eq!(closed["status"], "closed");
}

#[test]
fn preflight() {
    let h = Host::new(true);
    let cwd = h.work.to_str().expect("utf8");
    let missing = h._dir.path().join("missing");

    checkerr(
        h.call(&[
            "serve",
            "--formation",
            "f1",
            "--cwd",
            missing.to_str().expect("utf8"),
            "--template",
            "ghost",
        ]),
        "input:",
    );
    checkerr(h.comm("f1", &h.work, "ghost", &[]), "missing:");

    h.run("template|set|--name|sick|--supply|agy:gemini-4-carbon-low");
    h.run("template|health|--name|sick|--vendor|agy|--healthy|false");
    checkerr(
        h.call(&[
            "serve",
            "--formation",
            "f1",
            "--cwd",
            cwd,
            "--template",
            "sick",
        ]),
        "policy:",
    );

    h.run("template|health|--name|sick|--vendor|agy|--healthy|true");
    let rawdir = h
        ._dir
        .path()
        .join(OsString::from_vec(b"bad-\xff-dir".to_vec()));
    fs::create_dir_all(&rawdir).expect("rawdir");
    checkerr(h.comm("f1", &rawdir, "sick", &[]), "utf-8");

    fs::write(h.home.join("logs"), "file").expect("log file");
    checkerr(h.comm("f1", &h.work, "sick", &[]), "state:");

    let raw = fs::read_to_string(h.home.join("ledger.json")).expect("ledger");
    let parsed: Value = serde_json::from_str(&raw).expect("json");
    assert!(parsed["obligations"].as_object().expect("obs").is_empty());
    assert!(parsed["formations"].as_object().expect("forms").is_empty());
}

#[test]
fn reserve() {
    let h = Host::new(true);
    h.run("template|set|--name|solo|--supply|agy:gemini-4-argon-medium");
    let fresh = fs::read(h.home.join("ledger.json")).expect("ledger");

    for extra in [
        &["--seat", "verifier", "--verify"][..],
        &["--seat", "verifier"][..],
    ] {
        checkerr(h.comm("f-fresh", &h.work, "solo", extra), "policy:");
        assert_eq!(fs::read(h.home.join("ledger.json")).expect("after"), fresh);
    }

    h.run("formation|create|--id|f-open|--goal|open|--seat|alpha:author");
    let existing = fs::read(h.home.join("ledger.json")).expect("existing");

    for extra in [
        &["--seat", "verifier", "--verify"][..],
        &["--seat", "verifier"][..],
    ] {
        checkerr(h.comm("f-open", &h.work, "solo", extra), "policy:");
        assert_eq!(
            fs::read(h.home.join("ledger.json")).expect("same"),
            existing
        );
    }
}

#[cfg(unix)]
#[test]
fn survival() {
    let worker = r#"import json, os, re, subprocess, sys, time
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth == "session/new": send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "pgid-sess"}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        open("worker.pgid", "w").write(str(os.getpgid(0)))
        cmd = re.search(r"`([^`]+obligation submit[^`]+)`", m["params"]["prompt"][0]["text"]).group(1).replace("<concise-result-or-path>", "artifact:pgid")
        time.sleep(0.4); subprocess.run(cmd, shell=True, check=True); send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;
    let driver = r#"import os, signal, subprocess, sys
proc = subprocess.Popen(sys.argv[2:], start_new_session=True)
open(sys.argv[1], "w").write(str(proc.pid)); rc = proc.wait()
try: os.killpg(proc.pid, signal.SIGKILL)
except ProcessLookupError: pass
sys.exit(rc)
"#;
    let h = Host::new(true);
    let (wp, dp) = (
        h._dir.path().join("worker.py"),
        h._dir.path().join("driver.py"),
    );
    fs::write(&wp, worker).expect("write worker");
    fs::write(&dp, driver).expect("write driver");
    let run = |args: &[&str]| -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_hanlin"))
            .env("HANLIN_MOCK_AGY", &wp)
            .args(["--home", h.home.to_str().expect("utf8"), "--json"])
            .args(args)
            .output()
            .expect("run");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    };
    run(&[
        "template",
        "set",
        "--name",
        "pgid",
        "--supply",
        "agy:gemini-4-argon-medium",
    ]);
    let pgidfile = h._dir.path().join("launcher.pgid");
    let out = Command::new("python3")
        .arg("-u")
        .arg(&dp)
        .arg(&pgidfile)
        .arg(env!("CARGO_BIN_EXE_hanlin"))
        .env("HANLIN_MOCK_AGY", &wp)
        .args([
            "--home",
            h.home.to_str().expect("utf8"),
            "--json",
            "commission",
            "--formation",
            "f-pgid",
            "--goal",
            "survive killpg",
            "--cwd",
            h.work.to_str().expect("utf8"),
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
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let view = run(&[
        "wait",
        "--formation",
        "f-pgid",
        "--settled",
        "--timeout",
        "5",
    ]);
    assert!(view["waiting"].as_array().expect("waiting").is_empty());
    assert!(view["unknowns"].as_array().expect("unknowns").is_empty());
    assert_eq!(view["reviews"][0]["state"], "submitted");
    assert_ne!(
        fs::read_to_string(&pgidfile).expect("l").trim(),
        fs::read_to_string(h.work.join("worker.pgid"))
            .expect("w")
            .trim()
    );
}
