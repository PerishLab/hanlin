use super::policy::quarantine;
use super::provision::assignment;
use super::step::failure;
use super::{Config, Runner, git};
use crate::adaptor::Exhaustion;
use crate::engine::{Profile, quota, verifier};
use crate::error::{Fault, Outcome};
use crate::model::{Delivery, Duty, Obligation, Observation, Seat, State, epoch};
use crate::store::Store;
use std::time::SystemTime;

enum Recovery {
    Local,
    Runtime,
    Pristine,
}

impl Runner {
    pub(super) fn accept(
        &mut self,
        seat: &str,
        binding: u64,
        pair: (Delivery, String),
    ) -> Outcome<()> {
        let ob = self
            .workers
            .get(seat)
            .and_then(|w| w.outstanding.keys().next().copied());
        let item = self.note(seat, binding, ob, pair);
        self.ackdispatch(seat, None, item)
    }

    pub(super) fn refuse(&mut self, ob: &Obligation, binding: u64, err: Fault) -> Outcome<()> {
        self.freeze(
            &ob.seat,
            binding,
            (Some(ob.id), (Delivery::Failed, err.to_string())),
            false,
        )?;
        self.notify();
        if Store::query(&self.cfg.home, |s| Ok(s.noted(&ob.formation, binding)))? {
            return Ok(());
        }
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

    pub(super) fn uncertain(
        &mut self,
        seat: &str,
        binding: u64,
        obligation: Option<u64>,
        err: Fault,
    ) -> Outcome<()> {
        self.freeze(
            seat,
            binding,
            (obligation, (Delivery::Unknown, err.to_string())),
            false,
        )
    }

    pub(super) fn freeze(
        &mut self,
        seat: &str,
        binding: u64,
        info: (Option<u64>, (Delivery, String)),
        runtime: bool,
    ) -> Outcome<()> {
        let (obligation, pair) = info;
        let item = self.note(seat, binding, obligation, pair);
        self.stop(item, runtime, None)
    }

    pub(super) fn exhaust(
        &mut self,
        completed: Observation,
        obligation: Option<u64>,
        evidence: Exhaustion,
    ) -> Outcome<()> {
        let item = self.note(
            &completed.seat,
            completed.binding,
            obligation,
            (Delivery::Limited, evidence.to_string()),
        );
        self.stop(item, true, Some((completed, evidence)))
    }

    fn stop(
        &mut self,
        mut item: Observation,
        runtime: bool,
        completed: Option<(Observation, Exhaustion)>,
    ) -> Outcome<()> {
        let (seat, binding, obligation) = (item.seat.clone(), item.binding, item.obligation);
        let mut pristine = false;
        if let Some(w) = self.workers.get_mut(&seat).filter(|w| w.binding == binding) {
            let base = obligation
                .and_then(|oid| w.baseline.get(&oid))
                .and_then(Option::as_ref);
            let now = git::snapshot(&w.cwd);
            let diagnosis = git::diagnose(base, now.as_ref());
            item.detail = format!("{} {diagnosis}", w.session.evidence().attach(item.detail));
            pristine = matches!((base, now.as_ref()), (Some(b), Some(n)) if b == n && b.clean() && n.clean());
        }
        let recovery = match (runtime, pristine) {
            (false, _) => Recovery::Local,
            (true, false) => Recovery::Runtime,
            (true, true) => Recovery::Pristine,
        };
        let mut switched = false;
        let cfg = &self.cfg;
        let open = Store::mutate(&cfg.home, |s| {
            if s.closed(&cfg.formation) {
                return Ok(false);
            }
            if let Some((completed, _)) = completed.as_ref() {
                let observed = SystemTime::now();
                s.turn(completed.clone(), observed, false)?;
                item.at = epoch(observed);
            }
            switched = retire(s, cfg, (item, completed.map(|(_, proof)| proof)), recovery)?;
            Ok(true)
        })?;
        if !open {
            self.shutdown();
            return Ok(());
        }
        if let Some(mut w) = self.workers.remove(&seat) {
            w.session.shutdown();
        }
        self.staled.insert(binding);
        if !switched && let Some(oid) = obligation {
            self.halted.insert((oid, binding));
        }
        Ok(())
    }
}

fn retire(
    store: &mut Store,
    cfg: &Config,
    incident: (Observation, Option<Exhaustion>),
    recovery: Recovery,
) -> Outcome<bool> {
    let (mut item, evidence) = incident;
    let current = store
        .stale(&item.formation, &item.seat, item.binding)
        .is_ok();
    item.obligation = store.unsettled(item.obligation);
    let item = store.observe(item)?;
    if let Some(evidence) = evidence.filter(|_| current) {
        store.deplete(&item, evidence);
    } else {
        store.conclude(&item, false);
    }
    if item.delivery == Delivery::Policy {
        if current {
            quarantine(store, &item)?;
        }
        return Ok(false);
    }
    if matches!(recovery, Recovery::Local) || !recoverable(item.delivery) {
        return Ok(false);
    }
    let Some(slot) = eligible(store, &item, recovery).cloned() else {
        return Ok(false);
    };
    let Some(failed) = slot.history.iter().find(|entry| entry.id == item.binding) else {
        return Ok(false);
    };
    let profile = Profile {
        formation: &cfg.formation,
        seat: &item.seat,
        template: &failed.snapshot.template,
        tier: Some(failed.snapshot.tier),
        cwd: &cfg.cwd,
    };
    let mut req = assignment(store, &profile, &item.seat, &slot);
    req.template.clone_from(&failed.snapshot.template);
    req.tier = Some(failed.snapshot.tier);
    req.cwd.clone_from(&failed.snapshot.cwd);
    let limited = item.delivery == Delivery::Limited;
    match store.reroute(req, failed, limited) {
        Ok(next) => {
            if evidence.is_some() || limited {
                store.redirect(
                    (&item.formation, &item.seat, next.id),
                    item.binding,
                    Some(item.id),
                );
            }
            Ok(true)
        }
        Err(err) => {
            let reason = quota::reason(&err).map(str::to_owned).or_else(|| {
                evidence.and_then(|_| store.cooldown(&failed.snapshot, quota::now(), None))
            });
            if let Some(reason) = reason
                && let Some(obs) = store
                    .ledger
                    .observations
                    .last_mut()
                    .filter(|obs| obs.id == item.id)
            {
                obs.detail
                    .push_str(&format!(" No eligible fallback: {reason}."));
            }
            Ok(false)
        }
    }
}

fn eligible<'a>(store: &'a Store, item: &Observation, recovery: Recovery) -> Option<&'a Seat> {
    let oid = item.obligation?;
    let ob = store.ledger.obligations.get(&oid)?;
    let form = store.ledger.formations.get(&item.formation)?;
    let slot = form.seats.get(&item.seat)?;
    if ob.state != State::Pending || ob.verdict.is_some() {
        return None;
    }
    if (ob.formation.as_str(), ob.seat.as_str()) != (item.formation.as_str(), item.seat.as_str())
        || slot.current != Some(item.binding)
    {
        return None;
    }
    let previous = store
        .ledger
        .observations
        .iter()
        .any(|o| o.id != item.id && o.obligation == Some(oid) && recoverable(o.delivery));
    let allowed = match (ob.duty, ob.artifact.as_ref(), recovery) {
        (Duty::Verify, _, _) => verifier(slot),
        (Duty::Implement, None, Recovery::Pristine) if slot.role == "author" => {
            pristine(store, item, slot, oid)
        }
        _ => false,
    };
    (!previous && allowed).then_some(slot)
}

