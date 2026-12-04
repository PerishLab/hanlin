use hanlin::adaptor::caller::{bindwith, deliver};
use hanlin::model::Caller;
use serde_json::{Value, json};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tungstenite::{Message, accept};

pub(super) struct Fixture {
    pub(super) address: String,
    state: Arc<Mutex<State>>,
    worker: Option<JoinHandle<()>>,
}
#[derive(Default)]
struct State {
    mode: &'static str,
    calls: Vec<(String, Value)>,
    stop: bool,
}
impl State {
    fn response(&mut self, request: Value) -> Option<Value> {
        let method = request["method"].as_str().unwrap();
        let result = self.reply(method, request["params"].clone())?;
        let id = &request["id"];
        if let Some(error) = self.error(method) {
            return Some(json!({"id":id,"error":error}));
        }
        Some(json!({"id":id,"result":result}))
    }

    fn error(&mut self, method: &str) -> Option<Value> {
        if method == "turn/start" && matches!(self.mode, "reject" | "mixed") {
            return Some(json!({"code":-1,"message":"拒绝"}));
        }
        if method != "turn/steer" {
            return None;
        }
        let ended = "no active turn to steer";
        let (status, code, message) = match self.mode {
            "ended" => ("idle", -32600, ended),
            "endedempty" => ("empty", -32600, ended),
            "mismatch" => (
                "idle",
                -32600,
                "expected active turn id `running` but found `later`",
            ),
            "stillactive" => ("active", -32600, ended),
            "wrongcode" => ("idle", -32603, ended),
            "wrongmessage" => ("idle", -32600, "invalid steer request"),
            _ => return None,
        };
        self.mode = status;
        Some(json!({"code":code,"message":message}))
    }

    fn reply(&mut self, method: &str, params: Value) -> Option<Value> {
        self.calls.push((method.to_owned(), params.clone()));
        let thread = &params["threadId"];
        let status = match self.mode {
            "mixed" | "drop" | "reject" | "malformed" | "empty" => "idle",
            "race" | "ended" | "endedempty" | "mismatch" | "stillactive" | "steerdrop"
            | "steerempty" | "wrongcode" | "wrongmessage" => "active",
            "disk" => "notLoaded",
            other => other,
        };
        let settle = params["input"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("settled");
        let disconnect = self.mode == "drop" || (self.mode == "mixed" && settle);
        if method == "turn/start" && disconnect {
            return None;
        }
        let state = json!({"type":status});
        let completed = json!({"id":"finished","status":"completed"});
        match method {
            "initialize" => Some(json!({"codexHome":"/isolated"})),
            "thread/read" => Some(
                json!({"thread":{"id":thread,"status":state,"canAcceptDirectInput":thread=="thread-a"}}),
            ),
            "thread/turns/list" if self.mode == "race" => Some(json!({"data":[completed]})),
            "thread/turns/list" => Some(json!({"data":[{"id":"running","status":"inProgress"}]})),
            "turn/start" if self.mode == "malformed" => Some(json!({})),
            "turn/start" if self.mode == "empty" => Some(json!({"turn":{"id":""}})),
            "turn/start" => Some(json!({"turn":{"id":"new"}})),
            "turn/steer" if self.mode == "steerdrop" => None,
            "turn/steer" if self.mode == "steerempty" => Some(json!({})),
            "turn/steer" => Some(json!({"turnId":params["expectedTurnId"]})),
            _ => None,
        }
    }
}
impl Fixture {
    pub(super) fn new() -> Self {
        let listen = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listen.local_addr().unwrap().to_string();
        let state = Arc::new(Mutex::new(State {
            mode: "idle",
            ..State::default()
        }));
        let handler = Arc::clone(&state);
        let worker = thread::spawn(move || {
            for connection in listen.incoming() {
                if handler.lock().unwrap().stop {
                    break;
                }
                session(connection.unwrap(), &handler);
            }
        });
        Self {
            address,
            state,
            worker: Some(worker),
        }
    }
    fn bind(&self, thread: &str) -> Option<Caller> {
        let endpoint = format!("ws://{}", self.address);
        bindwith("auto", |key| match key {
            "CODEX_THREAD_ID" => Some(thread.to_owned()),
            "HANLIN_CODEX_ENDPOINT" => Some(endpoint.clone()),
            _ => None,
        })
        .unwrap()
        .caller
    }
    pub(super) fn entries(&self) -> Vec<String> {
        self.state
            .lock()
            .unwrap()
            .calls
            .iter()
            .map(|(method, p)| {
                format!(
                    "{} {} {}",
                    method,
                    p["threadId"].as_str().unwrap_or_default(),
                    p["input"]
                )
            })
            .collect()
    }
    pub(super) fn set(&self, mode: &'static str) {
        self.state.lock().unwrap().mode = mode;
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.state.lock().unwrap().stop = true;
        let _ = TcpStream::connect(&self.address);
        self.worker.take().unwrap().join().unwrap();
    }
}
fn session(stream: TcpStream, state: &Mutex<State>) {
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut socket = accept(stream).unwrap();
    while let Ok(Message::Text(line)) = socket.read() {
        let msg: Value = serde_json::from_str(&line).unwrap();
        if msg.get("id").is_none() {
            continue;
        }
        let Some(reply) = state.lock().unwrap().response(msg) else {
            break;
        };
        socket.send(Message::text(reply.to_string())).unwrap();
    }
}
#[test]
fn route() {
    let server = Fixture::new();
    let caller = server.bind("thread-a").unwrap();
    assert!(server.bind("thread-b").is_none());
    deliver(&caller, "Hanlin", "first").unwrap();
    server.set("active");
    deliver(&caller, "Hanlin", "second").unwrap();
    server.set("notLoaded");
    assert!(server.bind("thread-a").is_none());
    assert!(deliver(&caller, "Hanlin", "third").is_err());
    let state = server.state.lock().unwrap();
    let writes: Vec<_> = state
        .calls
        .iter()
        .filter(|(method, _)| method == "turn/steer" || method == "turn/start")
        .collect();
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0].0, "turn/start");
    assert_eq!(writes[1].0, "turn/steer");
    assert_eq!(writes[1].1["expectedTurnId"], "running");
    assert!(
        writes
            .iter()
            .all(|(_, params)| params["threadId"] == "thread-a")
    );
}

