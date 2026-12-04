mod socket;

use crate::error::{Class, Fault, Outcome};
use crate::model::Caller;
use serde_json::{Value, json};
use socket::Link;
use std::time::{Duration, Instant};

pub(super) fn confirm(caller: &mut Caller) -> Outcome<()> {
    let (endpoint, id) = split(&caller.target)?;
    let mut server = Server::open(endpoint)?;
    server.status(id)?;
    caller.instance = Some(server.home);
    Ok(())
}

pub(super) fn send(caller: &Caller, title: &str, body: &str) -> Outcome<()> {
    let (endpoint, id) = split(&caller.target)?;
    let mut server = Server::open(endpoint)?;
    if caller.instance.as_deref() != Some(&server.home) {
        return Err(state(
            "unreachable: Codex instance does not match its binding",
        ));
    }
    let input = json!([{"type":"text","text":format!("{title}\n\n{body}")}]);
    match server.status(id)? {
        Status::Idle => server.start(id, input),
        Status::Active => server.steer(id, input),
    }
}

enum Status {
    Idle,
    Active,
}

struct Server {
    wire: Link,
    sequence: u64,
    home: String,
}

impl Server {
    fn open(endpoint: &str) -> Outcome<Self> {
        let wire = Link::open(endpoint).map_err(|e| state(format!("startup: {e}")))?;
        let mut server = Self {
            wire,
            sequence: 0,
            home: String::new(),
        };
        let identity = json!({"clientInfo":{"name":"hanlin","version":env!("CARGO_PKG_VERSION")}});
        let reply = server.ask("initialize", identity)?;
        server.home = reply["codexHome"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| state("startup: initialize omitted codexHome"))?
            .to_owned();
        server
            .wire
            .send(json!({"method":"initialized","params":{}}).to_string())
            .map_err(|e| state(format!("startup: {e}")))?;
        Ok(server)
    }

    fn status(&mut self, id: &str) -> Outcome<Status> {
        let reply = self.ask("thread/read", json!({"threadId":id,"includeTurns":false}))?;
        let thread = &reply["thread"];
        if thread["id"].as_str() != Some(id) || thread["canAcceptDirectInput"] != true {
            return Err(state(format!(
                "unreachable: thread {id} is not owned by this endpoint ({})",
                thread["status"]["type"]
            )));
        }
        match thread["status"]["type"].as_str() {
            Some("idle") => Ok(Status::Idle),
            Some("active") => Ok(Status::Active),
            other => Err(state(format!(
                "unreachable: thread {id} has status {other:?}"
            ))),
        }
    }

    fn active(&mut self, id: &str) -> Outcome<String> {
        let reply = self.ask(
            "thread/turns/list",
            json!({"threadId":id,"sortDirection":"desc","limit":1}),
        )?;
        let turn = &reply["data"][0];
        if turn["status"] != "inProgress" {
            return Err(state("unreachable: no confirmed active turn"));
        }
        turn["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| state("unreachable: missing active turn ID"))
    }

    fn start(&mut self, id: &str, input: Value) -> Outcome<()> {
        let reply = self.submit("turn/start", json!({"threadId":id,"input":input}))?;
        let ack = receipt(reply, "turn/start")?;
        if ack
            .pointer("/turn/id")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            return Err(state("unknown: turn/start receipt has no turn ID"));
        }
        Ok(())
    }

    fn steer(&mut self, id: &str, input: Value) -> Outcome<()> {
        let turn = self.active(id)?;
        let reply = self.submit(
            "turn/steer",
            json!({"threadId":id,"input":input,"expectedTurnId":turn}),
        )?;
        if ended(&reply, &turn) && matches!(self.status(id)?, Status::Idle) {
            return self.start(id, input);
        }
        let ack = receipt(reply, "turn/steer")?;
        if ack["turnId"].as_str() != Some(&turn) {
            return Err(state(
                "unknown: turn/steer receipt does not identify the submitted turn",
            ));
        }
        Ok(())
    }

    fn ask(&mut self, method: &str, params: Value) -> Outcome<Value> {
        let reply = self
            .exchange(method, params)
            .map_err(|e| state(format!("unreachable: {method}: {e}")))?;
        result(reply, "unreachable")
    }

    fn submit(&mut self, method: &str, params: Value) -> Outcome<Value> {
        self.exchange(method, params)
            .map_err(|e| state(format!("unknown: {method}: {e}")))
    }

    fn exchange(&mut self, method: &str, params: Value) -> std::io::Result<Value> {
        self.sequence += 1;
        let id = self.sequence;
        self.wire
            .send(json!({"id":id,"method":method,"params":params}).to_string())?;
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let message: Value = serde_json::from_str(&self.wire.read(until)?)?;
            if message.get("method").is_none() && message["id"].as_u64() == Some(id) {
                return Ok(message);
            }
        }
    }
}

fn ended(reply: &Value, turn: &str) -> bool {
    let error = &reply["error"];
    if reply.get("result").is_some() || error["code"].as_i64() != Some(-32600) {
        return false;
    }
    let Some(message) = error["message"].as_str() else {
        return false;
    };
    if message == "no active turn to steer" {
        return true;
    }
    message
        .strip_prefix(&format!("expected active turn id `{turn}` but found `"))
        .and_then(|tail| tail.strip_suffix('`'))
        .is_some_and(|actual| {
            !actual.is_empty()
                && actual != turn
                && !actual.contains(|c: char| c == '`' || c.is_whitespace())
        })
}

fn receipt(reply: Value, method: &str) -> Outcome<Value> {
    if let Some(error) = reply.get("error") {
        return Err(state(format!("rejected: {method}: {error}")));
    }
    result(reply, "unknown")
}

fn result(mut message: Value, phase: &str) -> Outcome<Value> {
    if message.get("result").is_none() {
        return Err(state(format!(
            "{phase}: {}",
            message.get("error").unwrap_or(&Value::Null)
        )));
    }
    Ok(message["result"].take())
}

pub(super) fn split(target: &str) -> Outcome<(&str, &str)> {
    target
        .rsplit_once('|')
        .filter(|(endpoint, id)| !endpoint.is_empty() && !id.trim().is_empty())
        .ok_or_else(|| Fault::new(Class::Input, "codex caller target requires endpoint|thread"))
}
fn state(message: impl Into<String>) -> Fault {
    Fault::new(Class::State, message)
}