fn pristine(store: &Store, item: &Observation, slot: &Seat, oid: u64) -> bool {
    let ledger = &store.ledger;
    let fresh = slot.history.iter().all(|b| {
        b.id == item.binding
            || ledger.supply.iter().any(|event| {
                event.kind == crate::model::Disposition::Rerouted
                    && event.previous == Some(b.id)
                    && event.observation.is_none()
            })
    });
    let clean = !ledger
        .obligations
        .values()
        .any(|other| other.id != oid && dirty(&ledger.observations, item, other));
    let silent = !posted(&ledger.posts, item);
    fresh && clean && silent
}

fn posted(posts: &[crate::model::Post], item: &Observation) -> bool {
    posts.iter().any(|p| {
        if p.formation != item.formation {
            return false;
        }
        p.author == item.seat || (item.delivery != Delivery::Limited && p.author == "coordinator")
    })
}

fn dirty(observations: &[Observation], item: &Observation, other: &Obligation) -> bool {
    if (other.formation.as_str(), other.seat.as_str())
        != (item.formation.as_str(), item.seat.as_str())
    {
        return false;
    }
    let settled = other.state != State::Pending || other.artifact.is_some();
    settled || other.verdict.is_some() || observed(observations, item, other.id)
}

fn observed(observations: &[Observation], item: &Observation, oid: u64) -> bool {
    observations.iter().any(|obs| {
        obs.formation == item.formation && obs.seat == item.seat && obs.obligation == Some(oid)
    })
}

fn recoverable(delivery: Delivery) -> bool {
    matches!(
        delivery,
        Delivery::Limited | Delivery::Auth | Delivery::Failed
    )
}
