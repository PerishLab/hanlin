use super::Codex;
use crate::adaptor::fault::prefixed;
use crate::adaptor::{Event, failure, report};
use crate::model::Vendor;
use serde_json::Value;
use std::mem;

impl Codex {
    fn clear(&mut self) {
        self.turn = None;
        self.pending = None;
        self.buffered.clear();
        self.steers.clear();
        self.settled = None;
        self.ready.clear();
    }

    pub(super) fn closed(&mut self) -> Event {
        self.trace.exit(super::rpc::exit(&mut self.child, true));
        if self.active() {
            self.clear();
            return Event::Unknown("codex closed while turn active".to_owned());
        }
        Event::Closed
    }

    pub(super) fn handle(&mut self, msg: Value) -> Option<Event> {
        if msg.get("method").is_some() && msg.get("id").is_some_and(|v| !v.is_null()) {
            self.clear();
            return Some(Event::Auth(
                "approval requested under inherit policy".to_owned(),
            ));
        }
        if let Some(id) = msg.get("id").and_then(Value::as_u64) {
            return self.reply(id, &msg);
        }
        let method = msg.get("method").and_then(Value::as_str)?;
        match method {
            "thread/tokenUsage/updated" => {
                self.meter.notice(&msg, &self.thread);
                return None;
            }
            "turn/started" => {
                if self.pending.is_some()
                    && msg.pointer("/params/threadId").and_then(Value::as_str)
                        == Some(self.thread.as_str())
                    && let Some(tid) = msg.pointer("/params/turn/id").and_then(Value::as_str)
                {
                    return self.confirm(tid);
                }
                return None;
            }
            "turn/completed" => {}
            _ => {
                self.trace.codex(&msg, &self.thread);
                return None;
            }
        }
        if msg.pointer("/params/threadId").and_then(Value::as_str) != Some(self.thread.as_str()) {
            return None;
        }
        let tid = msg.pointer("/params/turn/id").and_then(Value::as_str)?;
        if self.turn.as_deref() != Some(tid) {
            return None;
        }
        self.turn = None;
        let st = msg.pointer("/params/turn/status").and_then(Value::as_str);
        let status = st.unwrap_or("completed");
        self.trace.stop(Some(status));
        if status != "completed" {
            self.clear();
            return Some(rejected(status, &msg["params"]["turn"]["error"]));
        }
        let done = self.finish(&msg);
        if self.pending.is_some() || !self.steers.is_empty() {
            self.settled = Some(done);
            return None;
        }
        Some(done)
    }

    fn finish(&mut self, msg: &Value) -> Event {
        let raw = msg
            .pointer("/params/turn/usage")
            .or_else(|| msg.pointer("/params/usage"));
        if let Some(raw) = raw {
            self.meter.fallback(raw);
        }
        Event::Completed(self.meter.settle())
    }

    fn reply(&mut self, id: u64, msg: &Value) -> Option<Event> {
        if Some(id) == self.pending {
            self.pending = None;
            if let Some(err) = msg.get("error") {
                self.buffered.clear();
                self.turn = None;
                self.steers.clear();
                self.release();
                self.ready
                    .push_back(failure(err, Vendor::Codex, "turn/start"));
                return self.ready.pop_front();
            }
            self.release();
            if let Some(tid) = msg.pointer("/result/turn/id").and_then(Value::as_str) {
                let started = self.confirm(tid);
                self.enqueue(started);
            }
            if self.turn.is_none() {
                self.buffered.clear();
                self.steers.clear();
                self.release();
                self.ready
                    .push_back(Event::Unknown("turn/start returned no turn id".to_owned()));
                return self.ready.pop_front();
            }
            let extra = self.flush();
            self.enqueue(extra);
            return self.ready.pop_front();
        }
        let saved = self.steers.remove(&id)?;
        if let Some(error) = msg.get("error") {
            let event = failure(error, Vendor::Codex, "turn/steer");
            if !matches!(&event, Event::Failed(_)) {
                self.clear();
                return Some(event);
            }
            if self.pending.is_some() || !self.steers.is_empty() {
                self.buffered.push(saved);
                return None;
            }
            self.resume(&saved);
            return self.ready.pop_front();
        }
        self.ready
            .push_back(Event::Accepted("turn steered".to_owned()));
        if self.pending.is_none() && self.steers.is_empty() {
            if !self.buffered.is_empty() {
                let extra = self.flush();
                self.enqueue(extra);
            } else if self.turn.is_none() {
                self.release();
            }
        }
        self.ready.pop_front()
    }

    fn confirm(&mut self, tid: &str) -> Option<Event> {
        if tid.is_empty() || self.turn.as_deref() == Some(tid) || self.settled.is_some() {
            return None;
        }
        self.turn = Some(tid.to_owned());
        Some(Event::Started("turn started".to_owned()))
    }

    fn enqueue(&mut self, event: Option<Event>) {
        if let Some(ev) = event {
            self.ready.push_back(ev);
        }
    }

    fn flush(&mut self) -> Option<Event> {
        let queued = mem::take(&mut self.buffered);
        if queued.is_empty() {
            return None;
        }
        let Some(tid) = self.turn.clone() else {
            self.resume(&queued.join("\n"));
            return None;
        };
        for text in queued {
            if let Err(err) = self.steer(&tid, &text) {
                return Some(Event::Failed(err.to_string()));
            }
        }
        None
    }

    fn release(&mut self) {
        if self.pending.is_some() || !self.steers.is_empty() {
            return;
        }
        if let Some(ev) = self.settled.take() {
            self.ready.push_back(ev);
        }
    }

    fn resume(&mut self, text: &str) {
        self.release();
        if let Err(err) = self.start(text) {
            self.ready.push_back(Event::Failed(err.to_string()));
        }
    }
}

fn rejected(status: &str, error: &Value) -> Event {
    let message = error["message"].as_str().or_else(|| error.as_str());
    let extra = error["additionalDetails"]
        .as_str()
        .filter(|detail| !detail.trim().is_empty());
    let detail = match (message, extra) {
        (Some(e), Some(a)) if prefixed(e) && !e.contains(a) => format!("{e} ({a})"),
        (Some(e), _) if prefixed(e) => e.to_owned(),
        (Some(e), Some(a)) if !e.contains(a) => format!("turn {status}: {e} ({a})"),
        (Some(e), _) if e == status => e.to_owned(),
        (Some(e), _) => format!("turn {status}: {e}"),
        (None, Some(a)) if prefixed(a) => a.to_owned(),
        (None, Some(a)) => format!("turn {status}: {a}"),
        (None, None) => format!("turn {status}"),
    };
    report(detail, error, Vendor::Codex, "turn/completed")
}
