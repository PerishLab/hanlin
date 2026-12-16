use super::rpc::{self, Frame, Spawn, Stderr, launch, reader, send, watch};
use super::trace::{Evidence, Trace};
use super::{Boot, Event, failure};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Delivery, Policy, Vendor};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::process::{Child, ChildStdin};
use std::sync::mpsc::Receiver;

pub struct Grok {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Frame>,
    stderr: Stderr,
    counter: u64,
    pub session: String,
    pub confirmed: Option<String>,
    active: Option<u64>,
    started: bool,
    ready: Option<Event>,
    handoff: BTreeSet<u64>,
    trace: Trace,
    policy: Policy,
}

impl Grok {
    pub fn connect(boot: Boot, depth: &'static str) -> Outcome<Self> {
        let spec = Spawn {
            cwd: &boot.cwd,
            policy: boot.policy,
            effort: boot.effort.as_deref(),
            env: &boot.env,
            depth,
        };
        let mut child = launch("HANLIN_MOCK_GROK", "grok", args(boot.policy), spec)?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| Fault::new(Class::State, "grok stdin unavailable"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Fault::new(Class::State, "grok stdout unavailable"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| Fault::new(Class::State, "grok stderr unavailable"))?;
        let mut client = Self {
            child,
            stdin,
            rx: reader(stdout),
            stderr: rpc::stderr(stderr),
            counter: 0,
            session: String::new(),
            confirmed: None,
            active: None,
            started: false,
            ready: None,
            handoff: BTreeSet::new(),
            trace: Trace::default(),
            policy: boot.policy,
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

    pub fn busy(&self) -> bool {
        self.active.is_some() || self.ready.is_some()
    }

    pub fn send(&mut self, text: &str) -> Outcome<Delivery> {
        let id = self.next();
        let prompt = json!([{"type": "text", "text": text}]);
        let params = json!({"sessionId": self.session, "prompt": prompt});
        let body =
            json!({"jsonrpc": "2.0", "id": id, "method": "session/prompt", "params": params});
        send(&mut self.stdin, &body)?;
        self.trace.begin();
        if let Some(prev) = self.active.replace(id) {
            self.handoff.insert(prev);
        }
        Ok(Delivery::Queued)
    }

    pub fn poll(&mut self) -> Option<Event> {
        if let Some(ev) = self.ready.take() {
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
            .evidence(Vendor::Grok, &self.session, self.stderr.tail(), status)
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
        self.trace.exit(rpc::exit(&mut self.child, true));
        let pending = self.active.is_some();
        self.clear();
        if pending {
            return Event::Unknown("grok acp closed while turn active".to_owned());
        }
        Event::Closed
    }

    fn handshake(&mut self, boot: Boot) -> Outcome<()> {
        let info = json!({"name": "hanlin", "version": "0.1.0"});
        let init = json!({"protocolVersion": 1, "clientCapabilities": {}, "clientInfo": info});
        self.request("initialize", init)?;
        let sid = match boot.resume {
            Some(prev) => {
                let extra = permissions(boot.policy);
                let opened = self.request(
                    "session/load",
                    json!({"sessionId": prev, "cwd": boot.cwd, "mcpServers": [], "_meta": extra}),
                )?;
                nonempty(opened.pointer("/result/sessionId")).unwrap_or(prev)
            }
            None => {
                let extra = metadata(boot.policy, &boot.primer);
                let opened = self.request(
                    "session/new",
                    json!({"cwd": boot.cwd, "mcpServers": [], "_meta": extra}),
                )?;
                nonempty(opened.pointer("/result/sessionId"))
                    .ok_or_else(|| Fault::new(Class::State, "grok session missing sessionId"))?
            }
        };
        let setres = self.request(
            "session/set_model",
            json!({"sessionId": sid, "modelId": boot.model}),
        )?;
        let confirmed = model(&setres);
        if let Some(eff) = boot.effort.as_deref() {
            self.request(
                "session/set_config_option",
                json!({"sessionId": sid, "configId": "reasoning_effort", "value": eff}),
            )?;
        }
        self.session = sid;
        self.confirmed = confirmed;
        Ok(())
    }

    fn handle(&mut self, msg: Value) -> Option<Event> {
        if rpc::asked(&msg) {
            let started = if msg["method"] == "session/request_permission" {
                self.confirm(&msg)
            } else {
                None
            };
            let ev = self.reply(msg);
            if started.is_some() {
                self.ready = ev;
                return started;
            }
            return ev;
        }
        let Some(id) = msg.get("id").and_then(Value::as_u64) else {
            self.trace.acp(&msg);
            return msg
                .get("method")
                .and_then(Value::as_str)
                .and_then(|_| self.confirm(&msg));
        };
        if self.handoff.remove(&id) {
            if let Some(err) = msg.get("error") {
                let ev = failure(err, Vendor::Grok, "session/prompt");
                if matches!(ev, Event::Policy(_)) {
                    self.clear();
                }
                return Some(ev);
            }
            return Some(Event::Accepted("prompt handoff".to_owned()));
        }
        if Some(id) != self.active {
            return None;
        }
        if let Some(err) = msg.get("error") {
            self.clear();
            return Some(failure(err, Vendor::Grok, "session/prompt"));
        }
        if !msg.get("result").is_some_and(Value::is_object) {
            return None;
        }
        self.trace.acp(&msg);
        let started = self.confirm(&msg);
        let done = Event::Completed(super::meter::prompt(&msg));
        self.clear();
        if started.is_some() {
            self.ready = Some(done);
            return started;
        }
        Some(done)
    }

    fn confirm(&mut self, msg: &Value) -> Option<Event> {
        if self.active.is_none()
            || self.started
            || msg
                .pointer("/params/sessionId")
                .and_then(Value::as_str)
                .is_some_and(|id| id != self.session)
        {
            return None;
        }
        self.started = true;
        Some(Event::Started("prompt started".to_owned()))
    }

    fn reply(&mut self, msg: Value) -> Option<Event> {
        match rpc::probe(&mut self.stdin, &msg, self.policy) {
            Ok(action) => {
                let ev = action.event();
                if ev.is_some() {
                    self.clear();
                }
                ev
            }
            Err(err) => {
                self.clear();
                Some(Event::Failed(err.detail))
            }
        }
    }

    fn clear(&mut self) {
        self.active = None;
        self.started = false;
        self.handoff.clear();
    }

    fn request(&mut self, method: &str, params: Value) -> Outcome<Value> {
        let id = self.next();
        let req = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        send(&mut self.stdin, &req)?;
        watch(&self.rx, &mut self.stdin, id, (method, self.policy))
    }

    fn next(&mut self) -> u64 {
        self.counter = self.counter.saturating_add(1);
        self.counter
    }
}

fn args(policy: Policy) -> &'static [&'static str] {
    match policy {
        Policy::Autonomous => &["agent", "--no-leader", "--always-approve", "stdio"],
        Policy::Inherit => &["agent", "--no-leader", "stdio"],
    }
}

fn permissions(policy: Policy) -> Value {
    match policy {
        Policy::Autonomous => json!({"yoloMode": true}),
        Policy::Inherit => json!({}),
    }
}

fn metadata(policy: Policy, primer: &str) -> Value {
    match policy {
        Policy::Autonomous => json!({"rules": primer, "yoloMode": true}),
        Policy::Inherit => json!({"rules": primer}),
    }
}

fn nonempty(val: Option<&Value>) -> Option<String> {
    let text = val?.as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    Some(text.to_owned())
}

fn model(val: &Value) -> Option<String> {
    for ptr in [
        "/result/_meta/model/Ok",
        "/result/modelId",
        "/result/currentModelId",
    ] {
        if let Some(s) = nonempty(val.pointer(ptr)) {
            return Some(s);
        }
    }
    None
}
