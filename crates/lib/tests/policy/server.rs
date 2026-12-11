use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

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
    Drop,
}

pub struct Server {
    pub url: String,
    calls: Arc<Mutex<Vec<Call>>>,
    stop: Arc<AtomicBool>,
    _handle: thread::JoinHandle<()>,
}

struct State {
    mode: Mode,
    calls: Arc<Mutex<Vec<Call>>>,
    sent: Arc<AtomicBool>,
    dropped: Arc<AtomicBool>,
    checks: Arc<AtomicUsize>,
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
        let calls = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(State {
            mode,
            calls: Arc::clone(&calls),
            sent: Arc::new(AtomicBool::new(false)),
            dropped: Arc::new(AtomicBool::new(false)),
            checks: Arc::new(AtomicUsize::new(0)),
        });
        let flag = Arc::clone(&stop);
        let handle = thread::spawn(move || accept(listener, state, flag));
        Self {
            url: format!("http://{addr}"),
            calls,
            stop,
            _handle: handle,
        }
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().expect("lock").clone()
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
            ("POST", p) if p.ends_with("/send") => self.send(p, state),
            ("GET", p) if p.starts_with("/api/v1/receipts/") => self.receipt(state),
            ("GET", p) if p.ends_with("/runtime") => self.runtime(state),
            _ => self.respond(404, r#"{"error":"not found"}"#),
        }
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
        let _ = self.0.flush();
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
            Mode::Heartbeat => self.stream(":keepalive\n", stop),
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
            let _ = self.0.flush();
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
            let _ = self.0.flush();
            thread::sleep(Duration::from_millis(40));
        }
    }

    fn frame(&mut self, beat: &str) {
        let msg = format!("event: turn\ndata: {{\"payload\":{{\"beat\":\"{beat}\"}}}}\n\n");
        let _ = self.0.write_all(msg.as_bytes());
        let _ = self.0.flush();
    }

    fn send(&mut self, path: &str, state: &State) {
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
        let body = json!({
            "receipt": {"inbox": "inb-42", "strand": strand},
            "turn": {"id": "turn-1"}
        });
        self.respond(200, &body.to_string());
        state.sent.store(true, Ordering::Release);
    }

    fn receipt(&mut self, state: &State) {
        let seen = state.checks.fetch_add(1, Ordering::AcqRel);
        match &state.mode {
            Mode::Complete { transitions, .. } => self.done(transitions),
            Mode::Heartbeat | Mode::Noisy => self.done(&json!([])),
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
            Mode::Heartbeat | Mode::Noisy | Mode::Flaky => {
                self.respond(200, r#"{"thinking":[]}"#);
            }
            Mode::Drop | Mode::Status(_, _) | Mode::Denied(_, _) | Mode::Truncated(_) => {
                self.respond(404, "{}")
            }
        }
    }

    fn truncate(&mut self, status: u16) {
        let head = format!(
            "HTTP/1.1 {status} Err\r\nContent-Type: application/json\r\nContent-Length: 200\r\nConnection: close\r\n\r\npartial"
        );
        let _ = self.0.write_all(head.as_bytes());
        let _ = self.0.flush();
    }

    fn respond(&mut self, status: u16, body: &str) {
        let head = format!(
            "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = self.0.write_all(head.as_bytes());
        let _ = self.0.write_all(body.as_bytes());
        let _ = self.0.flush();
    }
}

fn accept(listener: TcpListener, state: Arc<State>, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                let shared = Arc::clone(&state);
                let alive = Arc::clone(&stop);
                thread::spawn(move || handle(stream, shared, alive));
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => break,
        }
    }
}

fn handle(stream: TcpStream, state: Arc<State>, stop: Arc<AtomicBool>) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Ok(writer) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    let Some(req) = parse(&mut reader) else {
        return;
    };
    state.calls.lock().expect("lock").push(Call {
        method: req.method.clone(),
        path: req.path.clone(),
        auth: req.auth.clone(),
        body: (!req.body.is_empty())
            .then(|| serde_json::from_str(&req.body).unwrap_or(Value::Null)),
    });
    if state.dropped.load(Ordering::Acquire) {
        return;
    }
    Conn(writer).route(&req, &state, &stop);
}

fn parse(reader: &mut BufReader<TcpStream>) -> Option<Request> {
    let mut head = String::new();
    if reader.read_line(&mut head).ok()? == 0 {
        return None;
    }
    let mut parts = head.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();
    let mut len = 0usize;
    let mut auth = None;
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).ok()? == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("authorization") {
                auth = Some(v.trim().to_owned());
            }
        }
    }
    let mut buf = vec![0u8; len];
    if len > 0 {
        reader.read_exact(&mut buf).ok()?;
    }
    Some(Request {
        method,
        path,
        auth,
        body: String::from_utf8_lossy(&buf).into_owned(),
    })
}
