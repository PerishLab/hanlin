use crate::error::{Class, Fault, Outcome};
use crate::model::Policy;
use serde_json::Value;
use std::env;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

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
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| Fault::new(Class::State, format!("spawn {bin}: {e}")))
}
