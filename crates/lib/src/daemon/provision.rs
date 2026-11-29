use super::Config;
use crate::engine::distinct::verifier;
use crate::engine::{Assign, Profile};
use crate::error::{Fault, Outcome};
use crate::model::{
    Activity, Binding, Delivery, Duty, Lifecycle, Observation, Seat, Snapshot, State, Status,
    Vendor,
};
use crate::store::Store;
use std::collections::BTreeSet;

pub fn preflight(store: &Store, cfg: &Profile<'_>) -> Outcome<()> {
    let form = store.checkopen(cfg.formation)?;
    if !form.distinct || !form.seats.contains_key("verifier") {
        return Ok(());
    }
    let mut preview = store.clone();
    for (seat, _) in pending(store, cfg.formation) {
        let slot = preview.checkopen(cfg.formation)?.seats.get(&seat).cloned();
        if let Some(slot) = slot.filter(|s| !verifier(s) && vacant(s)) {
            let req = assignment(&mut preview, cfg, &seat, &slot);
            preview.bind(req)?;
        }
    }
    if let Some(binding) = preview.current(cfg.formation, cfg.seat) {
        preview.checkreserve(cfg.formation, cfg.seat, &binding.snapshot)?;
    }
    Ok(())
}

pub(super) fn provision(store: &mut Store, cfg: &Config) -> Outcome<Option<Fault>> {
    let profile = Profile {
        formation: &cfg.formation,
        seat: "verifier",
        template: &cfg.template,
        tier: Some(cfg.tier),
        cwd: &cfg.cwd,
    };
    let Some(form) = store.ledger.formations.get(profile.formation) else {
        return Ok(None);
    };
    if form.status == Status::Closed {
        return Ok(None);
    }
    if let Err(err) = super::step::promote(store, profile.formation) {
        freeze(store, &profile, (profile.seat, None), &err)?;
        return Ok(Some(err));
    }
    for (seat, id) in pending(store, profile.formation) {
        let slot = store
            .checkopen(profile.formation)?
            .seats
            .get(&seat)
            .cloned();
        if let Some(slot) = slot.filter(vacant) {
            let req = assignment(store, &profile, &seat, &slot);
            if let Err(err) = store.bind(req) {
                freeze(store, &profile, (&seat, Some(id)), &err)?;
                return Ok(Some(err));
            }
        }
    }
    Ok(None)
}

fn pending(store: &Store, formation: &str) -> Vec<(String, u64)> {
    store
        .ledger
        .obligations
        .values()
        .filter(|o| o.formation == formation && o.state == State::Pending)
        .map(|o| (o.seat.clone(), o.id))
        .collect()
}

fn vacant(slot: &Seat) -> bool {
    slot.current.is_none()
}

fn assignment(store: &mut Store, cfg: &Profile<'_>, seat: &str, slot: &Seat) -> Assign {
    let tag = store.allocate();
    let origin = verifier(slot)
        .then(|| verifysource(store, cfg, seat))
        .flatten();
    let template = origin
        .and_then(|s| s.template.as_deref())
        .or(slot.template.as_deref())
        .unwrap_or(cfg.template)
        .to_owned();
    let tier = origin.and_then(|s| s.tier).or(slot.tier).or(cfg.tier);
    let cwd = origin
        .and_then(|s| s.cwd.as_ref())
        .or(slot.cwd.as_ref())
        .map_or_else(|| cfg.cwd.to_path_buf(), Clone::clone);
    Assign {
        formation: cfg.formation.to_owned(),
        seat: seat.to_owned(),
        worker: format!("{seat}-{tag}"),
        role: None,
        template,
        tier,
        pin: None,
        entry: "resident".to_owned(),
        confirmed: None,
        session: None,
        cwd: Some(cwd),
        distinct: false,
    }
}

fn freeze(
    store: &mut Store,
    cfg: &Profile<'_>,
    target: (&str, Option<u64>),
    err: &Fault,
) -> Outcome<()> {
    let (seat, obligation) = target;
    let slot = store.slot(cfg.formation, seat)?.clone();
    let binding = if let Some(id) = slot.current {
        store.stale(cfg.formation, seat, id)?.id
    } else {
        let req = assignment(store, cfg, seat, &slot);
        store.unstarted(req, slot.role)?
    };
    store.observe(Observation {
        id: 0,
        formation: cfg.formation.to_owned(),
        seat: seat.to_owned(),
        binding,
        obligation,
        delivery: Delivery::Failed,
        detail: err.to_string(),
    })?;
    Ok(())
}

impl Store {
    fn current(&self, formation: &str, seat: &str) -> Option<&Binding> {
        let slot = self.ledger.formations.get(formation)?.seats.get(seat)?;
        slot.history
            .iter()
            .find(|b| Some(b.id) == slot.current && b.lifecycle == Lifecycle::Active)
    }

    fn unstarted(&mut self, req: Assign, role: String) -> Outcome<u64> {
        let id = self.allocate();
        let tier = req.tier.unwrap_or_default();
        let tpl = self.ledger.templates.get(&req.template);
        let cand = tpl.and_then(|t| t.pool(tier).first());
        let snapshot = Snapshot {
            template: req.template,
            tier,
            vendor: cand.map_or(Vendor::Agy, |c| c.vendor),
            model: cand.map_or_else(String::new, |c| c.model.clone()),
            effort: cand.and_then(|c| c.effort.clone()),
            entry: "unstarted".to_owned(),
            confirmed: None,
            cwd: req.cwd,
            policy: tpl.map_or_else(Default::default, |t| t.policy),
            charter: tpl.and_then(|t| t.charter(tier)),
        };
        let slot = self.slot(&req.formation, &req.seat)?;
        slot.current = Some(id);
        slot.history.push(Binding {
            id,
            worker: req.worker,
            role,
            session: None,
            lifecycle: Lifecycle::Stale,
            activity: Activity::Unknown,
            inflight: BTreeSet::new(),
            snapshot,
        });
        Ok(id)
    }
}

fn verifysource<'a>(store: &'a Store, cfg: &Profile<'_>, seat: &str) -> Option<&'a Seat> {
    let ob = store.ledger.obligations.values().find(|o| {
        if o.formation != cfg.formation || o.seat != seat {
            return false;
        }
        o.duty == Duty::Verify && o.state == State::Pending
    })?;
    let against = store.ledger.obligations.get(&ob.against?)?;
    store
        .ledger
        .formations
        .get(cfg.formation)?
        .seats
        .get(&against.seat)
}
