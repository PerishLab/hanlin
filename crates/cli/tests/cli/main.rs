mod continuity;
mod evaluation;
mod material;
#[cfg(unix)]
mod queue;
mod read;
mod relief;
mod selection;
mod skill;
#[cfg(unix)]
mod tokens;
mod usage;
use serde_json::Value;
#[cfg(unix)]
use std::ffi::OsString;
use std::fs;
#[cfg(unix)]
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::{TempDir, tempdir};

#[cfg(unix)]
const AGY: &str = r#"import json, os, re, subprocess, sys, time
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"): send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "mock-sess"}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        if os.environ.get("HANLIN_PGID_FILE"): open(os.environ["HANLIN_PGID_FILE"], "w").write(str(os.getpgid(0)))
        cmd = re.search(r"`([^`]+obligation submit[^`]+)`", m["params"]["prompt"][0]["text"]).group(1).replace("<concise-result-or-path>", "artifact:mock")
        if os.environ.get("HANLIN_MOCK_DELAY"): time.sleep(float(os.environ["HANLIN_MOCK_DELAY"]))
        subprocess.run(cmd, shell=True, check=True); send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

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

    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        cmd.env_remove("HANLIN_DEPTH")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("HANLIN_CODEX_NAMESPACE")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID")
            .env_remove("HANLIN_AGY_NAMESPACE")
            .env_remove("HANLIN_CODEX_ENDPOINT")
            .env("CODEX_HOME", &self.home);
        cmd
    }

    fn call(&self, args: &[&str]) -> Output {
        self.command()
            .args(["--home", s(&self.home), "--json"])
            .args(args)
            .output()
            .expect("spawn")
    }

    fn run(&self, line: &str) -> Value {
        let out = self.call(&line.split('|').collect::<Vec<_>>());
        assert!(
            out.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn deny(&self, line: &str, needle: &str) {
        failure(self.call(&line.split('|').collect::<Vec<_>>()), needle);
    }

    fn comm(&self, form: &str, cwd: &Path, tpl: &str, extra: &[&str]) -> Output {
        self.command()
            .args([
                "--home",
                s(&self.home),
                "--json",
                "commission",
                "--tier",
                "standard",
            ])
            .args(["--formation", form, "--goal", "g", "--cwd"])
            .arg(cwd)
            .args(["--template", tpl, "--summary", "s"])
            .args(extra)
            .output()
            .expect("run hanlin")
    }
}

fn s(p: &Path) -> &str {
    p.to_str().expect("u")
}

fn failure(out: Output, needle: &str) {
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains(needle));
}

fn assertion(v: &Value, seq: u64, auth: &str, body: &str) {
    assert_eq!(v["sequence"].as_u64(), Some(seq));
    assert_eq!(v["reference"].as_str(), Some(format!("#{seq}").as_str()));
    assert_eq!(v["author"].as_str(), Some(auth));
    assert_eq!(v["body"].as_str(), Some(body));
}

#[test]
fn workflow() {
    let h = Host::new(false);
    let t = h.run("template|set|--name|scholar|--summary|core|--supply|agy:gemini-4-hydrogen-high|--supply|codex:gpt-6.2-sol");
    assert_eq!(t["name"], "scholar");
    h.run("formation|create|--id|alpha|--goal|deliver m1|--seat|author:author|--seat|verifier:verifier");
    let b1 = h.run(
        "seat|bind|--tier|standard|--formation|alpha|--seat|author|--worker|w1|--template|scholar|--entry|agy-acp",
    );
    let o1 =
        h.run("obligation|assign|--formation|alpha|--seat|author|--duty|implement|--summary|build");
    h.run(&format!(
        "obligation|submit|--obligation|{}|--binding|{}|--artifact|c1",
        o1["id"], b1["id"]
    ));
    let o2 = h.run(&format!("obligation|assign|--formation|alpha|--seat|verifier|--duty|verify|--summary|audit|--against|{}", o1["id"]));
    let b2 = h.run("seat|bind|--tier|standard|--formation|alpha|--seat|verifier|--worker|w2|--template|scholar|--entry|codex-app");
    assert_eq!(b2["snapshot"]["vendor"], "codex");
    h.run(&format!(
        "obligation|judge|--obligation|{}|--binding|{}|--approved|true|--detail|ok",
        o2["id"], b2["id"]
    ));
    assert_eq!(h.run("formation|close|--id|alpha")["status"], "closed");
}

