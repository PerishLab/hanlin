use serde_json::Value;
use std::ffi::c_void;
use std::fs;
use std::io::Write;
use std::mem::size_of;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::ptr::null;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

const KILL: u32 = 0x2000;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> isize;
    fn SetInformationJobObject(job: isize, class: u32, info: *const c_void, length: u32) -> i32;
    fn AssignProcessToJobObject(job: isize, process: isize) -> i32;
    fn CloseHandle(handle: isize) -> i32;
}

#[repr(C)]
struct Basic {
    user: i64,
    job: i64,
    flags: u32,
    low: usize,
    high: usize,
    active: u32,
    mask: usize,
    priority: u32,
    schedule: u32,
}

#[repr(C)]
struct Extended {
    basic: Basic,
    counters: [u64; 6],
    process: usize,
    memory: usize,
    peak: usize,
    total: usize,
}

struct Job {
    handle: isize,
}

impl Job {
    fn create(flags: u32) -> Self {
        const CLASS: u32 = 9;
        let handle = unsafe { CreateJobObjectW(null(), null()) };
        assert!(handle != 0, "CreateJobObjectW failed");
        let info = Extended {
            basic: Basic {
                user: 0,
                job: 0,
                flags,
                low: 0,
                high: 0,
                active: 0,
                mask: 0,
                priority: 0,
                schedule: 0,
            },
            counters: [0; 6],
            process: 0,
            memory: 0,
            peak: 0,
            total: 0,
        };
        let size = size_of::<Extended>() as u32;
        let ok = unsafe {
            SetInformationJobObject(
                handle,
                CLASS,
                (&info as *const Extended).cast::<c_void>(),
                size,
            )
        };
        assert!(ok != 0, "SetInformationJobObject failed");
        Self { handle }
    }

    fn assign(&self, process: isize) {
        let ok = unsafe { AssignProcessToJobObject(self.handle, process) };
        assert!(ok != 0, "AssignProcessToJobObject failed");
    }

    fn close(mut self) {
        let handle = self.handle;
        self.handle = 0;
        let ok = unsafe { CloseHandle(handle) };
        assert!(ok != 0, "CloseHandle failed");
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

const AGY: &str = r#"import json, os, re, subprocess, sys, time
from pathlib import Path
gate = os.environ["HANLIN_TEST_GATE"]
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize":
        send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"):
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "agy-job-1"}})
    elif meth == "session/set_model":
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        Path(gate + ".ready").touch()
        deadline = time.time() + 15.0
        while not os.path.exists(gate) and time.time() < deadline:
            time.sleep(0.05)
        assert os.path.exists(gate), "gate not released"
        text = m["params"]["prompt"][0]["text"]
        cm = re.search(r"`([^`]+obligation submit[^`]+)`", text)
        assert cm, text
        cmd = cm.group(1).replace("<concise-result-or-path>", "artifact:detached")
        subprocess.run(cmd, shell=True, check=True)
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

const RUNNER: &str = r#"import os, subprocess, sys, threading, time
sys.stdin.readline()
# Keep the pipe outside the foreground command's standard streams.
reader, writer = os.pipe()
os.set_inheritable(writer, True)
subprocess.check_call(sys.argv[1:], close_fds=False)

ready = os.environ["HANLIN_TEST_GATE"] + ".ready"
deadline = time.monotonic() + 8
while not os.path.exists(ready) and time.monotonic() < deadline:
    time.sleep(0.01)
assert os.path.exists(ready), "serve did not reach the prompt"
os.close(writer)

result = []
reading = threading.Thread(target=lambda: result.append(os.read(reader, 1)), daemon=True)
reading.start()
reading.join(1.5)
print("pipe EOF" if result == [b''] else "pipe still open")
"#;

struct Env {
    dir: TempDir,
    home: PathBuf,
    work: PathBuf,
    agy: PathBuf,
    gate: PathBuf,
}

