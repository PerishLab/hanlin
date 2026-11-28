use super::rpc::{Frame, reader, send, wait};
use super::{Boot, Event, classify};
use crate::error::{Class, Fault, Outcome};
use crate::model::Delivery;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::env;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::Receiver;

pub struct Agy {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Frame>,
    counter: u64,
    pub session: String,
    pub confirmed: Option<String>,
    active: Option<u64>,
    handoff: BTreeSet<u64>,
}

impl Agy {
    pub fn connect(boot: Boot) -> Outcome<Self> {
        let mut child = spawn(&boot.cwd)?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| Fault::new(Class::State, "agy stdin unavailable"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Fault::new(Class::State, "agy stdout unavailable"))?;
        let mut client = Self {
            child,
            stdin,
            rx: reader(stdout),
            counter: 0,
            session: String::new(),
            confirmed: None,
            active: None,
            handoff: BTreeSet::new(),
        };
        client.handshake(boot)?;
        Ok(client)
    }

    pub fn busy(&self) -> bool {
        self.active.is_some()
    }

    pub fn send(&mut self, text: &str) -> Outcome<Delivery> {
        let id = self.next();
        let prompt = json!([{"type": "text", "text": text}]);
        let params = json!({"sessionId": self.session, "prompt": prompt});
        let body =
            json!({"jsonrpc": "2.0", "id": id, "method": "session/prompt", "params": params});
        send(&mut self.stdin, &body)?;
        if let Some(prev) = self.active.replace(id) {
            self.handoff.insert(prev);
            return Ok(Delivery::Queued);
        }
        Ok(Delivery::Started)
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
        let pending = self.active.take().is_some();
        self.handoff.clear();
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
        self.request(
            "session/set_model",
            json!({"sessionId": sid, "modelId": boot.model}),
        )?;
        self.session = sid;
        self.confirmed = Some(boot.model);
        Ok(())
    }

    fn handle(&mut self, msg: Value) -> Option<Event> {
        let id = msg.get("id")?.as_u64()?;
        if self.handoff.remove(&id) {
            if let Some(err) = msg.get("error") {
                return Some(classify(err.to_string()));
            }
            return Some(Event::Accepted("prompt handoff".to_owned()));
        }
        if Some(id) != self.active {
            return None;
        }
        self.active = None;
        if let Some(err) = msg.get("error") {
            return Some(classify(err.to_string()));
        }
        Some(Event::Completed)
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

fn meta(primer: &str) -> Value {
    let prompt = json!({"append": primer});
    let inner = json!({"systemPrompt": prompt});
    json!({"antigravity": inner})
}

fn spawn(cwd: &Path) -> Outcome<Child> {
    let mut cmd = if let Ok(script) = env::var("HANLIN_MOCK_AGY")
        && !script.trim().is_empty()
    {
        let mut c = Command::new("python3");
        c.arg("-u").arg(script);
        c
    } else {
        let mut c = Command::new("agy");
        c.args(["acp", "--stdio", "--dangerously-skip-permissions"]);
        c
    };
    cmd.current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| Fault::new(Class::State, format!("spawn agy: {e}")))
}
