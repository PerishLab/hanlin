use super::{Link, Request, Supply, missing};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Activity, Binding, Lifecycle, Seat, Snapshot, Tier, Vendor};
use crate::store::Store;
use crate::template::{advance, exhausted};
use std::collections::BTreeSet;

impl Store {
    pub fn bind(&mut self, req: Request) -> Outcome<Binding> {
        super::observer::ordinary(&req.seat, req.role.as_deref())?;
        self.enroll(req, None)
    }

    pub fn enlist(&mut self, req: Request, vendor: Option<Vendor>) -> Outcome<Binding> {
        super::observer::ordinary(&req.seat, req.role.as_deref())?;
        let Some(cwd) = req.cwd.clone() else {
            return self.enroll(req, vendor);
        };
        let (formation, seat) = (req.formation.clone(), req.seat.clone());
        let binding = self.enroll(req, vendor)?;
        self.slot(&formation, &seat)?.cwd = Some(cwd);
        Ok(binding)
    }

    pub(crate) fn reroute(&mut self, req: Request, failed: &Binding) -> Outcome<Binding> {
        self.holder(&req.formation, &req.seat, failed.id)?;
        let form = self.opened(&req.formation)?;
        let slot = &form.seats[&req.seat];
        let tier = req.tier.or(slot.tier).unwrap_or_default();
        let avoid = self.contrast(&req.formation, &req.seat, form.distinct);
        self.guard(&req.formation, &req.seat, &req.worker)?;
        let offer = self.select(
            &req,
            slot.supply(),
            (&avoid, Some(&failed.snapshot.lineage())),
            (tier, form.distinct),
        )?;
        self.revoke(&req.formation, &req.seat)?;
        self.install(req, tier, offer)
    }

    pub(super) fn enroll(&mut self, req: Request, vendor: Option<Vendor>) -> Outcome<Binding> {
        let form = self.opened(&req.formation)?;
        let slot = form
            .seats
            .get(&req.seat)
            .ok_or_else(|| missing("seat", &req.seat))?;
        let supply = Supply::prefer(vendor, req.pin.as_ref()).fallback(slot.supply());
        let strict = !super::observer(slot) && (req.distinct || form.distinct);
        let avoid = self.contrast(&req.formation, &req.seat, strict);
        if let Some(cur) = slot.current
            && let Some(existing) = slot.history.iter().find(|b| b.id == cur)
        {
            if !same(existing, &req) {
                return Err(Fault::new(Class::Conflict, "seat already occupied"));
            }
            self.guard(&req.formation, &req.seat, &req.worker)?;
            if req.cwd.is_some() && req.cwd != existing.snapshot.cwd {
                return Err(Fault::new(
                    Class::Conflict,
                    "existing binding uses a different working directory",
                ));
            }
            let curtier = slot.tier.unwrap_or(existing.snapshot.tier);
            if let Some(want) = req.tier
                && want != curtier
            {
                return Err(Fault::new(
                    Class::Conflict,
                    format!("existing binding uses tier {}", curtier.tag()),
                ));
            }
            supply.check(&existing.snapshot)?;
            self.membership(&existing.snapshot)?;
            if existing.snapshot.template != req.template {
                return Err(Fault::new(
                    Class::Conflict,
                    format!(
                        "existing binding uses template {}",
                        existing.snapshot.template
                    ),
                ));
            }
            if strict && avoid.contains(&existing.snapshot.lineage()) {
                return Err(exhausted(&req.template));
            }
            self.reserve(&req, &existing.snapshot)?;
            let out = existing.clone();
            self.setdistinct(&req.formation, req.distinct)?;
            return Ok(out);
        }
        let tier = req.tier.or(slot.tier).unwrap_or(Tier::Standard);
        self.guard(&req.formation, &req.seat, &req.worker)?;
        let offer = self.select(&req, supply, (&avoid, None), (tier, strict))?;
        self.setdistinct(&req.formation, req.distinct)?;
        self.install(req, tier, offer)
    }

    fn install(
        &mut self,
        req: Request,
        tier: Tier,
        offer: (Snapshot, Option<usize>),
    ) -> Outcome<Binding> {
        let (snapshot, next) = offer;
        if req.seat != crate::model::OBSERVER
            && let Some(next) = next
            && let Some(tpl) = self.ledger.templates.get_mut(&req.template)
        {
            advance(tpl, tier, next);
        }
        let id = self.allocate();
        let slot = self.slot(&req.formation, &req.seat)?;
        let role = req.role.unwrap_or_else(|| slot.role.clone());
        let binding = Binding {
            id,
            worker: req.worker,
            role,
            session: req.session,
            lifecycle: Lifecycle::Active,
            activity: Activity::Idle,
            outstanding: BTreeSet::new(),
            snapshot,
        };
        slot.tier = Some(tier);
        slot.current = Some(id);
        slot.history.push(binding.clone());
        Ok(binding)
    }

    pub fn link(&mut self, info: Link) -> Outcome<Binding> {
        let slot = self.holder(&info.formation, &info.seat, info.binding)?;
        let item = entry(slot, info.binding)?;
        item.session = Some(info.session);
        item.snapshot.confirmed = info.confirmed;
        Ok(item.clone())
    }

    pub fn flight(&mut self, formation: &str, seat: &str, pair: (u64, u64)) -> Outcome<()> {
        self.business(formation, seat)?;
        let slot = self.holder(formation, seat, pair.0)?;
        let item = entry(slot, pair.0)?;
        let worker = item.worker.clone();
        let snap = item.snapshot.clone();
        self.membership(&snap)?;
        self.independence(formation, pair.1, (pair.0, &worker))?;
        let slot = self.holder(formation, seat, pair.0)?;
        entry(slot, pair.0)?.outstanding.insert(pair.1);
        Ok(())
    }

    pub fn release(&mut self, formation: &str, seat: &str, binding: u64) -> Outcome<Binding> {
        super::observer::ordinary(seat, None)?;
        let slot = self.holder(formation, seat, binding)?;
        slot.current = None;
        let item = entry(slot, binding)?;
        item.lifecycle = Lifecycle::Released;
        item.activity = Activity::Idle;
        item.outstanding.clear();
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
        item.outstanding.clear();
        Ok(Some(item.clone()))
    }

    fn holder(&mut self, formation: &str, seat: &str, binding: u64) -> Outcome<&mut Seat> {
        let slot = self.slot(formation, seat)?;
        if slot.current != Some(binding) {
            return Err(Fault::new(Class::Conflict, "binding is not active holder"));
        }
        Ok(slot)
    }
}

fn entry(slot: &mut Seat, id: u64) -> Outcome<&mut Binding> {
    slot.history
        .iter_mut()
        .find(|b| b.id == id)
        .ok_or_else(|| Fault::new(Class::Missing, "unknown binding"))
}

fn same(existing: &Binding, req: &Request) -> bool {
    if existing.lifecycle != Lifecycle::Active {
        return false;
    }
    existing.worker == req.worker && existing.session == req.session
}
