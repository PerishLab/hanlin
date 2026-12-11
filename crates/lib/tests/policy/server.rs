mod socket;
use super::santi::until;
use super::{cand, form2, spec, sub, task};
use hanlin::daemon::{Config, serve};
use hanlin::model::{Duty, Policy, Tier, Vendor};
use hanlin::store::Store;
use serde_json::{Value, json};
use socket::accept;
use std::collections::BTreeMap;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tempfile::tempdir;

#[derive(Clone, Debug)]
pub struct Call {
    pub method: String,
    pub path: String,
    pub auth: Option<String>,
    pub body: Option<Value>,
}

#[derive(Clone)]
pub enum Mode {
    Complete { runtime: Value, transitions: Value },
    Failed { runtime: Value, receipt: Value },
    Status(u16, String),
    Denied(u16, String),
    Truncated(u16),
    Heartbeat,
    Noisy,
    Flaky,
    Driving,
    Turnless,
    Stalled,
    Delayed,
    Drop,
}

pub struct Server {
    pub url: String,
    state: Arc<State>,
    stop: Arc<AtomicBool>,
    _handle: thread::JoinHandle<()>,
}

struct State {
    mode: Mode,
    calls: Mutex<Vec<Call>>,
    sent: AtomicBool,
    ready: AtomicBool,
    dropped: AtomicBool,
    checks: AtomicUsize,
}

struct Request {
    method: String,
    path: String,
    auth: Option<String>,
    body: String,
}

struct Conn(TcpStream);

