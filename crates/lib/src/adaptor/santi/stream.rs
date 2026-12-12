mod chain;
mod receipt;
use super::Prompt;
use super::http::{Client, brief};
use super::meter::{diagnose, turns};
use super::sse::{Frame, Stream, terminal};
use crate::adaptor::Event;
use chain::Chain;
use receipt::receipt;
use serde_json::Value;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_millis(500);
const MISSES: u32 = 4;
const LIMIT: u64 = 8 * 1024;

pub struct Worker {
    pub client: Client,
    pub strand: String,
    pub out: Sender<Event>,
    pub stop: Arc<AtomicBool>,
    pub turn: Arc<Mutex<Option<String>>>,
}

enum Verdict {
    Pending,
    Settled(Event),
    Lost(String),
}

enum Open {
    Ready(Option<Stream>),
    Halt(Event),
}

struct Watch<'a> {
    worker: &'a Worker,
    inbox: String,
    turn: Option<String>,
    chain: Option<Chain>,
    checked: Instant,
    misses: u32,
}

impl Worker {
    pub(super) fn run(self, cmd: Receiver<Prompt>) {
        while let Ok(prompt) = cmd.recv() {
            if self.stop.load(Ordering::Acquire) {
                break;
            }
            let Some(event) = self.drive(prompt) else {
                break;
            };
            let fatal = !matches!(event, Event::Completed(_));
            if self.emit(event) || fatal {
                break;
            }
        }
    }

    fn emit(&self, event: Event) -> bool {
        self.out.send(self.client.scrub(event)).is_err()
    }

    fn drive(&self, prompt: Prompt) -> Option<Event> {
        let mut sse = match self.client.listen(&self.strand) {
            Open::Ready(stream) => stream,
            Open::Halt(ev) => return Some(ev),
        };
        if self.stop.load(Ordering::Acquire) {
            return None;
        }
        if prompt.before.is_some_and(|before| !before()) {
            return Some(Event::Closed);
        }
        let reply = match self.client.send(&self.strand, &prompt.text) {
            Ok(reply) => reply,
            Err(err) => {
                return Some(Event::Unknown(format!(
                    "santi send ambiguous for strand {}: {err}",
                    self.strand
                )));
            }
        };
        if let Some(ev) = self.client.rejected(&reply) {
            return Some(ev);
        }
        let (inbox, turn) = match receipt(&self.strand, &reply.body) {
            Ok(pair) => pair,
            Err(ev) => return Some(ev),
        };
        if !self.track(&turn) {
            return None;
        }
        let _ = self.emit(Event::Started(format!(
            "strand {} receipt {inbox}",
            self.strand
        )));
        let mut watch = Watch {
            worker: self,
            inbox,
            turn,
            chain: None,
            checked: Instant::now(),
            misses: 0,
        };
        let event = watch.observe(&mut sse);
        if event.is_some() {
            let mut slot = self.turn.lock().unwrap_or_else(|err| err.into_inner());
            *slot = None;
        }
        event
    }

    fn track(&self, turn: &Option<String>) -> bool {
        let mut slot = self.turn.lock().unwrap_or_else(|err| err.into_inner());
        if !self.stop.load(Ordering::Acquire) {
            slot.clone_from(turn);
            return true;
        }
        if slot.is_none() || (turn.is_some() && *turn != *slot) {
            drop(slot);
            self.client.interrupt(&self.strand, turn.clone());
        }
        false
    }
}

