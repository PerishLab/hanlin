mod quota;

use super::rpc::{self, Frame, Spawn, Stderr, launch, reader, send, watch};
use super::trace::{Evidence, Trace};
use super::{Boot, Event, Exhaustion, failure};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Delivery, Policy, Vendor};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::process::{Child, ChildStdin};
use std::sync::mpsc::Receiver;

const PROMPT: &str = "session/prompt";

pub struct Agy {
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
    log: Option<quota::Log>,
    productive: bool,
    trace: Trace,
    policy: Policy,
}

impl Agy {
    pub fn connect(boot: Boot, depth: &'static str) -> Outcome<Self> {
        let spec = Spawn {
            cwd: &boot.cwd,
            policy: boot.policy,
            effort: boot.effort.as_deref(),
            env: &boot.env,
            depth,
        };
        let log = quota::Log::new();
        let mut argv: Vec<_> = args(boot.policy).iter().map(OsStr::new).collect();
        if let Some(log) = &log {
            argv.extend([OsStr::new("--log-file"), log.path().as_os_str()]);
        }
        let mut child = launch("HANLIN_MOCK_AGY", "agy", &argv, spec)
            .map_err(|err| Fault::new(err.class, rpc::enrich(Vendor::Agy, err.detail)))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| Fault::new(Class::State, "agy stdin unavailable"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Fault::new(Class::State, "agy stdout unavailable"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| Fault::new(Class::State, "agy stderr unavailable"))?;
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
            log,
            productive: false,
            trace: Trace::default(),
            policy: boot.policy,
        };
        if let Err(err) = client.handshake(boot) {
            if err.detail.contains("stream closed") {
                client.trace.exit(rpc::exit(&mut client.child, true));
            }
            let ev = client.evidence();
            client.shutdown();
            let detail = rpc::enrich(Vendor::Agy, ev.attach(err.detail));
            return Err(Fault::new(err.class, detail));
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
        self.productive = false;
        if let Some(log) = &mut self.log {
            log.begin(self.active.is_some());
        }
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

    pub(super) fn productive(&self) -> bool {
        self.productive
    }

    pub fn evidence(&mut self) -> Evidence {
        let status = rpc::exit(&mut self.child, false);
        self.trace
            .evidence(Vendor::Agy, &self.session, self.stderr.tail(), status)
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
            return Event::Unknown("agy acp closed while turn active".to_owned());
        }
        Event::Closed
    }

    fn handshake(&mut self, boot: Boot) -> Outcome<()> {
        let info = json!({"name": "hanlin", "version": "0.1.0"});
        let init = json!({"protocolVersion": 1, "clientCapabilities": {}, "clientInfo": info});
        self.request("initialize", init)?;
        let opened = match boot.resume {
            Some(sid) => self.request(
                "session/load",
                json!({"sessionId": sid, "cwd": boot.cwd, "mcpServers": []}),
            )?,
            None => {
                let extra = meta(&boot.primer);
                self.request(
                    "session/new",
                    json!({"cwd": boot.cwd, "mcpServers": [], "_meta": extra}),
                )?
            }
        };
        let sid = opened
            .pointer("/result/sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| Fault::new(Class::State, "agy session missing sessionId"))?
            .to_owned();
        let setres = self.request(
            "session/set_model",
            json!({"sessionId": sid, "modelId": boot.model}),
        )?;
        self.session = sid;
        self.confirmed = model(&setres);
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
            if msg
                .pointer("/params/sessionId")
                .and_then(Value::as_str)
                .is_none_or(|session| session == self.session)
            {
                self.trace.acp(&msg);
            }
            return msg
                .get("method")
                .and_then(Value::as_str)
                .and_then(|_| self.confirm(&msg));
        };
        if self.handoff.remove(&id) {
            let ev = msg.get("error").map(|e| failure(e, Vendor::Agy, PROMPT));
            if matches!(ev, Some(Event::Policy(_))) {
                self.clear();
            }
            return Some(ev.unwrap_or_else(|| Event::Accepted("prompt handoff".to_owned())));
        }
        if Some(id) != self.active {
            return None;
        }
        if let Some(err) = msg.get("error") {
            self.clear();
            return Some(failure(err, Vendor::Agy, PROMPT));
        }
        let result = msg.get("result").filter(|result| result.is_object())?;
        self.trace.acp(&msg);
        let started = self.confirm(&msg);
        let usage = super::meter::prompt(&msg);
        let quota = self
            .log
            .as_mut()
            .filter(|_| result["stopReason"] == "end_turn")
            .and_then(quota::Log::read);
        self.productive = quota == Some(None)
            && (self.trace.responded()
                || usage
                    .as_ref()
                    .is_some_and(|usage| usage.output.is_some_and(|tokens| tokens > 0)));
        let done = match quota.flatten() {
            Some(quota) => Event::Exhausted(usage, quota),
            None => Event::Completed(usage),
        };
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
                let ev = action.event().map(|ev| match ev {
                    Event::Auth(text) => Event::Auth(rpc::enrich(Vendor::Agy, text)),
                    other => other,
                });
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
        Policy::Autonomous => &["acp", "--stdio", "--dangerously-skip-permissions"],
        Policy::Inherit => &["acp", "--stdio"],
    }
}

fn model(val: &Value) -> Option<String> {
    for ptr in [
        "/result/modelId",
        "/result/currentModelId",
        "/result/models/currentModelId",
    ] {
        if let Some(s) = val.pointer(ptr).and_then(Value::as_str)
            && !s.trim().is_empty()
        {
            return Some(s.to_owned());
        }
    }
    None
}

fn meta(primer: &str) -> Value {
    let prompt = json!({"append": primer});
    let inner = json!({"systemPrompt": prompt});
    json!({"antigravity": inner})
}
