use super::prompt::Brief;
use super::{Config, Runner};
use crate::engine::distinct::verifier;
use crate::engine::profile::required;
use crate::engine::{Profile, Request};
use crate::error::{Fault, Outcome};
use crate::model::{
    Activity, Binding, Delivery, Duty, Lifecycle, Obligation, Observation, Seat, Snapshot, State,
    Status, Tier, Vendor,
};
use crate::store::Store;
use crate::template::sanitize;
use std::collections::BTreeSet;
use std::path::PathBuf;

pub fn preflight(store: &Store, cfg: &Profile<'_>) -> Outcome<()> {
    let form = store.opened(cfg.formation)?;
    let strict = form.distinct && form.seats.values().any(verifier);
    if !strict && !form.seats.values().any(|slot| slot.supply().restricted()) {
        return Ok(());
    }
    let mut preview = store.clone();
    for (seat, _) in jobs(store, cfg.formation) {
        let slot = preview.opened(cfg.formation)?.seats.get(&seat);
        if slot.is_some_and(|s| s.supply().restricted() || (strict && !verifier(s))) {
            preview.align(cfg, &seat)?;
        }
    }
    let form = preview.opened(cfg.formation)?;
    for (seat, slot) in &form.seats {
        if let Some(binding) = preview.current(cfg.formation, seat) {
            let snap = &binding.snapshot;
            if seat == cfg.seat && slot.supply().restricted() {
                preview.membership(snap)?;
            }
            if strict && !verifier(slot) {
                preview.reconsider(cfg.formation, seat, snap)?;
            }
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
    for (seat, id) in jobs(store, profile.formation) {
        if let Some(err) = store.realign(&profile, &seat, Some(id))? {
            return Ok(Some(err));
        }
    }
    Ok(None)
}

fn jobs(store: &Store, formation: &str) -> Vec<(String, u64)> {
    store
        .ledger
        .obligations
        .values()
        .filter(|o| o.formation == formation && o.state == State::Pending)
        .map(|o| (o.seat.clone(), o.id))
        .collect()
}

pub(super) fn assignment(store: &mut Store, cfg: &Profile<'_>, seat: &str, slot: &Seat) -> Request {
    let tag = store.allocate();
    let (template, tier, cwd) = required(store, cfg, seat, slot);
    Request {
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

fn drifted(slot: &Seat, want: Option<(String, Tier, PathBuf)>) -> Option<u64> {
    let binding = slot
        .current
        .and_then(|id| slot.history.iter().find(|b| reusable(b, id)))?;
    if binding.activity != Activity::Idle {
        return None;
    }
    let snap = &binding.snapshot;
    let same = slot.supply().accepts(snap)
        && want.is_none_or(|(template, tier, cwd)| {
            snap.template == template && snap.tier == tier && snap.cwd.as_ref() == Some(&cwd)
        });
    if same {
        return None;
    }
    Some(binding.id)
}

fn reusable(binding: &Binding, id: u64) -> bool {
    if binding.id != id || binding.lifecycle != Lifecycle::Active {
        return false;
    }
    binding.outstanding.is_empty()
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
        usage: None,
        elapsed: None,
        at: None,
    })?;
    Ok(())
}

impl Runner {
    pub(super) fn admit(
        &mut self,
        ob: &Obligation,
        binding: &Binding,
        dispatch: bool,
    ) -> Outcome<Option<Brief>> {
        let cwd = self.cfg.cwd.clone();
        let profile = Profile {
            formation: &ob.formation,
            seat: &ob.seat,
            template: &binding.snapshot.template,
            tier: Some(binding.snapshot.tier),
            cwd: &cwd,
        };
        let mut context = None;
        self.update(|store, form| {
            let pair = (binding.id, ob.id);
            if store.dispatchable(form, &ob.seat, pair)
                && !store.screen(&profile, binding, Some(ob))?
            {
                context = Some(if dispatch {
                    let context = store.register(form, &ob.seat, pair)?;
                    store.probe(
                        (form, &ob.seat, binding.id),
                        &binding.snapshot,
                        crate::engine::quota::now(),
                    );
                    context
                } else {
                    Brief::default()
                });
            }
            Ok(())
        })?;
        Ok(context)
    }
}

impl Store {
    pub(super) fn screen(
        &mut self,
        profile: &Profile<'_>,
        binding: &Binding,
        work: Option<&Obligation>,
    ) -> Outcome<bool> {
        let Some(cause) = self.cooldown(
            &binding.snapshot,
            crate::engine::quota::now(),
            Some(binding.id),
        ) else {
            return Ok(false);
        };
        if binding.survey {
            return Err(crate::engine::quota::blocked(&cause));
        }
        if work.is_some_and(|ob| {
            matches!(ob.duty, Duty::Implement | Duty::Repair)
                && self.ledger.observations.iter().any(|prior| {
                    prior.obligation == Some(ob.id)
                        && matches!(
                            prior.delivery,
                            Delivery::Queued | Delivery::Started | Delivery::Completed
                        )
                })
        }) {
            return Err(crate::engine::quota::blocked(&format!(
                "{cause}; reconcile the author's previously dispatched work before rebinding"
            )));
        }
        let slot = self.slot(profile.formation, profile.seat)?.clone();
        let mut req = assignment(self, profile, profile.seat, &slot);
        req.template.clone_from(&binding.snapshot.template);
        req.tier = Some(binding.snapshot.tier);
        req.cwd.clone_from(&binding.snapshot.cwd);
        self.substitute(req, binding, cause)?;
        Ok(true)
    }

    fn realign(
        &mut self,
        cfg: &Profile<'_>,
        seat: &str,
        id: Option<u64>,
    ) -> Outcome<Option<Fault>> {
        if let Err(err) = self.align(cfg, seat) {
            freeze(self, cfg, (seat, id), &err)?;
            return Ok(Some(err));
        }
        Ok(None)
    }

    fn align(&mut self, cfg: &Profile<'_>, seat: &str) -> Outcome<()> {
        let Some(mut slot) = self.opened(cfg.formation)?.seats.get(seat).cloned() else {
            return Ok(());
        };
        if slot.role == "scout" {
            return Ok(());
        }
        let want = verifier(&slot).then(|| required(self, cfg, seat, &slot));
        if let Some(binding) = drifted(&slot, want) {
            self.release(cfg.formation, seat, binding)?;
            slot.current = None;
        }
        if slot.current.is_none() {
            let req = assignment(self, cfg, seat, &slot);
            self.bind(req)?;
        }
        Ok(())
    }

    fn current(&self, formation: &str, seat: &str) -> Option<&Binding> {
        let slot = self.ledger.formations.get(formation)?.seats.get(seat)?;
        slot.history
            .iter()
            .find(|b| Some(b.id) == slot.current && b.lifecycle == Lifecycle::Active)
    }

    fn unstarted(&mut self, req: Request, role: String) -> Outcome<u64> {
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
            env: tpl.map_or_else(Default::default, |t| sanitize(&t.env)),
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
            outstanding: BTreeSet::new(),
            flights: Default::default(),
            snapshot,
            constraint: None,
            depth: 1,
            sponsor: None,
            survey: false,
        });
        Ok(id)
    }
}
