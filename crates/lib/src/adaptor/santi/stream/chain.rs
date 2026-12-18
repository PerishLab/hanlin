use super::proof::{Pause, Snapshot};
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
    terminal: bool,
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
            terminal: false,
        }
    }

    pub(super) fn check(&mut self, worker: &Worker) -> Verdict {
        if self.hops == 0 && self.probes == 0 && !worker.track(&self.tail) {
            return Verdict::Pending;
        }
        let Some(snap) = worker.client.snapshot(&worker.strand) else {
            return Verdict::Lost("runtime snapshot unavailable".to_owned());
        };
        let snap = Snapshot(snap);
        loop {
            let Some(tail) = self.tail.as_deref() else {
                return self.wait("missing receipt turn");
            };
            let Some(turn) = snap.turn(tail) else {
                return self.wait("missing runtime turn");
            };
            match snap.inputs(tail) {
                0 if self.hops > 0 => return self.wait("missing continuation drain"),
                0 | 1 => {}
                _ => return Self::mixed(tail),
            }
            match status(turn) {
                Some("failed") => {
                    return Verdict::Settled(diagnose(Some(&snap.0), &self.receipt, &self.ids));
                }
                Some("running") if self.hops > 0 => return Verdict::Pending,
                Some("completed") => {}
                _ => return self.wait("missing terminal turn status"),
            }
            if snap.finished(turn) {
                if self.hops > 0 && !self.terminal {
                    self.terminal = true;
                    return Verdict::Pending;
                }
                return Verdict::Settled(Event::Completed(usage(&snap.0, &self.ids)));
            }
            let Some(pause) = snap.pause(turn) else {
                return self.wait("missing final round or pause drain evidence");
            };
            if let Err(verdict) = self.advance(worker, &snap, pause) {
                return verdict;
            }
        }
    }

    fn advance(
        &mut self,
        worker: &Worker,
        snap: &Snapshot,
        pause: Pause<'_>,
    ) -> Result<(), Verdict> {
        let id = pause.next;
        if self.ids.contains(id) {
            return Err(self.wait("repeated pause consumer"));
        }
        if snap.inputs(id) > 1 {
            return Err(Self::mixed(id));
        }
        let Some(next) = snap.turn(id) else {
            return Err(self.stranded(worker, id));
        };
        if !matches!(next["trigger"].as_str(), Some("system" | "strand_send"))
            || next["from"] != pause.seq
            || next["to"].as_i64().is_some_and(|end| end < pause.seq)
        {
            return Err(self.wait("inconsistent pause consumer range"));
        }
        if self.hops == HOPS {
            if status(next) == Some("running") {
                worker.client.interrupt(&worker.strand, Some(id.to_owned()));
            }
            let tail = self.tail.as_deref().unwrap_or_default();
            return Err(Verdict::Settled(Event::Failed(format!(
                "santi execution_pause exceeded {HOPS} continuation hops at turn {tail}"
            ))));
        }
        let next = Some(id.to_owned());
        if !worker.track(&next) {
            return Err(Verdict::Pending);
        }
        self.ids.insert(id.to_owned());
        self.tail = next;
        self.hops += 1;
        self.probes = 0;
        self.terminal = false;
        Ok(())
    }

    fn stranded(&mut self, worker: &Worker, id: &str) -> Verdict {
        let active = worker
            .client
            .activity(&worker.strand)
            .filter(|turn| turn == id);
        if active.is_some() && !worker.track(&active) {
            return Verdict::Pending;
        }
        self.probes += 1;
        if self.probes < PROBES {
            return Verdict::Pending;
        }
        if active.is_some() {
            worker.client.interrupt(&worker.strand, active);
        }
        Verdict::Settled(Event::Failed(format!(
            "santi execution_pause spawned no continuation for turn {}",
            self.tail.as_deref().unwrap_or_default()
        )))
    }

    fn wait(&mut self, reason: &str) -> Verdict {
        self.probes += 1;
        if self.probes < PROBES {
            return Verdict::Pending;
        }
        let tail = self.tail.as_deref().unwrap_or("unknown");
        Verdict::Settled(Event::Unknown(format!(
            "santi turn {tail} unresolved after {PROBES} probes: {reason}"
        )))
    }

    fn mixed(id: &str) -> Verdict {
        Verdict::Settled(Event::Unknown(format!(
            "santi continuation {id} consumed mixed inbox input"
        )))
    }
}

fn status(turn: &Value) -> Option<&str> {
    turn.get("status").and_then(Value::as_str)
}
