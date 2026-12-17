use super::supply::Offer;
use super::{Link, Profile, Request, Supply, missing};
use crate::error::{Class, Fault, Outcome};
use crate::model::{
    Activity, Binding, Constraint, Disposition, Lifecycle, Method, Provenance, Seat, Tier, Vendor,
};
use crate::store::Store;
use crate::template::{advance, exhausted};
use std::collections::{BTreeMap, BTreeSet};

impl Store {
    pub fn bind(&mut self, req: Request) -> Outcome<Binding> {
        self.enroll(req, None)
    }

    pub fn enlist(&mut self, req: Request, vendor: Option<Vendor>) -> Outcome<Binding> {
        let Some(cwd) = req.cwd.clone() else {
            return self.enroll(req, vendor);
        };
        let (formation, seat) = (req.formation.clone(), req.seat.clone());
        let binding = self.enroll(req, vendor)?;
        self.slot(&formation, &seat)?.cwd = Some(cwd);
        Ok(binding)
    }

    pub(crate) fn reroute(
        &mut self,
        req: Request,
        failed: &Binding,
        limited: bool,
    ) -> Outcome<Binding> {
        self.holder(&req.formation, &req.seat, failed.id)?;
        let form = self.opened(&req.formation)?;
        let slot = &form.seats[&req.seat];
        let tier = req.tier.or(slot.tier).unwrap_or_default();
        let avoid = self.contrast(&req.formation, &req.seat, form.distinct);
        self.guard(&req.formation, &req.seat, &req.worker)?;
        let (mut offer, widened) =
            self.pick(&req, (slot, failed), &avoid, (tier, form.distinct, limited))?;
        self.revoke(&req.formation, &req.seat)?;
        offer.selection.route = Method::Reroute;
        if widened {
            self.slot(&req.formation, &req.seat)?.vendor = None;
        }
        let constraint = (!widened).then(|| failed.constraint.clone()).flatten();
        self.install(req, offer, constraint)
    }

    pub(crate) fn substitute(
        &mut self,
        req: Request,
        binding: &Binding,
        cause: String,
    ) -> Outcome<()> {
        self.holder(&req.formation, &req.seat, binding.id)?;
        let form = self.opened(&req.formation)?;
        let slot = &form.seats[&req.seat];
        let tier = binding.snapshot.tier;
        let strict = form.distinct;
        let avoid = self.contrast(&req.formation, &req.seat, strict);
        self.guard(&req.formation, &req.seat, &req.worker)?;
        let supply = binding
            .constraint
            .as_ref()
            .map_or(slot.supply(), Supply::from);
        let mut offer = self.select(&req, supply, (&avoid, None), (tier, strict))?;
        offer.selection.route = Method::Substitute;
        if binding.constraint.is_some() {
            offer.selection.source = Provenance::Binding;
        }
        if !offer.skipped.contains(&cause) {
            offer.skipped.push(cause);
        }
        self.revoke(&req.formation, &req.seat)?;
        let (formation, seat) = (req.formation.clone(), req.seat.clone());
        let next = self.install(req, offer, binding.constraint.clone())?;
        self.redirect((&formation, &seat, next.id), binding.id, None);
        Ok(())
    }

    pub(super) fn enroll(&mut self, req: Request, vendor: Option<Vendor>) -> Outcome<Binding> {
        let form = self.opened(&req.formation)?;
        let slot = form
            .seats
            .get(&req.seat)
            .ok_or_else(|| missing("seat", &req.seat))?;
        if slot.managed && super::profile::target(self, &req.formation, &req.seat).is_some() {
            let profile = Profile {
                formation: &req.formation,
                seat: &req.seat,
                template: &req.template,
                tier: req.tier,
                cwd: req
                    .cwd
                    .as_deref()
                    .unwrap_or_else(|| std::path::Path::new("")),
            };
            let (template, tier, _) = super::profile::required(self, &profile, &req.seat, slot);
            if template != req.template || req.tier.is_some_and(|want| want != tier) {
                return Err(Fault::new(
                    Class::Conflict,
                    "binding differs from the verifier's required profile",
                ));
            }
        }
        let explicit = Supply::prefer(vendor, req.pin.as_ref());
        let supply = explicit.fallback(slot.supply());
        let strict = req.distinct || form.distinct;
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
        let mut offer = self.select(&req, supply, (&avoid, None), (tier, strict))?;
        let constraint = explicit.constraint();
        if constraint.is_some() {
            offer.selection.source = Provenance::Request;
        }
        if !slot.history.is_empty() {
            offer.selection.route = Method::Rebind;
        }
        self.setdistinct(&req.formation, req.distinct)?;
        self.install(req, offer, constraint)
    }

