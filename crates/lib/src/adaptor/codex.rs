mod flow;

use super::meter::Meter;
use super::rpc::{self, Frame, Spawn, Stderr, launch, reader, send, wait};
use super::trace::{Evidence, Trace};
use super::{Boot, Event};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Delivery, Policy, Vendor};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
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
    stderr: Stderr,
    counter: u64,
    pub thread: String,
    pub confirmed: Option<String>,
    turn: Option<String>,
    pending: Option<u64>,
    buffered: Vec<String>,
    steers: BTreeMap<u64, String>,
    settled: Option<Event>,
    ready: VecDeque<Event>,
    meter: Meter,
    trace: Trace,
}

impl Codex {
    pub fn connect(boot: Boot, depth: &'static str) -> Outcome<Self> {
        let mut args = ARGS.to_vec();
        let opt = boot
            .effort
            .as_deref()
            .map(|e| format!("model_reasoning_effort=\"{e}\""));
        if let Some(ref val) = opt {
            args.extend(["-c", val.as_str()]);
        }
        let spec = Spawn {
            cwd: boot.cwd.as_path(),
            policy: boot.policy,
            effort: boot.effort.as_deref(),
            env: &boot.env,
            depth,
        };
        let mut child = launch("HANLIN_MOCK_CODEX", "codex", &args, spec)?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| Fault::new(Class::State, "codex stdin unavailable"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Fault::new(Class::State, "codex stdout unavailable"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| Fault::new(Class::State, "codex stderr unavailable"))?;
        let mut client = Self {
            child,
            stdin,
            rx: reader(stdout),
            stderr: rpc::stderr(stderr),
            counter: 0,
            thread: String::new(),
            confirmed: None,
            turn: None,
            pending: None,
            buffered: Vec::new(),
            steers: BTreeMap::new(),
            settled: None,
            ready: VecDeque::new(),
            meter: Meter::default(),
            trace: Trace::default(),
        };
        if let Err(err) = client.handshake(boot) {
            if err.detail.contains("stream closed") {
                client.trace.exit(rpc::exit(&mut client.child, true));
            }
            let ev = client.evidence();
            client.shutdown();
            return Err(Fault::new(err.class, ev.attach(err.detail)));
        }
        Ok(client)
    }

    pub(super) fn active(&self) -> bool {
        self.turn.is_some() || self.pending.is_some() || !self.steers.is_empty()
    }

    pub fn busy(&self) -> bool {
        self.active() || !self.ready.is_empty()
    }

    pub fn send(&mut self, text: &str) -> Outcome<Delivery> {
        if let Some(tid) = self.turn.clone() {
            self.steer(&tid, text)?;
            return Ok(Delivery::Queued);
        }
        if self.pending.is_some() || !self.steers.is_empty() {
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

    pub fn evidence(&mut self) -> Evidence {
        let status = rpc::exit(&mut self.child, false);
        self.trace
            .evidence(Vendor::Codex, &self.thread, self.stderr.tail(), status)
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

    fn start(&mut self, text: &str) -> Outcome<Delivery> {
        let id = self.next();
        let params = json!({"threadId": self.thread, "input": payload(text)});
        let req = json!({"jsonrpc": "2.0", "id": id, "method": "turn/start", "params": params});
        send(&mut self.stdin, &req)?;
        self.trace.begin();
        self.pending = Some(id);
        Ok(Delivery::Queued)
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
