use super::Runner;
use super::prompt::reminder;
use crate::error::Outcome;
use crate::model::{Delivery, Obligation, Usage};
use crate::store::Store;
use std::time::Instant;

impl Runner {
    pub(super) fn finish(&mut self, seat: &str, binding: u64, usage: Option<Usage>) -> Outcome<()> {
        let ids: Vec<u64> = self
            .workers
            .get(seat)
            .map(|w| w.outstanding.iter().copied().collect())
            .unwrap_or_default();
        let pending = Store::query(&self.cfg.home, |s| {
            Ok(s.earliest(&self.cfg.formation, seat, &ids))
        })?;
        let busy = self.workers.get(seat).is_some_and(|w| w.session.busy());
        if !busy
            && pending.is_none()
            && let Some(w) = self.workers.get_mut(seat)
        {
            w.outstanding.clear();
        }
        let elapsed = self
            .workers
            .get_mut(seat)
            .and_then(|w| w.clock.take().map(millis));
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
            Some(ob) => self.remind(seat, binding, &ob),
            None => Ok(()),
        }
    }

    fn remind(&mut self, seat: &str, binding: u64, ob: &Obligation) -> Outcome<()> {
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
                        "turn ended without settling obligation".to_owned(),
                    ),
                ),
            );
        }
        let text = reminder(&self.ctx(seat, binding), ob);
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

fn millis(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}
