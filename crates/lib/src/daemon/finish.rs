use super::prompt::reminder;
use super::{Runner, Worker};
use crate::error::Outcome;
use crate::model::{Delivery, Obligation, State, Usage};
use crate::store::Store;
use std::time::Instant;

impl Runner {
    pub(super) fn finish(&mut self, seat: &str, binding: u64, usage: Option<Usage>) -> Outcome<()> {
        let Some(w) = self.workers.get_mut(seat) else {
            return Ok(());
        };
        let ids: Vec<u64> = w.outstanding.keys().copied().collect();
        let busy = w.session.busy();
        let (pending, reset) = Store::query(&self.cfg.home, |s| {
            let reset: Vec<_> = ids
                .iter()
                .copied()
                .filter(|id| released(s, w, *id))
                .collect();
            let pending = s
                .earliest(&self.cfg.formation, seat, &ids)
                .filter(|ob| !resuming(w, ob))
                .map(|ob| {
                    let asked = appealed(s, w, &ob);
                    (ob, asked)
                });
            Ok((pending, reset))
        })?;
        for id in reset {
            w.reminded.remove(&id);
            if !busy {
                w.outstanding.remove(&id);
                w.baseline.remove(&id);
            }
        }
        if !busy && pending.is_none() {
            w.outstanding.clear();
            w.baseline.clear();
        }
        let elapsed = w.clock.take().map(millis);
        let mut item = self.note(
            seat,
            binding,
            ids.first().copied(),
            (Delivery::Completed, "turn completed".to_owned()),
        );
        item.usage = usage.and_then(Usage::present);
        item.elapsed = elapsed;
        self.ackdispatch(seat, None, item)?;
        if busy {
            return Ok(());
        }
        match pending {
            Some((ob, asked)) => self.remind(seat, binding, (&ob, asked)),
            None => Ok(()),
        }
    }

    fn remind(&mut self, seat: &str, binding: u64, work: (&Obligation, bool)) -> Outcome<()> {
        if self.closed()? || !self.workers.contains_key(seat) {
            return Ok(());
        }
        let (ob, asked) = work;
        let first = self
            .workers
            .get_mut(seat)
            .is_some_and(|w| w.reminded.insert(ob.id));
        if !first {
            return self.freeze(
                seat,
                binding,
                (
                    Some(ob.id),
                    (
                        Delivery::Failed,
                        "reminder turn ended without settling obligation".to_owned(),
                    ),
                ),
                true,
            );
        }
        let text = reminder(&self.ctx(seat, binding), ob, asked);
        let sent = self.workers.get_mut(seat).map(|w| w.session.send(&text));
        match sent {
            Some(Ok(delivery)) => {
                let item = self.note(
                    seat,
                    binding,
                    Some(ob.id),
                    (delivery, "reminder".to_owned()),
                );
                self.ackdispatch(seat, None, item)
            }
            Some(Err(err)) => self.abort(seat, binding, (Some(ob.id), err)),
            None => Ok(()),
        }
    }
}

fn released(store: &Store, worker: &Worker, id: u64) -> bool {
    store
        .ledger
        .obligations
        .get(&id)
        .is_none_or(|ob| ob.state != State::Pending || resuming(worker, ob))
}

fn resuming(worker: &Worker, ob: &Obligation) -> bool {
    ob.resume
        .is_some_and(|seq| seq > worker.outstanding.get(&ob.id).copied().unwrap_or(0))
}

fn appealed(store: &Store, worker: &Worker, ob: &Obligation) -> bool {
    let start = worker
        .outstanding
        .get(&ob.id)
        .copied()
        .unwrap_or(worker.watermark);
    store
        .ledger
        .posts
        .iter()
        .rev()
        .filter(|post| post.formation == ob.formation && post.sequence > start && post.id > ob.id)
        .filter(|post| post.binding == Some(worker.binding))
        .any(|post| post.mentions.iter().any(|mention| mention == "coordinator"))
}

fn millis(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}
