use crate::error::{Class, Fault, Outcome};
use crate::model::Policy;
use serde_json::Value;
use std::env;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const ERRCAP: usize = 2048;

pub struct Stderr {
    buf: Arc<Mutex<Vec<u8>>>,
}

impl Stderr {
    pub fn tail(&self) -> Option<String> {
        let guard = self.buf.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_empty() {
            return None;
        }
        let text = String::from_utf8_lossy(&guard);
        let trimmed = text.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }
}

pub fn stderr(mut pipe: ChildStderr) -> Stderr {
    let buf = Arc::new(Mutex::new(Vec::new()));
    let shared = Arc::clone(&buf);
    thread::spawn(move || {
        let mut chunk = [0u8; 512];
        while let Ok(n) = pipe.read(&mut chunk) {
            if n == 0 {
                break;
            }
            append(&shared, &chunk[..n]);
        }
    });
    Stderr { buf }
}

fn append(shared: &Mutex<Vec<u8>>, bytes: &[u8]) {
    let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
    guard.extend_from_slice(bytes);
    if guard.len() > ERRCAP {
        let drop = guard.len() - ERRCAP;
        guard.drain(..drop);
    }
}

pub fn exit(child: &mut Child, settle: bool) -> Option<String> {
    if let Ok(Some(st)) = child.try_wait() {
        return Some(describe(st));
    }
    if !settle {
        return None;
    }
    for _ in 0..5 {
        thread::sleep(Duration::from_millis(10));
        if let Ok(Some(st)) = child.try_wait() {
            return Some(describe(st));
        }
    }
    None
}

fn describe(status: ExitStatus) -> String {
    if let Some(code) = status.code() {
        return format!("exit {code}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return format!("signal {sig}");
        }
    }
    status.to_string()
}

pub enum Frame {
    Line(Value),
    Closed,
}

pub fn reader(stdout: ChildStdout) -> Receiver<Frame> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let buf = BufReader::new(stdout);
        for line in buf.lines().map_while(Result::ok) {
            if let Ok(val) = serde_json::from_str::<Value>(&line) {
                let _ = tx.send(Frame::Line(val));
            }
        }
        let _ = tx.send(Frame::Closed);
    });
    rx
}

pub fn send(stdin: &mut ChildStdin, val: &Value) -> Outcome<()> {
    let line = serde_json::to_string(val).map_err(|e| Fault::new(Class::State, e.to_string()))?;
    writeln!(stdin, "{line}")
        .and_then(|()| stdin.flush())
        .map_err(|e| Fault::new(Class::State, format!("write rpc stdin: {e}")))
}

pub fn wait(rx: &Receiver<Frame>, id: u64, label: &str) -> Outcome<Value> {
    loop {
        let frame = rx
            .recv_timeout(Duration::from_secs(30))
            .map_err(|_| Fault::new(Class::Timeout, format!("{label} timeout")))?;
        if let Some(msg) = check(frame, id, label)? {
            return Ok(msg);
        }
    }
}

fn check(frame: Frame, id: u64, label: &str) -> Outcome<Option<Value>> {
    match frame {
        Frame::Line(msg) => {
            if msg.get("method").is_some() && msg.get("id").is_some_and(|v| !v.is_null()) {
                return Err(Fault::new(
                    Class::Policy,
                    format!("{label}: auth approval requested under inherit policy"),
                ));
            }
            if msg.get("id").and_then(Value::as_u64) != Some(id) {
                return Ok(None);
            }
            if let Some(err) = msg.get("error") {
                return Err(Fault::new(Class::State, format!("{label}: {err}")));
            }
            Ok(Some(msg))
        }
        Frame::Closed => Err(Fault::new(Class::State, format!("{label}: stream closed"))),
    }
}

pub(crate) fn python() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

pub fn launch(
    mockvar: &str,
    bin: &str,
    args: &[&str],
    spec: (&Path, Policy, Option<&str>),
) -> Outcome<Child> {
    let (cwd, policy, effort) = spec;
    let mut cmd = if let Ok(script) = env::var(mockvar)
        && !script.trim().is_empty()
    {
        let tag = match policy {
            Policy::Autonomous => "autonomous",
            Policy::Inherit => "inherit",
        };
        let mut c = Command::new(python());
        c.arg("-u")
            .arg(script)
            .env("PYTHONUTF8", "1")
            .env("HANLIN_POLICY", tag);
        if let Some(eff) = effort {
            c.env("HANLIN_EFFORT", eff);
        } else {
            c.env_remove("HANLIN_EFFORT");
        }
        c
    } else {
        let mut c = Command::new(bin);
        c.args(args);
        c
    };
    cmd.current_dir(cwd)
        .env("HANLIN_DEPTH", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Fault::new(Class::State, format!("spawn {bin}: {e}")))
}
