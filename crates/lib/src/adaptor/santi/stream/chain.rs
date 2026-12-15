use super::{Verdict, Worker};
use crate::adaptor::Event;
use crate::adaptor::santi::meter::{diagnose, transitions, turns, usage};
use serde_json::Value;
use std::collections::BTreeSet;

const HOPS: u8 = 8;
const PROBES: u8 = 16;

pub(super) struct Chain {
    receipt: Value,
    ids: BTreeSet<String>,
    tail: Option<String>,
    hops: u8,
    probes: u8,
    confirmed: bool,
}

#[derive(Clone, Copy)]
struct Pause {
    seq: i64,
    after: Option<i64>,
}

impl Chain {
    pub(super) fn new(receipt: Value, fallback: Option<&str>) -> Self {
        let tail = transitions(&receipt)
            .next_back()
            .or(fallback)
            .map(str::to_owned);
        let ids = turns(&receipt, fallback);
        Self {
            receipt,
            ids,
            tail,
            hops: 0,
            probes: 0,
            confirmed: false,
        }
    }

    pub(super) fn check(&mut self, worker: &Worker) -> Verdict {
        let Some(snap) = worker.client.snapshot(&worker.strand) else {
            return Verdict::Lost("runtime snapshot unavailable".to_owned());
        };
        let records = list(&snap, "turns");
        loop {
            let Some(tail) = self.tail.as_deref() else {
                return Verdict::Settled(Event::Completed(usage(&snap, &self.ids)));
            };
            let current = record(records, tail);
            if self.hops > 0 {
                match current.and_then(status) {
                    Some("running") | None => return Verdict::Pending,
                    Some("failed") => {
                        return Verdict::Settled(diagnose(Some(&snap), &self.receipt, &self.ids));
                    }
                    Some("completed") => {}
                    Some(other) => {
                        return Verdict::Lost(format!("unexpected continuation status: {other}"));
                    }
                }
            }
            let Some(seq) = pause(&snap, tail) else {
                if current.is_some() && !self.confirmed {
                    self.confirmed = true;
                    return Verdict::Pending;
                }
                return Verdict::Settled(Event::Completed(usage(&snap, &self.ids)));
            };
            let after = current
                .and_then(|turn| turn.get("from"))
                .and_then(Value::as_i64);
            if let Err(verdict) = self.advance(worker, records, Pause { seq, after }) {
                return verdict;
            }
        }
    }

    fn advance(&mut self, worker: &Worker, records: &[Value], pause: Pause) -> Result<(), Verdict> {
        let next = self.successor(records, pause);
        if self.hops == HOPS {
            let active = self.activity(worker, records, pause).or_else(|| {
                next.filter(|turn| status(turn) == Some("running"))
                    .and_then(identity)
                    .map(str::to_owned)
            });
            if active.is_some() {
                worker.client.interrupt(&worker.strand, active);
            }
            let tail = self.tail.as_deref().unwrap_or_default();
            return Err(Verdict::Settled(Event::Failed(format!(
                "santi execution_pause exceeded {HOPS} continuation hops at turn {tail}"
            ))));
        }
        let Some(next) = next.and_then(identity).map(str::to_owned) else {
            let active = self.activity(worker, records, pause);
            if !worker.track(&active) {
                return Err(Verdict::Pending);
            }
            return Err(self.wait(worker, active));
        };
        let next = Some(next);
        if !worker.track(&next) {
            return Err(Verdict::Pending);
        }
        self.ids.extend(next.iter().cloned());
        self.tail = next;
        self.hops += 1;
        self.probes = 0;
        self.confirmed = false;
        Ok(())
    }

    fn wait(&mut self, worker: &Worker, active: Option<String>) -> Verdict {
        self.probes += 1;
        if self.probes < PROBES {
            return Verdict::Pending;
        }
        if let Some(turn) = active.or_else(|| worker.client.activity(&worker.strand)) {
            worker.client.interrupt(&worker.strand, Some(turn));
        }
        Verdict::Settled(Event::Failed(format!(
            "santi execution_pause spawned no continuation for turn {}",
            self.tail.as_deref().unwrap_or_default()
        )))
    }

    fn successor<'a>(&self, records: &'a [Value], pause: Pause) -> Option<&'a Value> {
        records
            .iter()
            .filter_map(|turn| self.position(turn, pause).map(|pos| (pos, turn)))
            .min_by_key(|(pos, _)| (*pos > pause.seq, pos.abs_diff(pause.seq)))
            .map(|(_, turn)| turn)
    }

    fn position(&self, turn: &Value, pause: Pause) -> Option<i64> {
        let trigger = turn.get("trigger")?.as_str()?;
        if self.ids.contains(identity(turn)?) || !matches!(trigger, "system" | "strand_send") {
            return None;
        }
        let from = turn.get("from")?.as_i64()?;
        if pause.after.is_some_and(|after| from <= after) {
            return None;
        }
        let to = turn.get("to").and_then(Value::as_i64);
        (from >= pause.seq || to.is_some_and(|to| to >= pause.seq)).then_some(from)
    }

    fn activity(&self, worker: &Worker, records: &[Value], pause: Pause) -> Option<String> {
        let id = worker.client.activity(&worker.strand)?;
        (!self.ids.contains(&id)
            && record(records, &id).is_none_or(|turn| self.position(turn, pause).is_some()))
        .then_some(id)
    }
}

fn pause(snap: &Value, tail: &str) -> Option<i64> {
    list(snap, "messages").iter().find_map(|item| {
        let kind = item.pointer("/message/kind")?.as_str()?;
        if !matches!(kind, "system" | "santi_system") {
            return None;
        }
        let text = item.get("text")?.as_str()?;
        let marker = text
            .lines()
            .any(|line| line.trim() == "kind: execution_pause");
        let owner = text
            .lines()
            .find_map(|line| line.trim().strip_prefix("turn:"))
            .map(str::trim);
        if marker && owner == Some(tail) {
            return item.pointer("/relation/seq")?.as_i64();
        }
        None
    })
}

fn list<'a>(snap: &'a Value, key: &str) -> &'a [Value] {
    snap.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn identity(turn: &Value) -> Option<&str> {
    turn.get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
}

fn record<'a>(records: &'a [Value], id: &str) -> Option<&'a Value> {
    records.iter().find(|turn| identity(turn) == Some(id))
}

fn status(turn: &Value) -> Option<&str> {
    turn.get("status").and_then(Value::as_str)
}
