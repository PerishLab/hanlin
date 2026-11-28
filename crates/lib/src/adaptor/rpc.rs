use crate::error::{Class, Fault, Outcome};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, ChildStdout};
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
