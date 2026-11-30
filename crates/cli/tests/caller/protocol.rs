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
    fn reply(&mut self, method: &str, params: Value) -> Option<Value> {
        self.calls.push((method.to_owned(), params.clone()));
        let thread = &params["threadId"];
        let status = match self.mode {
            "mixed" | "drop" | "reject" | "malformed" => "idle",
            "race" => "active",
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
            "turn/start" => Some(json!({"turn":{"id":"new"}})),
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
        let method = msg["method"].as_str().unwrap();
        let Some(result) = state.lock().unwrap().reply(method, msg["params"].clone()) else {
            break;
        };
        let refused = json!({"code":-1,"message":"拒绝"});
        let reply =
            if method == "turn/start" && matches!(state.lock().unwrap().mode, "reject" | "mixed") {
                json!({"id":msg["id"],"error":refused})
            } else {
                json!({"id":msg["id"],"result":result})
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
