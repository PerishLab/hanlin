use super::{Assign, Link, missing};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Activity, Binding, Lifecycle, Seat, Snapshot, Vendor};
use crate::store::Store;
use crate::template::pick;
use std::collections::BTreeSet;

impl Store {
    pub fn bind(&mut self, req: Assign) -> Outcome<Binding> {
        let form = self.checkopen(&req.formation)?;
        let slot = form
            .seats
            .get(&req.seat)
            .ok_or_else(|| missing("seat", &req.seat))?;
        let strict = req.distinct || form.distinct;
        let avoid = self.contrast(&req.formation, &req.seat, strict);
        if let Some(cur) = slot.current
            && let Some(existing) = slot.history.iter().find(|b| b.id == cur)
        {
            if !same(existing, &req) {
                return Err(Fault::new(Class::Conflict, "seat already occupied"));
            }
            self.guard(&req.formation, &req.seat, &req.worker)?;
            self.validmember(
                &existing.snapshot.template,
                &existing.snapshot,
                req.pin.as_ref(),
            )?;
            if existing.snapshot.template != req.template {
                return Err(Fault::new(
                    Class::Conflict,
                    format!(
                        "existing binding uses template {}",
                        existing.snapshot.template
                    ),
                ));
            }
            self.validmember(&req.template, &existing.snapshot, req.pin.as_ref())?;
            if strict && avoid.contains(&existing.snapshot.vendor) {
                return Err(Fault::new(
                    Class::Policy,
                    format!(
                        "no distinct-vendor healthy candidate in template: {}",
                        req.template
                    ),
                ));
            }
            let out = existing.clone();
            self.setdistinct(&req.formation, req.distinct)?;
            return Ok(out);
        }
        self.guard(&req.formation, &req.seat, &req.worker)?;
        let snapshot = self.select(&req, &avoid, strict)?;
        let id = self.allocate();
        self.setdistinct(&req.formation, req.distinct)?;
        let slot = self.slot(&req.formation, &req.seat)?;
        let role = req.role.unwrap_or_else(|| slot.role.clone());
        let binding = Binding {
            id,
            worker: req.worker,
            role,
            session: req.session,
            lifecycle: Lifecycle::Active,
            activity: Activity::Idle,
            inflight: BTreeSet::new(),
            snapshot,
        };
        slot.current = Some(id);
        slot.history.push(binding.clone());
        Ok(binding)
    }

    pub fn link(&mut self, info: Link) -> Outcome<Binding> {
        let slot = self.holder(&info.formation, &info.seat, info.binding)?;
        let item = entry(slot, info.binding)?;
        item.session = Some(info.session);
        if info.confirmed.is_some() {
            item.snapshot.confirmed = info.confirmed;
        }
        Ok(item.clone())
    }

    pub fn flight(&mut self, formation: &str, seat: &str, pair: (u64, u64)) -> Outcome<()> {
        let slot = self.holder(formation, seat, pair.0)?;
        let worker = entry(slot, pair.0)?.worker.clone();
        self.reviewguard(formation, pair.1, (pair.0, &worker))?;
        let slot = self.holder(formation, seat, pair.0)?;
        entry(slot, pair.0)?.inflight.insert(pair.1);
        Ok(())
    }

    pub fn release(&mut self, formation: &str, seat: &str, binding: u64) -> Outcome<Binding> {
        let slot = self.holder(formation, seat, binding)?;
        slot.current = None;
        let item = entry(slot, binding)?;
        item.lifecycle = Lifecycle::Released;
        item.activity = Activity::Idle;
        item.inflight.clear();
        Ok(item.clone())
    }

    pub fn stale(&mut self, formation: &str, seat: &str, binding: u64) -> Outcome<Binding> {
        let slot = self.holder(formation, seat, binding)?;
        let item = entry(slot, binding)?;
        item.lifecycle = Lifecycle::Stale;
        item.activity = Activity::Unknown;
        Ok(item.clone())
    }

    pub fn revoke(&mut self, formation: &str, seat: &str) -> Outcome<Option<Binding>> {
        let slot = self.slot(formation, seat)?;
        let Some(cur) = slot.current.take() else {
            return Ok(None);
        };
        let item = entry(slot, cur)?;
        item.lifecycle = Lifecycle::Revoked;
        item.activity = Activity::Unknown;
        item.inflight.clear();
        Ok(Some(item.clone()))
    }

    fn holder(&mut self, formation: &str, seat: &str, binding: u64) -> Outcome<&mut Seat> {
        let slot = self.slot(formation, seat)?;
        if slot.current != Some(binding) {
            return Err(Fault::new(Class::Conflict, "binding is not active holder"));
        }
        Ok(slot)
    }

    fn select(&mut self, req: &Assign, avoid: &[Vendor], distinct: bool) -> Outcome<Snapshot> {
        let tpl = self
            .ledger
            .templates
            .get_mut(&req.template)
            .ok_or_else(|| missing("template", &req.template))?;
        let (vendor, model) = match &req.pin {
            Some((v, m)) => {
                let member = tpl
                    .supply
                    .iter()
                    .any(|c| c.healthy && c.vendor == *v && c.model == *m);
                if !member {
                    return Err(Fault::new(
                        Class::Policy,
                        format!("pinned candidate not healthy in template: {}", req.template),
                    ));
                }
                if distinct && avoid.contains(v) {
                    return Err(Fault::new(
                        Class::Policy,
                        format!(
                            "no distinct-vendor healthy candidate in template: {}",
                            req.template
                        ),
                    ));
                }
                (*v, m.clone())
            }
            None => pick(tpl, avoid, distinct)?,
        };
        Ok(Snapshot {
            template: req.template.clone(),
            vendor,
            model,
            entry: req.entry.clone(),
            confirmed: req.confirmed.clone(),
            cwd: req.cwd.clone(),
            policy: tpl.policy,
        })
    }
}

fn entry(slot: &mut Seat, id: u64) -> Outcome<&mut Binding> {
    slot.history
        .iter_mut()
        .find(|b| b.id == id)
        .ok_or_else(|| Fault::new(Class::Missing, "unknown binding"))
}

fn same(existing: &Binding, req: &Assign) -> bool {
    if existing.lifecycle != Lifecycle::Active {
        return false;
    }
    existing.worker == req.worker && existing.session == req.session
}