impl Server {
    pub fn start(mode: Mode) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("nonblock");
        let addr = listener.local_addr().expect("addr");
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(State {
            ready: AtomicBool::new(!matches!(mode, Mode::Delayed)),
            mode,
            calls: Mutex::default(),
            sent: AtomicBool::default(),
            dropped: AtomicBool::default(),
            checks: AtomicUsize::default(),
        });
        let flag = Arc::clone(&stop);
        let shared = Arc::clone(&state);
        let handle = thread::spawn(move || accept(listener, shared, flag));
        Self {
            url: format!("http://{addr}"),
            state,
            stop,
            _handle: handle,
        }
    }

    pub fn calls(&self) -> Vec<Call> {
        self.state.calls.lock().expect("lock").clone()
    }

    pub fn stopped(&self) -> bool {
        self.calls()
            .iter()
            .any(|c| c.method == "POST" && c.path == "/api/v1/turns/turn-1/stop")
    }

    pub fn release(&self) {
        self.state.ready.store(true, Ordering::Release);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Conn {
    fn route(&mut self, req: &Request, state: &State, stop: &AtomicBool) {
        match (req.method.as_str(), req.path.as_str()) {
            ("POST", "/api/v1/strands") => self.create(state),
            ("PATCH", p) if p.ends_with("/inference") => self.respond(
                200,
                r#"{"strand":{"id":"str-reused","inference":{"scenario":"teamo/deepseek/code.review"}}}"#,
            ),
            ("POST", p) if p.ends_with("/environment") => self.respond(200, "{}"),
            ("GET", p) if p.ends_with("/events") => self.events(state, stop),
            ("POST", p) if p.ends_with("/send") => self.send(p, state, stop),
            ("GET", p) if p.starts_with("/api/v1/receipts/") => self.receipt(state),
            ("GET", p) if p.ends_with("/runtime") => self.runtime(state),
            ("GET", p) if p.ends_with("/activity") => self.activity(state),
            ("POST", p) if p.ends_with("/stop") && matches!(state.mode, Mode::Stalled) => {
                thread::sleep(Duration::from_secs(4));
            }
            ("POST", p) if p.ends_with("/stop") => self.respond(200, "{}"),
            _ => self.respond(404, r#"{"error":"not found"}"#),
        }
    }

    fn activity(&mut self, state: &State) {
        let turn = state.sent.load(Ordering::Acquire).then_some("turn-1");
        self.respond(200, &json!({"current": {"turn": turn}}).to_string());
    }

    fn create(&mut self, state: &State) {
        if let Mode::Denied(code, body) = &state.mode {
            self.respond(*code, body);
            return;
        }
        let body =
            r#"{"strand":{"id":"str-fresh","inference":{"scenario":"teamo/mimo/execution"}}}"#;
        self.respond(200, body);
    }

    fn events(&mut self, state: &State, stop: &AtomicBool) {
        let head =
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
        if self.0.write_all(head.as_bytes()).is_err() {
            return;
        }
        for _ in 0..200 {
            if stop.load(Ordering::Acquire) {
                return;
            }
            if state.sent.load(Ordering::Acquire) {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        match &state.mode {
            Mode::Complete { .. } => self.frame("completed"),
            Mode::Failed { .. } => self.frame("failed"),
            Mode::Drop => state.dropped.store(true, Ordering::Release),
            Mode::Heartbeat | Mode::Driving | Mode::Turnless | Mode::Stalled | Mode::Delayed => {
                self.stream(":keepalive\n", stop)
            }
            Mode::Noisy => self.stream("event: delta\ndata: {\"chunk\":\"x\"}\n\n", stop),
            Mode::Flaky => self.flaky(state, stop),
            Mode::Status(_, _) | Mode::Denied(_, _) | Mode::Truncated(_) => {}
        }
    }

    fn stream(&mut self, chunk: &str, stop: &AtomicBool) {
        for _ in 0..80 {
            if stop.load(Ordering::Acquire) || self.0.write_all(chunk.as_bytes()).is_err() {
                return;
            }
            thread::sleep(Duration::from_millis(40));
        }
    }

    fn flaky(&mut self, state: &State, stop: &AtomicBool) {
        for _ in 0..80 {
            if stop.load(Ordering::Acquire) {
                return;
            }
            if state.checks.load(Ordering::Acquire) >= 4 {
                self.frame("completed");
                return;
            }
            if self.0.write_all(b":keepalive\n").is_err() {
                return;
            }
            thread::sleep(Duration::from_millis(40));
        }
    }

    fn frame(&mut self, beat: &str) {
        let msg = format!("event: turn\ndata: {{\"payload\":{{\"beat\":\"{beat}\"}}}}\n\n");
        let _ = self.0.write_all(msg.as_bytes());
    }

    fn send(&mut self, path: &str, state: &State, stop: &AtomicBool) {
        while !state.ready.load(Ordering::Acquire) {
            if stop.load(Ordering::Acquire) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        if let Mode::Status(code, body) = &state.mode {
            self.respond(*code, body);
            return;
        }
        if let Mode::Truncated(code) = &state.mode {
            self.truncate(*code);
            return;
        }
        let strand = path
            .strip_prefix("/api/v1/strands/")
            .and_then(|s| s.strip_suffix("/send"))
            .unwrap_or("str-fresh");
        let body = if matches!(state.mode, Mode::Turnless) {
            json!({"receipt": {"inbox": "inb-42", "strand": strand}})
        } else {
            json!({
                "receipt": {"inbox": "inb-42", "strand": strand},
                "turn": {"id": "turn-1"}
            })
        };
        state.sent.store(true, Ordering::Release);
        self.respond(200, &body.to_string());
    }

    fn receipt(&mut self, state: &State) {
        let seen = state.checks.fetch_add(1, Ordering::AcqRel);
        match &state.mode {
            Mode::Complete { transitions, .. } => self.done(transitions),
            Mode::Heartbeat | Mode::Noisy => self.done(&json!([])),
            Mode::Driving | Mode::Turnless | Mode::Stalled | Mode::Delayed => {
                self.respond(200, r#"{"state":"driving"}"#)
            }
            Mode::Flaky if seen < 3 => self.respond(503, r#"{"error":"transient"}"#),
            Mode::Flaky => self.done(&json!([])),
            Mode::Failed { receipt, .. } => self.respond(200, &receipt.to_string()),
            Mode::Drop => {}
            Mode::Status(_, _) | Mode::Denied(_, _) | Mode::Truncated(_) => self.respond(404, "{}"),
        }
    }

    fn done(&mut self, transitions: &Value) {
        let body = json!({
            "inbox": "inb-42",
            "state": "completed",
            "transitions": transitions
        });
        self.respond(200, &body.to_string());
    }

    fn runtime(&mut self, state: &State) {
        match &state.mode {
            Mode::Complete { runtime, .. } | Mode::Failed { runtime, .. } => {
                self.respond(200, &runtime.to_string());
            }
            Mode::Drop | Mode::Status(_, _) | Mode::Denied(_, _) | Mode::Truncated(_) => {
                self.respond(404, "{}")
            }
            _ => self.respond(200, r#"{"thinking":[]}"#),
        }
    }

    fn truncate(&mut self, status: u16) {
        let head = format!(
            "HTTP/1.1 {status} Err\r\nContent-Type: application/json\r\nContent-Length: 200\r\nConnection: close\r\n\r\npartial"
        );
        let _ = self.0.write_all(head.as_bytes());
    }

    fn respond(&mut self, status: u16, body: &str) {
        let head = format!(
            "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = self.0.write_all(head.as_bytes());
        let _ = self.0.write_all(body.as_bytes());
    }
}

#[test]
fn retire() {
    for revoke in [true, false] {
        let srv = Server::start(Mode::Driving);
        let dir = tempdir().expect("dir");
        let home = dir.path();
        let id = Store::mutate(home, |s| {
            let pool = vec![cand(Vendor::Santi, "teamo/mimo/execution", true)];
            s.define(spec("solo", "santi", pool, Policy::Autonomous))?;
            let env = BTreeMap::from([("SANTI_BASE_URL".to_owned(), srv.url.clone())]);
            s.environ("solo", env, false)?;
            form2(s, "retire", "stop the active turn");
            Ok(s.assign(task("retire", "author", Duty::Decide, None))?.id)
        })
        .expect("prepare formation");
        let cfg = Config {
            home: home.to_path_buf(),
            formation: "retire".to_owned(),
            cwd: home.to_path_buf(),
            template: "solo".to_owned(),
            tier: Tier::Standard,
            exe: PathBuf::from("hanlin"),
            idle: 30,
        };
        let daemon = thread::spawn(move || serve(cfg));
        until(|| {
            srv.calls()
                .iter()
                .any(|c| c.path.starts_with("/api/v1/receipts/"))
        });
        Store::mutate(home, |s| {
            let seat = &s.ledger().formations["retire"].seats["author"];
            let binding = seat.current.expect("author binding");
            s.submit(sub(id, binding, "done"))?;
            if revoke {
                return s.revoke("retire", "author").map(|_| ());
            }
            s.close("retire").map(|_| ())
        })
        .expect("retire binding");
        until(|| srv.stopped());
        assert!(!srv.calls().iter().any(|c| c.method == "DELETE"));
        if revoke {
            Store::mutate(home, |s| s.close("retire")).expect("close");
        }
        assert!(daemon.join().expect("serve thread").expect("serve"));
    }
}