#[test]
fn uncertain() {
    let server = Fixture::new();
    let mut caller = server.bind("thread-a").unwrap();
    for (mode, expected) in [
        ("race", "unreachable"),
        ("reject", "rejected"),
        ("malformed", "unknown"),
        ("drop", "unknown"),
    ] {
        server.set(mode);
        assert!(
            deliver(&caller, "Hanlin", "one event")
                .unwrap_err()
                .detail
                .starts_with(expected)
        );
    }
    caller.instance = Some("/another-home".into());
    assert!(
        deliver(&caller, "Hanlin", "one event")
            .unwrap_err()
            .detail
            .contains("instance")
    );
    let entries = server.entries();
    assert_eq!(
        entries
            .iter()
            .filter(|line| line.starts_with("turn/start"))
            .count(),
        3
    );
    assert!(!entries.iter().any(|line| line.starts_with("turn/steer")));
}

#[test]
fn steerfallback() {
    for mode in ["ended", "endedempty", "mismatch"] {
        let server = Fixture::new();
        let caller = server.bind("thread-a").unwrap();
        server.set(mode);
        let sent = deliver(&caller, "Hanlin", "one event");
        match mode {
            "endedempty" => assert_eq!(
                sent.unwrap_err().detail,
                "unknown: turn/start receipt has no turn ID"
            ),
            _ => sent.unwrap(),
        }
        let state = server.state.lock().unwrap();
        let calls = &state.calls[3..];
        assert_eq!(
            calls
                .iter()
                .map(|(method, _)| method.as_str())
                .collect::<Vec<_>>(),
            [
                "thread/read",
                "thread/turns/list",
                "turn/steer",
                "thread/read",
                "turn/start"
            ]
        );
        let steer = &calls[2].1;
        assert_eq!(steer["expectedTurnId"], "running");
        assert_eq!(
            calls[4].1,
            json!({"threadId":"thread-a","input":steer["input"]})
        );
    }
}

#[test]
fn steernoreplay() {
    for (mode, expected, reads) in [
        ("steerdrop", "unknown", 1),
        ("steerempty", "unknown", 1),
        ("stillactive", "rejected", 2),
        ("wrongcode", "rejected", 1),
        ("wrongmessage", "rejected", 1),
    ] {
        let server = Fixture::new();
        let caller = server.bind("thread-a").unwrap();
        server.set(mode);
        let fault = deliver(&caller, "Hanlin", "one event").unwrap_err();
        assert!(fault.detail.starts_with(expected), "{mode}: {fault}");
        let entries = server.entries();
        assert_eq!(
            entries
                .iter()
                .filter(|line| line.starts_with("thread/read"))
                .count(),
            reads + 1
        );
        assert_eq!(
            entries
                .iter()
                .filter(|line| line.starts_with("turn/steer"))
                .count(),
            1
        );
        assert!(!entries.iter().any(|line| line.starts_with("turn/start")));
    }
}
