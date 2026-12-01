use super::Config;
use crate::engine::distinct::verifier;
use crate::engine::{Assign, Profile, verifierslot};
use crate::error::{Fault, Outcome};
use crate::model::{
    Activity, Binding, Delivery, Duty, Lifecycle, Obligation, Observation, Seat, Snapshot, State,
    Status, Tier, Vendor,
};
use crate::store::Store;
use std::collections::BTreeSet;
use std::path::PathBuf;

pub fn preflight(store: &Store, cfg: &Profile<'_>) -> Outcome<()> {
    let form = store.checkopen(cfg.formation)?;
    if !form.distinct || !form.seats.values().any(verifier) {
        return Ok(());
    }
    let mut preview = store.clone();
    let jobs: Vec<(String, u64)> = store
        .ledger
        .obligations
        .values()
        .filter(|o| o.formation == cfg.formation && o.state == State::Pending)
        .map(|o| (o.seat.clone(), o.id))
        .collect();
    for (seat, _) in jobs {
        let slot = preview.checkopen(cfg.formation)?.seats.get(&seat).cloned();
        if let Some(slot) = slot.filter(|s| !verifier(s) && vacant(s)) {
            let req = assignment(&mut preview, cfg, &seat, &slot);
            preview.bind(req)?;
        }
    }
    let names: Vec<String> = preview
        .checkopen(cfg.formation)?
        .seats
        .iter()
        .filter(|(_, slot)| !verifier(slot))
        .map(|(name, _)| name.clone())
        .collect();
    for seat in names {
        if let Some(binding) = preview.current(cfg.formation, &seat) {
            preview.checkreserve(cfg.formation, &seat, &binding.snapshot)?;
        }
    }
    Ok(())
}

pub fn provision(store: &mut Store, cfg: &Config) -> Outcome<Option<Fault>> {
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
    for vseat in super::step::readyvseats(store, profile.formation) {
        if let Some(err) = store.realign(&profile, &vseat, None)? {
            return Ok(Some(err));
        }
    }
    if let Err((vseat, err)) = super::step::lift(store, profile.formation) {
        freeze(store, &profile, (&vseat, None), &err)?;
        return Ok(Some(err));
    }
    let jobs: Vec<(String, u64)> = store
        .ledger
        .obligations
        .values()
        .filter(|o| o.formation == profile.formation && o.state == State::Pending)
        .map(|o| (o.seat.clone(), o.id))
        .collect();
    for (seat, id) in jobs {
        if let Some(err) = store.realign(&profile, &seat, Some(id))? {
            return Ok(Some(err));
        }
    }
    Ok(None)
}

fn vacant(slot: &Seat) -> bool {
    slot.current.is_none()
}

fn assignment(store: &mut Store, cfg: &Profile<'_>, seat: &str, slot: &Seat) -> Assign {
    let tag = store.allocate();
    let (template, tier, cwd) = needof(store, cfg, seat, slot);
    Assign {
        formation: cfg.formation.to_owned(),
        seat: seat.to_owned(),
        worker: format!("{seat}-{tag}"),
        role: None,
        template,
        tier: Some(tier),
        pin: None,
        entry: "resident".to_owned(),
        confirmed: None,
        session: None,
        cwd: Some(cwd),
        distinct: false,
    }
}

fn drifted(slot: &Seat, want: &(String, Tier, PathBuf)) -> Option<u64> {
    let binding = slot
        .current
        .and_then(|id| slot.history.iter().find(|b| idlebind(b, id)))?;
    if binding.activity != Activity::Idle {
        return None;
    }
    let same = binding.snapshot.template == want.0
        && binding.snapshot.tier == want.1
        && binding.snapshot.cwd.as_ref() == Some(&want.2);
    if same {
        return None;
    }
    Some(binding.id)
}

fn idlebind(binding: &Binding, id: u64) -> bool {
    if binding.id != id || binding.lifecycle != Lifecycle::Active {
        return false;
    }
    binding.inflight.is_empty()
}

fn needof(store: &Store, cfg: &Profile<'_>, seat: &str, slot: &Seat) -> (String, Tier, PathBuf) {
    let (src, snap) = match authorof(store, cfg.formation, seat) {
        Some((src, snap)) => (Some(src), snap),
        None => (None, None),
    };
    let template = snap
        .map(|s| s.template.clone())
        .or_else(|| src.and_then(|s| s.template.clone()))
        .or_else(|| slot.template.clone())
        .unwrap_or_else(|| cfg.template.to_owned());
    let tier = snap
        .map(|s| s.tier)
        .or_else(|| src.and_then(|s| s.tier))
        .or(slot.tier)
        .or(cfg.tier)
        .unwrap_or_default();
    let cwd = snap
        .and_then(|s| s.cwd.clone())
        .or_else(|| src.and_then(|s| s.cwd.clone()))
        .or_else(|| slot.cwd.clone())
        .unwrap_or_else(|| cfg.cwd.to_path_buf());
    (template, tier, cwd)
}

fn authorof<'a>(
    store: &'a Store,
    formation: &str,
    seat: &str,
) -> Option<(&'a Seat, Option<&'a Snapshot>)> {
    let pending = store
        .ledger
        .obligations
        .values()
        .find(|o| pendingverify(o, formation, seat));
    let against = if let Some(ob) = pending {
        store.ledger.obligations.get(&ob.against?)?
    } else {
        let form = store.ledger.formations.get(formation)?;
        store
            .ledger
            .obligations
            .values()
            .find(|o| sourced(o, formation) && verifierslot(form, &o.seat) == Some(seat))?
    };
    let src = store
        .ledger
        .formations
        .get(formation)?
        .seats
        .get(&against.seat)?;
    let snap = against
        .author
        .and_then(|id| src.history.iter().find(|b| b.id == id))
        .map(|b| &b.snapshot);
    Some((src, snap))
}

fn sourced(ob: &Obligation, formation: &str) -> bool {
    if ob.formation != formation || ob.state != State::Submitted {
        return false;
    }
    matches!(ob.duty, Duty::Implement | Duty::Repair)
}

fn pendingverify(ob: &Obligation, formation: &str, seat: &str) -> bool {
    if ob.formation != formation || ob.seat != seat {
        return false;
    }
    ob.duty == Duty::Verify && ob.state == State::Pending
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
    fn realign(
        &mut self,
        cfg: &Profile<'_>,
        seat: &str,
        id: Option<u64>,
    ) -> Outcome<Option<Fault>> {
        let slot = self.checkopen(cfg.formation)?.seats.get(seat).cloned();
        if let Some(slot) = slot.filter(verifier) {
            let want = needof(self, cfg, seat, &slot);
            if let Some(bid) = drifted(&slot, &want) {
                self.release(cfg.formation, seat, bid)?;
            }
        }
        let slot = self.checkopen(cfg.formation)?.seats.get(seat).cloned();
        if let Some(slot) = slot.filter(vacant) {
            let req = assignment(self, cfg, seat, &slot);
            if let Err(err) = self.bind(req) {
                freeze(self, cfg, (seat, id), &err)?;
                return Ok(Some(err));
            }
        }
        Ok(None)
    }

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
