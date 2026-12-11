use super::provision::assignment;
use super::step::failure;
use super::{Config, Runner};
use crate::engine::{Profile, verifier};
use crate::error::{Fault, Outcome};
use crate::model::{Delivery, Duty, Obligation, Observation, Seat, State};
use crate::store::Store;

impl Runner {
    pub(super) fn refuse(&mut self, ob: &Obligation, binding: u64, err: Fault) -> Outcome<()> {
        self.freeze(
            &ob.seat,
            binding,
            (Some(ob.id), (Delivery::Failed, err.to_string())),
            false,
        )?;
        self.notify();
        Err(err)
    }

    pub(super) fn abort(
        &mut self,
        seat: &str,
        binding: u64,
        info: (Option<u64>, Fault),
    ) -> Outcome<()> {
        let (obligation, err) = info;
        self.freeze(seat, binding, (obligation, failure(&err)), true)
    }

    pub(super) fn freeze(
        &mut self,
        seat: &str,
        binding: u64,
        info: (Option<u64>, (Delivery, String)),
        runtime: bool,
    ) -> Outcome<()> {
        let (obligation, (delivery, mut detail)) = info;
        if let Some(w) = self.workers.get_mut(seat) {
            detail = w.session.evidence().attach(detail);
        }
        let item = self.note(seat, binding, obligation, (delivery, detail));
        let mut switched = false;
        let cfg = &self.cfg;
        let open = Store::mutate(&cfg.home, |s| {
            if s.closed(&cfg.formation) {
                return Ok(false);
            }
            switched = retire(s, cfg, item, runtime)?;
            Ok(true)
        })?;
        if !open {
            self.shutdown();
            return Ok(());
        }
        if let Some(mut w) = self.workers.remove(seat) {
            w.session.shutdown();
        }
        self.staled.insert(binding);
        if !switched && let Some(oid) = obligation {
            self.halted.insert((oid, binding));
        }
        Ok(())
    }
}

fn retire(store: &mut Store, cfg: &Config, mut item: Observation, runtime: bool) -> Outcome<bool> {
    let _ = store.stale(&item.formation, &item.seat, item.binding);
    item.obligation = store.unsettled(item.obligation);
    let item = store.observe(item)?;
    if !runtime || !recoverable(item.delivery) {
        return Ok(false);
    }
    let Some(slot) = eligible(store, &item).cloned() else {
        return Ok(false);
    };
    let Some(failed) = slot.history.iter().find(|entry| entry.id == item.binding) else {
        return Ok(false);
    };
    let profile = Profile {
        formation: &cfg.formation,
        seat: &item.seat,
        template: &cfg.template,
        tier: Some(cfg.tier),
        cwd: &cfg.cwd,
    };
    let req = assignment(store, &profile, &item.seat, &slot);
    Ok(store.reroute(req, failed).is_ok())
}

fn eligible<'a>(store: &'a Store, item: &Observation) -> Option<&'a Seat> {
    let oid = item.obligation?;
    let ob = store.ledger.obligations.get(&oid)?;
    let slot = store
        .ledger
        .formations
        .get(&item.formation)?
        .seats
        .get(&item.seat)?;
    if ob.duty != Duty::Verify || ob.state != State::Pending || ob.verdict.is_some() {
        return None;
    }
    if (ob.formation.as_str(), ob.seat.as_str()) != (item.formation.as_str(), item.seat.as_str())
        || slot.current != Some(item.binding)
        || !verifier(slot)
    {
        return None;
    }
    let previous = store
        .ledger
        .observations
        .iter()
        .any(|o| o.id != item.id && o.obligation == Some(oid) && recoverable(o.delivery));
    (!previous).then_some(slot)
}

fn recoverable(delivery: Delivery) -> bool {
    matches!(
        delivery,
        Delivery::Limited | Delivery::Auth | Delivery::Failed
    )
}