#[test]
fn preflight() {
    let h = Host::new(true);
    let miss = h._dir.path().join("missing");
    h.deny(
        &format!("serve|--formation|f1|--cwd|{}|--template|ghost", s(&miss)),
        "input:",
    );
    failure(h.comm("f1", &h.work, "ghost", &[]), "missing:");
    h.run("template|set|--name|sick|--supply|agy:gemini-4-carbon-low");
    h.run("template|health|--name|sick|--vendor|agy|--healthy|false");
    h.deny(
        &format!("serve|--formation|f1|--cwd|{}|--template|sick", s(&h.work)),
        "policy:",
    );
    h.run("template|health|--name|sick|--vendor|agy|--healthy|true");
    #[cfg(unix)]
    read::badutf8(&h);
    fs::write(h.home.join("logs"), "file").expect("log file");
    failure(h.comm("f1", &h.work, "sick", &[]), "state:");
    let j: Value =
        serde_json::from_str(&fs::read_to_string(h.home.join("ledger.json")).expect("l"))
            .expect("j");
    assert!(
        j["obligations"].as_object().expect("o").is_empty()
            && j["formations"].as_object().expect("f").is_empty()
    );
}

#[test]
fn reserve() {
    let h = Host::new(true);
    h.run("template|set|--name|solo|--supply|agy:gemini-4-argon-medium");
    let snap = || fs::read(h.home.join("ledger.json")).expect("ledger");
    let check = |form: &str, before: &[u8]| {
        for extra in [
            &["--seat", "verifier", "--verify"][..],
            &["--seat", "verifier"][..],
        ] {
            failure(h.comm(form, &h.work, "solo", extra), "policy:");
            assert_eq!(snap(), before);
        }
    };
    check("f-fresh", &snap());
    h.run("formation|create|--id|f-open|--goal|open|--seat|alpha:author");
    check("f-open", &snap());
}

#[cfg(unix)]
#[test]
fn survival() {
    let drv = "import os, signal, subprocess, sys\nproc = subprocess.Popen(sys.argv[2:], start_new_session=True)\nopen(sys.argv[1], 'w').write(str(proc.pid)); rc = proc.wait()\ntry: os.killpg(proc.pid, signal.SIGKILL)\nexcept ProcessLookupError: pass\nsys.exit(rc)\n";
    let h = Host::new(true);
    let (wp, dp) = (h._dir.path().join("agy.py"), h._dir.path().join("drv.py"));
    let (wpgid, lpgid) = (
        h.work.join("worker.pgid"),
        h._dir.path().join("launcher.pgid"),
    );
    fs::write(&wp, AGY).expect("w");
    fs::write(&dp, drv).expect("d");
    let envs = [
        ("HANLIN_MOCK_AGY", wp.as_path()),
        ("HANLIN_PGID_FILE", wpgid.as_path()),
        ("HANLIN_MOCK_DELAY", Path::new("0.4")),
    ];
    h.run("template|set|--name|pgid|--supply|agy:gemini-4-argon-medium");
    let tail = format!(
        "--home|{}|--json|commission|--tier|standard|--formation|f-pgid|--goal|g|--cwd|{}|--template|pgid|--summary|s|--idle|5",
        s(&h.home),
        s(&h.work)
    );
    let out = Command::new("python3")
        .env_remove("HANLIN_DEPTH")
        .args(["-u", s(&dp), s(&lpgid), env!("CARGO_BIN_EXE_hanlin")])
        .envs(envs)
        .args(tail.split('|'))
        .output()
        .expect("run");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = h.run("wait|--formation|f-pgid|--settled|--timeout|5");
    assert!(
        v["waiting"].as_array().expect("w").is_empty()
            && v["unknowns"].as_array().expect("u").is_empty()
    );
    assert_eq!(v["reviews"][0]["state"], "submitted");
    assert_ne!(
        fs::read_to_string(&lpgid).expect("l").trim(),
        fs::read_to_string(&wpgid).expect("w").trim()
    );
}

#[test]
fn manualserve() {
    let h = Host::new(true);
    h.run("template|set|--name|manual|--supply|agy:gemini-4-argon-medium");
    let v = h.run(&format!(
        "commission|--tier|standard|--formation|f-manual|--goal|g|--cwd|{}|--template|manual|--summary|s|--no-serve",
        s(&h.work)
    ));
    assert_eq!(v["formation"], "f-manual");
    assert_eq!(v["waiting"].as_array().expect("w").len(), 1);
    assert!(!h.home.join("logs").join("serve-f-manual.log").exists());
}
