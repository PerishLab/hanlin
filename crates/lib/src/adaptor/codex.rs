use super::rpc::{Frame, reader, send, wait};
use super::{Boot, Event, classify};
use crate::error::{Class, Fault, Outcome};
use crate::model::Delivery;
use serde_json::{Value, json};
use std::env;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::Receiver;

pub struct Codex {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Frame>,
    counter: u64,
    pub thread: String,
    pub confirmed: Option<String>,
    turn: Option<String>,
    pending: Option<u64>,
    fallback: Option<(u64, String)>,
}

impl Codex {
    pub fn connect(boot: Boot) -> Outcome<Self> {
        let mut child = spawn(&boot.cwd)?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| Fault::new(Class::State, "codex stdin unavailable"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Fault::new(Class::State, "codex stdout unavailable"))?;
        let mut client = Self {
            child,
            stdin,
            rx: reader(stdout),
            counter: 0,
            thread: String::new(),
            confirmed: None,
            turn: None,
            pending: None,
            fallback: None,
        };
        client.handshake(boot)?;
        Ok(client)
    }

    pub fn busy(&self) -> bool {
        self.turn.is_some() || self.pending.is_some()
    }

    pub fn send(&mut self, text: &str) -> Outcome<Delivery> {
        let input = json!([{"type": "text", "text": text, "text_elements": []}]);
        if let Some(tid) = self.turn.clone() {
            let id = self.next();
            let params = json!({"threadId": self.thread, "expectedTurnId": tid, "input": input});
            let req = json!({"jsonrpc": "2.0", "id": id, "method": "turn/steer", "params": params});
            send(&mut self.stdin, &req)?;
            self.fallback = Some((id, text.to_owned()));
            return Ok(Delivery::Accepted);
        }
        self.start(input)
    }

    pub fn poll(&mut self) -> Option<Event> {
        while let Ok(frame) = self.rx.try_recv() {
            if let Some(ev) = self.step(frame) {
                return Some(ev);
            }
        }
        None
    }

    pub fn shutdown(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn step(&mut self, frame: Frame) -> Option<Event> {
        match frame {
            Frame::Line(msg) => self.handle(msg),
            Frame::Closed => Some(self.closed()),
        }
    }

    fn closed(&mut self) -> Event {
        if self.busy() {
            self.turn = None;
            self.pending = None;
            return Event::Unknown("codex closed while turn active".to_owned());
        }
        Event::Closed
    }

    fn start(&mut self, input: Value) -> Outcome<Delivery> {
        let id = self.next();
        let params = json!({"threadId": self.thread, "input": input});
        let req = json!({"jsonrpc": "2.0", "id": id, "method": "turn/start", "params": params});
        send(&mut self.stdin, &req)?;
        self.pending = Some(id);
        Ok(Delivery::Started)
    }

    fn handshake(&mut self, boot: Boot) -> Outcome<()> {
        let info = json!({"name": "hanlin", "version": "0.1.0"});
        self.request(
            "initialize",
            json!({"clientInfo": info, "capabilities": null}),
        )?;
        send(
            &mut self.stdin,
            &json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}),
        )?;
        let opened = match boot.resume {
            Some(tid) => self.request(
                "thread/resume",
                json!({
                    "threadId": tid,
                    "cwd": boot.cwd,
                    "model": boot.model,
                    "approvalPolicy": "never",
                    "sandbox": "danger-full-access",
                    "developerInstructions": boot.primer,
                    "excludeTurns": true
                }),
            )?,
            None => self.request(
                "thread/start",
                json!({
                    "cwd": boot.cwd,
                    "model": boot.model,
                    "approvalPolicy": "never",
                    "sandbox": "danger-full-access",
                    "developerInstructions": boot.primer
                }),
            )?,
        };
        let tid = opened
            .pointer("/result/thread/id")
            .and_then(Value::as_str)
            .ok_or_else(|| Fault::new(Class::State, "codex missing thread id"))?
            .to_owned();
        let model = opened
            .pointer("/result/model")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or(Some(boot.model));
        self.thread = tid;
        self.confirmed = model;
        Ok(())
    }

    fn handle(&mut self, msg: Value) -> Option<Event> {
        if let Some(id) = msg.get("id").and_then(Value::as_u64) {
            return self.reply(id, &msg);
        }
        if msg.get("method").and_then(Value::as_str) != Some("turn/completed") {
            return None;
        }
        if msg.pointer("/params/threadId").and_then(Value::as_str) != Some(self.thread.as_str()) {
            return None;
        }
        self.turn = None;
        let status = msg
            .pointer("/params/turn/status")
            .and_then(Value::as_str)
            .unwrap_or("completed");
        if status == "completed" {
            return Some(Event::Completed);
        }
        let err = msg
            .pointer("/params/turn/error/message")
            .and_then(Value::as_str)
            .unwrap_or(status)
            .to_owned();
        Some(classify(err))
    }

    fn reply(&mut self, id: u64, msg: &Value) -> Option<Event> {
        if Some(id) == self.pending {
            self.pending = None;
            if let Some(err) = msg.get("error") {
                return Some(classify(err.to_string()));
            }
            self.turn = msg
                .pointer("/result/turn/id")
                .and_then(Value::as_str)
                .map(str::to_owned);
            return None;
        }
        if self.fallback.as_ref().is_some_and(|(fid, _)| *fid == id) {
            let (_, saved) = self.fallback.take()?;
            if msg.get("error").is_some() {
                let input = json!([{"type": "text", "text": saved, "text_elements": []}]);
                let _ = self.start(input);
            }
        }
        None
    }

    fn request(&mut self, method: &str, params: Value) -> Outcome<Value> {
        let id = self.next();
        let req = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        send(&mut self.stdin, &req)?;
        wait(&self.rx, id, method)
    }

    fn next(&mut self) -> u64 {
        self.counter = self.counter.saturating_add(1);
        self.counter
    }
}

fn spawn(cwd: &Path) -> Outcome<Child> {
    let mut cmd = if let Ok(script) = env::var("HANLIN_MOCK_CODEX")
        && !script.trim().is_empty()
    {
        let mut c = Command::new("python3");
        c.arg("-u").arg(script);
        c
    } else {
        let mut c = Command::new("codex");
        c.args([
            "app-server",
            "--stdio",
            "-c",
            "agents.enabled=false",
            "-c",
            "features.multi_agent=false",
        ]);
        c
    };
    cmd.current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| Fault::new(Class::State, format!("spawn codex: {e}")))
}