impl Watch<'_> {
    fn observe(&mut self, sse: &mut Option<Stream>) -> Option<Event> {
        while !self.worker.stop.load(Ordering::Acquire) {
            if let Some(ev) = self.step(sse) {
                return Some(ev);
            }
        }
        None
    }

    fn step(&mut self, sse: &mut Option<Stream>) -> Option<Event> {
        let Some(stream) = sse.as_mut() else {
            return self.fallback(sse);
        };
        let due = self.checked + INTERVAL;
        match stream.next(due) {
            Frame::Event(name, data) => {
                if terminal(&name, &data) {
                    return self.probe(true);
                }
                self.cadence(true)
            }
            Frame::Pulse | Frame::Timeout => self.cadence(true),
            Frame::Closed => {
                *sse = None;
                let done = self.probe(false);
                if done.is_none() {
                    self.reopen(sse);
                }
                done
            }
        }
    }

    fn cadence(&mut self, alive: bool) -> Option<Event> {
        if self.checked.elapsed() < INTERVAL {
            return None;
        }
        self.probe(alive)
    }

    fn fallback(&mut self, sse: &mut Option<Stream>) -> Option<Event> {
        if let Some(ev) = self.probe(false) {
            return Some(ev);
        }
        thread::sleep(Duration::from_millis(200));
        self.reopen(sse);
        None
    }

    fn reopen(&self, sse: &mut Option<Stream>) {
        if !self.worker.stop.load(Ordering::Acquire)
            && let Open::Ready(next) = self.worker.client.listen(&self.worker.strand)
        {
            *sse = next;
        }
    }

    fn probe(&mut self, alive: bool) -> Option<Event> {
        self.checked = Instant::now();
        match self.check() {
            Verdict::Settled(ev) => {
                self.misses = 0;
                Some(ev)
            }
            Verdict::Pending => {
                self.misses = 0;
                None
            }
            Verdict::Lost(err) => {
                self.misses = self.misses.saturating_add(1);
                if alive || self.misses < MISSES {
                    return None;
                }
                Some(self.lost(&err))
            }
        }
    }

    fn check(&mut self) -> Verdict {
        if let Some(chain) = &mut self.chain {
            return chain.check(self.worker);
        }
        let client = &self.worker.client;
        let reply = match client.receipt(&self.inbox) {
            Ok(reply) => reply,
            Err(err) => return Verdict::Lost(err),
        };
        if !(200..300).contains(&reply.status) {
            let body = client.redact(reply.body.chars().take(LIMIT as usize).collect());
            return Verdict::Lost(format!("HTTP {}: {}", reply.status, brief(&body)));
        }
        let parsed: Value = match serde_json::from_str(&reply.body) {
            Ok(val) => val,
            Err(err) => return Verdict::Lost(format!("invalid receipt json: {err}")),
        };
        let state = parsed
            .get("state")
            .or_else(|| parsed.pointer("/receipt/state"))
            .and_then(Value::as_str);
        match state {
            Some("accepted" | "recovered" | "driving") => Verdict::Pending,
            Some("completed") => {
                let mut chain = Chain::new(parsed, self.turn.as_deref());
                let verdict = chain.check(self.worker);
                self.chain = Some(chain);
                verdict
            }
            Some("failed") => {
                let ids = turns(&parsed, self.turn.as_deref());
                let snap = client.snapshot(&self.worker.strand);
                Verdict::Settled(diagnose(snap.as_ref(), &parsed, &ids))
            }
            Some(other) => Verdict::Lost(format!("unexpected receipt state: {other}")),
            None => Verdict::Lost("receipt missing state".to_owned()),
        }
    }

    fn lost(&self, err: &str) -> Event {
        Event::Unknown(format!(
            "santi connection lost for strand {} receipt {}: {err}",
            self.worker.strand, self.inbox
        ))
    }
}

impl Client {
    fn scrub(&self, event: Event) -> Event {
        match event {
            Event::Accepted(d) => Event::Accepted(self.redact(d)),
            Event::Started(d) => Event::Started(self.redact(d)),
            Event::Completed(u) => Event::Completed(u),
            event @ Event::Exhausted(..) => event,
            Event::Unknown(d) => Event::Unknown(self.redact(d)),
            Event::Failed(d) => Event::Failed(self.redact(d)),
            Event::Limited(d) => Event::Limited(self.redact(d)),
            Event::Auth(d) => Event::Auth(self.redact(d)),
            Event::Closed => Event::Closed,
        }
    }

    fn rejected(&self, reply: &super::http::Reply) -> Option<Event> {
        let body = self.redact(reply.body.chars().take(LIMIT as usize).collect());
        match reply.status {
            200..=299 => None,
            401 | 403 => Some(Event::Auth(format!(
                "santi send HTTP {}: {}",
                reply.status,
                brief(&body)
            ))),
            429 => Some(Event::Limited(format!(
                "santi send HTTP 429: {}",
                brief(&body)
            ))),
            code => Some(Event::Failed(format!(
                "santi send HTTP {code}: {}",
                brief(&body)
            ))),
        }
    }

    fn listen(&self, strand: &str) -> Open {
        let Ok(mut resp) = self.events(strand) else {
            return Open::Ready(None);
        };
        let status = resp.status().as_u16();
        match status {
            200..=299 => Open::Ready(Some(Stream::new(resp.into_body().into_reader()))),
            401 | 403 => {
                let body = Self::read(resp.body_mut());
                let body = self.redact(body);
                Open::Halt(Event::Auth(format!(
                    "santi events HTTP {status}: {}",
                    brief(&body)
                )))
            }
            429 => {
                let body = Self::read(resp.body_mut());
                let body = self.redact(body);
                Open::Halt(Event::Limited(format!(
                    "santi events HTTP 429: {}",
                    brief(&body)
                )))
            }
            _ => Open::Ready(None),
        }
    }

    fn read(body: &mut ureq::Body) -> String {
        let mut text = String::new();
        let _ = body.as_reader().take(LIMIT).read_to_string(&mut text);
        text
    }

    fn snapshot(&self, strand: &str) -> Option<Value> {
        let reply = self.runtime(strand).ok()?;
        if !(200..300).contains(&reply.status) {
            return None;
        }
        serde_json::from_str(&reply.body).ok()
    }
}