impl Env {
    fn new() -> Self {
        let dir = tempdir().expect("tempdir");
        let home = dir.path().join("state");
        let work = dir.path().join("work");
        let agy = dir.path().join("agy.py");
        let gate = dir.path().join("release.flag");
        fs::create_dir_all(&work).expect("work");
        fs::write(&agy, AGY).expect("write agy");
        Self {
            dir,
            home,
            work,
            agy,
            gate,
        }
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        cmd.env_remove("HANLIN_DEPTH")
            .env("HANLIN_MOCK_AGY", &self.agy)
            .env("HANLIN_TEST_GATE", &self.gate)
            .args(["--home", self.home.to_str().expect("utf8"), "--json"])
            .args(args);
        cmd
    }

    fn run(&self, args: &[&str]) -> Value {
        let out = self.cmd(args).output().expect("run");
        assert!(
            out.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn probe(&self, form: &str, jobs: Vec<Job>) {
        self.run(&[
            "template",
            "set",
            "--name",
            "solo",
            "--supply",
            "agy:gemini-4-argon-medium",
        ]);
        let mut child = Command::new("python")
            .args(["-u", "-c", RUNNER, env!("CARGO_BIN_EXE_hanlin"), "--home"])
            .arg(&self.home)
            .args([
                "--json",
                "commission",
                "--tier",
                "standard",
                "--formation",
                form,
                "--goal",
                "survive",
                "--cwd",
            ])
            .arg(&self.work)
            .args([
                "--template",
                "solo",
                "--summary",
                "detached serve test",
                "--idle",
                "30",
                "--caller",
                "none",
                "--no-origin",
            ])
            .env_remove("HANLIN_DEPTH")
            .env("HANLIN_MOCK_AGY", &self.agy)
            .env("HANLIN_TEST_GATE", &self.gate)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn runner");
        for job in &jobs {
            job.assign(child.as_raw_handle() as isize);
        }
        {
            let mut stdin = child.stdin.take().expect("stdin");
            writeln!(stdin, "go").expect("signal runner");
        }
        let output = child.wait_with_output().expect("wait runner");
        assert!(
            output.status.success(),
            "commission failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let occupied = !hanlin::store::Store::vacant(&self.home, form);
        let mut iter = jobs.into_iter();
        if let Some(outer) = iter.next() {
            outer.close();
            thread::sleep(Duration::from_millis(250));
        }
        fs::write(&self.gate, "go").expect("release gate");
        let view = self.run(&["wait", "--formation", form, "--settled", "--timeout", "15"]);
        assert!(view["waiting"].as_array().expect("w").is_empty());
        assert!(view["unknowns"].as_array().expect("u").is_empty());
        let reviews = view["reviews"].as_array().expect("reviews");
        assert_eq!(reviews.len(), 1);
        assert_eq!(reviews[0]["state"], "submitted");
        assert!(self.home.join(format!("logs/serve-{form}.log")).exists());
        let id = view["awaiting"][0].as_u64().expect("awaiting approval");
        self.run(&[
            "obligation",
            "judge",
            "--obligation",
            &id.to_string(),
            "--approved",
            "true",
            "--detail",
            "detachment checked",
        ]);
        self.run(&["formation", "close", "--id", form]);
        self.rest(form);
        drop(iter);
        assert!(occupied, "serve exited before the pipe check completed");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(stdout.lines().last(), Some("pipe EOF"));
    }

    fn rest(&self, form: &str) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(8) {
            if hanlin::store::Store::vacant(&self.home, form) {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!("serve still running");
    }
}

#[test]
fn eof() {
    Env::new().probe("f-pipe", vec![]);
}

#[test]
fn restricted() {
    Env::new().probe("f-job", vec![Job::create(KILL)]);
}

#[test]
fn nested() {
    Env::new().probe("f-nest", vec![Job::create(KILL), Job::create(0)]);
}

#[test]
fn capture() {
    let env = Env::new();
    let missing = env.dir.path().join("missing");
    let status = Command::new(env!("CARGO_BIN_EXE_hanlin"))
        .args(["--home", env.home.to_str().expect("utf8"), "serve"])
        .args(["--formation", "f-log", "--cwd"])
        .arg(&missing)
        .args(["--template", "solo", "--idle", "1", "--capture"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("run serve");
    assert!(!status.success());
    let path = env.home.join("logs/serve-f-log.log");
    assert!(path.exists());
    let text = fs::read_to_string(&path).expect("read log");
    assert!(text.contains("does not exist"), "log: {text}");
}