    pub(super) fn install(
        &mut self,
        req: Request,
        offer: Offer,
        constraint: Option<Constraint>,
    ) -> Outcome<Binding> {
        let Offer {
            snapshot,
            next,
            skipped,
            mut selection,
            at,
        } = offer;
        let tier = snapshot.tier;
        if let Some(next) = next
            && let Some(tpl) = self.ledger.templates.get_mut(&req.template)
        {
            advance(tpl, tier, next);
        }
        let id = self.allocate();
        let slot = self.slot(&req.formation, &req.seat)?;
        let role = req.role.unwrap_or_else(|| slot.role.clone());
        selection.previous = slot.history.last().map(|prior| prior.id);
        let binding = Binding {
            id,
            worker: req.worker,
            role,
            session: req.session,
            lifecycle: Lifecycle::Active,
            activity: Activity::Idle,
            outstanding: BTreeSet::new(),
            flights: BTreeMap::new(),
            snapshot,
            constraint,
            selection: Some(selection),
            depth: 1,
            sponsor: None,
            survey: false,
        };
        slot.tier = Some(tier);
        slot.current = Some(id);
        slot.history.push(binding.clone());
        let target = (&*req.formation, &*req.seat, id);
        if !skipped.is_empty() {
            for cause in skipped {
                self.audit(target, at, Disposition::Skipped, cause);
            }
            self.audit(
                target,
                at,
                Disposition::Selected,
                format!(
                    "{}:{} in template {} tier {}",
                    binding.snapshot.vendor.tag(),
                    binding.snapshot.model,
                    req.template,
                    tier.tag()
                ),
            );
        }
        if let Some(detail) = self.claim(target, &binding.snapshot, at) {
            self.audit(target, at, Disposition::Reserved, detail);
        }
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
        let slot = self.holder(formation, seat, pair.0)?;
        let item = entry(slot, pair.0)?;
        let worker = item.worker.clone();
        let snap = item.snapshot.clone();
        self.membership(&snap)?;
        self.independence(formation, pair.1, (pair.0, &worker))?;
        let fence = self.ledger.counter;
        let slot = self.holder(formation, seat, pair.0)?;
        let item = entry(slot, pair.0)?;
        item.outstanding.insert(pair.1);
        item.flights.insert(pair.1, fence);
        Ok(())
    }

    pub fn release(&mut self, formation: &str, seat: &str, binding: u64) -> Outcome<Binding> {
        let out = {
            let slot = self.holder(formation, seat, binding)?;
            slot.current = None;
            let item = entry(slot, binding)?;
            item.lifecycle = Lifecycle::Released;
            item.activity = Activity::Idle;
            item.clone()
        };
        self.gather(formation, out.id)?;
        Ok(out)
    }

    pub fn stale(&mut self, formation: &str, seat: &str, binding: u64) -> Outcome<Binding> {
        let out = {
            let slot = self.holder(formation, seat, binding)?;
            let item = entry(slot, binding)?;
            item.lifecycle = Lifecycle::Stale;
            item.activity = Activity::Unknown;
            item.clone()
        };
        self.gather(formation, out.id)?;
        Ok(out)
    }

    pub fn revoke(&mut self, formation: &str, seat: &str) -> Outcome<Option<Binding>> {
        let out = {
            let slot = self.slot(formation, seat)?;
            let Some(cur) = slot.current.take() else {
                return Ok(None);
            };
            let item = entry(slot, cur)?;
            item.lifecycle = Lifecycle::Revoked;
            item.activity = Activity::Unknown;
            Some(item.clone())
        };
        if let Some(item) = &out {
            if item.survey {
                self.cancel(formation, seat);
            }
            self.gather(formation, item.id)?;
        }
        Ok(out)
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
