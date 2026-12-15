use super::prompt::reminder;
use super::{Runner, Worker};
use crate::adaptor::Exhaustion;
use crate::error::Outcome;
use crate::model::{Delivery, Duty, Obligation, Observation, State, Usage};
use crate::store::Store;
use std::time::{Instant, SystemTime};

impl Runner {
    pub(super) fn finish(
        &mut self,
        seat: &str,
        binding: u64,
        usage: Option<Usage>,
        limited: Option<Exhaustion>,
    ) -> Outcome<()> {
        let Some(w) = self.workers.get_mut(seat) else {
            return Ok(());
        };
        let ids: Vec<u64> = w.outstanding.keys().copied().collect();
        let busy = w.session.busy();
        let scout = w.scout;
        let (pending, reset, owed) = Store::query(&self.cfg.home, |s| {
            let reset: Vec<_> = ids
                .iter()
                .copied()
                .filter(|id| released(s, w, *id))
                .collect();
            let pending = s
                .earliest(&self.cfg.formation, seat, &ids)
                .filter(|ob| !resuming(w, ob))
                .map(|ob| {
                    let (asked, posted) = activity(s, w, &ob);
                    let owner = (ob.duty == Duty::Verify)
                        .then(|| {
                            ob.against
                                .and_then(|pid| s.ledger.obligations.get(&pid))
                                .map(|p| p.seat.clone())
                        })
                        .flatten();
                    Pending {
                        ob,
                        asked,
                        posted,
                        owner,
                    }
                });
            Ok((pending, reset, s.owed(&self.cfg.formation, binding)))
        })?;
        if limited.is_none() {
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
        if let Some(detail) = limited {
            let obligation = pending.as_ref().map(|p| p.ob.id).or(item.obligation);
            return self.exhaust(item, obligation, detail);
        }
        self.ackdispatch(seat, None, item)?;
        if busy || owed {
            return Ok(());
        }
        match pending {
            Some(work) => self.remind(seat, binding, work),
            None if scout => {
                if let Some(mut worker) = self.workers.remove(seat) {
                    worker.session.shutdown();
                }
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn remind(&mut self, seat: &str, binding: u64, work: Pending) -> Outcome<()> {
        if self.closed()? || !self.workers.contains_key(seat) {
            return Ok(());
        }
        let Pending {
            ob,
            asked,
            posted,
            owner,
        } = work;
        let first = self
            .workers
            .get_mut(seat)
            .is_some_and(|w| w.reminded.insert(ob.id));
        if !first {
            let detail = if posted {
                "reminder turn ended without settling obligation (board post published without settlement command)"
            } else {
                "reminder turn ended without settling obligation"
            };
            return self.freeze(
                seat,
                binding,
                (Some(ob.id), (Delivery::Failed, detail.to_owned())),
                true,
            );
        }
        let ctx = self.ctx(seat, binding);
        let mut text = if self.workers[seat].scout {
            ctx.inquiry(&ob)
        } else {
            reminder(&ctx, &ob, asked, owner.as_deref())
        };
        let Some(context) = self.claim(seat, (binding, ob.id))? else {
            return Ok(());
        };
        context.append(&mut text);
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
            Some(Err(err)) => self.uncertain(seat, binding, Some(ob.id), err),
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

struct Pending {
    ob: Obligation,
    asked: bool,
    posted: bool,
    owner: Option<String>,
}

fn activity(store: &Store, worker: &Worker, ob: &Obligation) -> (bool, bool) {
    let start = worker
        .outstanding
        .get(&ob.id)
        .copied()
        .unwrap_or(worker.watermark);
    let mut posted = false;
    let mut asked = false;
    for post in store
        .ledger
        .posts
        .iter()
        .rev()
        .filter(|post| post.formation == ob.formation && post.sequence > start && post.id > ob.id)
        .filter(|post| post.binding == Some(worker.binding))
    {
        posted = true;
        if post.mentions.iter().any(|mention| mention == "coordinator") {
            asked = true;
            break;
        }
    }
    (asked, posted)
}

fn millis(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

impl Store {
    pub(super) fn turn(
        &mut self,
        mut item: Observation,
        observed: SystemTime,
        continuing: bool,
    ) -> Outcome<Observation> {
        if matches!(item.delivery, Delivery::Started | Delivery::Completed) {
            let turn = self
                .ledger()
                .observations
                .iter()
                .rev()
                .filter(|prior| prior.binding == item.binding)
                .take_while(|prior| prior.delivery != Delivery::Completed)
                .find(|prior| {
                    prior.delivery == Delivery::Started
                        || (prior.delivery == Delivery::Queued
                            && matches!(prior.detail.as_str(), "dispatched" | "reminder"))
                });
            if let Some(prior) = turn {
                item.obligation = prior.obligation;
            }
        }
        self.record(item, observed, continuing)
    }
}
