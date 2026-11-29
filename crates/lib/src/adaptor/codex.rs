use super::rpc::{Frame, launch, reader, send, wait};
use super::{Boot, Event, classify};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Delivery, Policy};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::mem;
use std::process::{Child, ChildStdin};
use std::sync::mpsc::Receiver;

const ARGS: &[&str] = &[
    "app-server",
    "--stdio",
    "-c",
    "agents.enabled=false",
    "-c",
    "features.multi_agent=false",
];

pub struct Codex {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Frame>,
    counter: u64,
    pub thread: String,
    pub confirmed: Option<String>,
    turn: Option<String>,
    pending: Option<u64>,
    buffered: Vec<String>,
    steers: BTreeMap<u64, String>,
    settled: Option<Event>,
    ready: VecDeque<Event>,
}

impl Codex {
    pub fn connect(boot: Boot) -> Outcome<Self> {
        let mut args = ARGS.to_vec();
        let opt = boot
            .effort
            .as_deref()
            .map(|e| format!("model_reasoning_effort=\"{e}\""));
        if let Some(ref val) = opt {
            args.extend(["-c", val.as_str()]);
        }
        let spec = (boot.cwd.as_path(), boot.policy, boot.effort.as_deref());
        let mut child = launch("HANLIN_MOCK_CODEX", "codex", &args, spec)?;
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
            buffered: Vec::new(),
            steers: BTreeMap::new(),
            settled: None,
            ready: VecDeque::new(),
        };
        if let Err(err) = client.handshake(boot) {
            client.shutdown();
            return Err(err);
        }
        Ok(client)
    }

    pub fn busy(&self) -> bool {
        self.turn.is_some() || self.pending.is_some() || !self.steers.is_empty()
    }

    pub fn send(&mut self, text: &str) -> Outcome<Delivery> {
        if let Some(tid) = self.turn.clone() {
            self.steer(&tid, text)?;
            return Ok(Delivery::Queued);
        }
        if self.pending.is_some() {
            self.buffered.push(text.to_owned());
            return Ok(Delivery::Queued);
        }
        self.start(text)
    }

    pub fn poll(&mut self) -> Option<Event> {
        if let Some(ev) = self.ready.pop_front() {
            return Some(ev);
        }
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

    fn clear(&mut self) {
        self.turn = None;
        self.pending = None;
        self.buffered.clear();
        self.steers.clear();
        self.settled = None;
        self.ready.clear();
    }

    fn closed(&mut self) -> Event {
        if self.busy() {
            self.clear();
            return Event::Unknown("codex closed while turn active".to_owned());
        }
        Event::Closed
    }

    fn start(&mut self, text: &str) -> Outcome<Delivery> {
        let id = self.next();
        let params = json!({"threadId": self.thread, "input": payload(text)});
        let req = json!({"jsonrpc": "2.0", "id": id, "method": "turn/start", "params": params});
        send(&mut self.stdin, &req)?;
        self.pending = Some(id);
        Ok(Delivery::Started)
    }

    fn steer(&mut self, tid: &str, text: &str) -> Outcome<()> {
        let id = self.next();
        let params =
            json!({"threadId": self.thread, "expectedTurnId": tid, "input": payload(text)});
        let req = json!({"jsonrpc": "2.0", "id": id, "method": "turn/steer", "params": params});
        send(&mut self.stdin, &req)?;
        self.steers.insert(id, text.to_owned());
        Ok(())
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
        let mut params = json!({
            "cwd": boot.cwd,
            "model": boot.model,
            "developerInstructions": boot.primer
        });
        if boot.policy == Policy::Autonomous {
            params["approvalPolicy"] = json!("never");
            params["sandbox"] = json!("danger-full-access");
        }
        let opened = match boot.resume {
            Some(tid) => {
                params["threadId"] = json!(tid);
                params["excludeTurns"] = json!(true);
                self.request("thread/resume", params)?
            }
            None => self.request("thread/start", params)?,
        };
        let tid = opened
            .pointer("/result/thread/id")
            .and_then(Value::as_str)
            .ok_or_else(|| Fault::new(Class::State, "codex missing thread id"))?
            .to_owned();
        let model = opened
            .pointer("/result/model")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        self.thread = tid;
        self.confirmed = model;
        Ok(())
    }

    fn handle(&mut self, msg: Value) -> Option<Event> {
        if msg.get("method").is_some() && msg.get("id").is_some_and(|v| !v.is_null()) {
            self.clear();
            return Some(Event::Auth(
                "approval requested under inherit policy".to_owned(),
            ));
        }
        if let Some(id) = msg.get("id").and_then(Value::as_u64) {
            return self.reply(id, &msg);
        }
        if msg.get("method").and_then(Value::as_str) != Some("turn/completed") {
            return None;
        }
        if msg.pointer("/params/threadId").and_then(Value::as_str) != Some(self.thread.as_str()) {
            return None;
        }
        let tid = msg.pointer("/params/turn/id").and_then(Value::as_str)?;
        if self.turn.as_deref() != Some(tid) {
            return None;
        }
        self.turn = None;
        let st = msg.pointer("/params/turn/status").and_then(Value::as_str);
        let status = st.unwrap_or("completed");
        if status != "completed" {
            let err = msg
                .pointer("/params/turn/error/message")
                .and_then(Value::as_str);
            self.clear();
            return Some(classify(err.unwrap_or(status).to_owned()));
        }
        if self.pending.is_some() || !self.steers.is_empty() {
            self.settled = Some(Event::Completed);
            return None;
        }
        Some(Event::Completed)
    }

    fn reply(&mut self, id: u64, msg: &Value) -> Option<Event> {
        if Some(id) == self.pending {
            self.pending = None;
            self.settled = None;
            if let Some(err) = msg.get("error") {
                self.buffered.clear();
                return Some(classify(err.to_string()));
            }
            let tid = msg.pointer("/result/turn/id").and_then(Value::as_str);
            self.turn = tid.map(str::to_owned);
            return self.flush();
        }
        let saved = self.steers.remove(&id)?;
        if msg.get("error").is_some() {
            self.settled = None;
            if self.pending.is_some() {
                self.buffered.push(saved);
                return None;
            }
            return self
                .start(&saved)
                .err()
                .map(|e| Event::Failed(e.to_string()));
        }
        if !self.busy()
            && let Some(ev) = self.settled.take()
        {
            self.ready.push_back(ev);
        }
        Some(Event::Accepted("turn steered".to_owned()))
    }

    fn flush(&mut self) -> Option<Event> {
        let queued = mem::take(&mut self.buffered);
        if queued.is_empty() {
            return None;
        }
        let Some(tid) = self.turn.clone() else {
            return self
                .start(&queued.join("\n"))
                .err()
                .map(|e| Event::Failed(e.to_string()));
        };
        for text in queued {
            if let Err(err) = self.steer(&tid, &text) {
                return Some(Event::Failed(err.to_string()));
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

fn payload(text: &str) -> Value {
    json!([{"type": "text", "text": text, "text_elements": []}])
}
