use super::distinct::{reservedseat, verifier, verifierslot};
use super::{Pin, missing};
use crate::error::{Class, Fault, Outcome};
use crate::model::{
    Candidate, Duty, Formation, Lifecycle, Obligation, Seat, Snapshot, State, Vendor,
};
use crate::store::Store;

impl Store {
    pub(super) fn guard(&self, formation: &str, seat: &str, worker: &str) -> Outcome<()> {
        for ob in self.ledger.obligations.values() {
            if let Some(target) = pending(ob, formation, seat)
                && let Some(origin) = self.ledger.obligations.get(&target)
                && origin.worker.as_deref() == Some(worker)
            {
                return Err(Fault::new(
                    Class::Policy,
                    "worker cannot verify own artifact",
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn reviewguard(
        &self,
        formation: &str,
        obligation: u64,
        pair: (u64, &str),
    ) -> Outcome<()> {
        let Some(ob) = self.ledger.obligations.get(&obligation) else {
            return Ok(());
        };
        if ob.duty != Duty::Verify {
            return Ok(());
        }
        match ob.against {
            Some(id) => self.verifyreview(formation, id, pair),
            None => self.distinctcheck(formation, None, pair.0),
        }
    }

    pub(crate) fn verifyreview(
        &self,
        formation: &str,
        target: u64,
        pair: (u64, &str),
    ) -> Outcome<()> {
        let orig = self.origin(formation, target)?;
        if orig.author == Some(pair.0) || orig.worker.as_deref() == Some(pair.1) {
            return Err(Fault::new(
                Class::Policy,
                "verifier matches artifact author",
            ));
        }
        self.distinctcheck(formation, orig.author, pair.0)
    }

    pub(crate) fn distinctcheck(
        &self,
        formation: &str,
        author: Option<u64>,
        binding: u64,
    ) -> Outcome<()> {
        let Some(form) = self.ledger.formations.get(formation) else {
            return Ok(());
        };
        if !form.distinct {
            return Ok(());
        }
        if let Some(vb) = form
            .seats
            .values()
            .flat_map(|s| s.history.iter())
            .find(|b| b.id == binding)
        {
            self.validmember(&vb.snapshot.template, &vb.snapshot, None)?;
        }
        let Some(abid) = author else {
            return Ok(());
        };
        if let (Some(av), Some(vv)) = (
            self.vendor(formation, abid),
            self.vendor(formation, binding),
        ) && av == vv
        {
            return Err(Fault::new(
                Class::Policy,
                "verifier vendor matches artifact author under distinct policy",
            ));
        }
        Ok(())
    }

    pub(crate) fn validmember(
        &self,
        template: &str,
        snap: &Snapshot,
        pin: Option<&Pin>,
    ) -> Outcome<()> {
        let tpl = self
            .ledger
            .templates
            .get(template)
            .ok_or_else(|| missing("template", template))?;
        if let Some(want) = pin
            && !samepin(snap, want)
        {
            return Err(Fault::new(
                Class::Conflict,
                "pinned candidate mismatches existing binding",
            ));
        }
        let pool = tpl.pool(snap.tier);
        if pool.is_empty() {
            return Err(Fault::new(
                Class::Policy,
                format!(
                    "tier {} not configured in template: {template}",
                    snap.tier.tag()
                ),
            ));
        }
        let ok = pool
            .iter()
            .any(|c| matches(c, snap.vendor, &snap.model, snap.effort.as_deref()));
        if !ok {
            return Err(Fault::new(
                Class::Policy,
                format!("existing binding not healthy in template: {template}"),
            ));
        }
        Ok(())
    }

    pub(crate) fn contrast(&self, formation: &str, seat: &str, strict: bool) -> Vec<Vendor> {
        let mut avoid = Vec::new();
        for ob in self.ledger.obligations.values() {
            if let Some(target) = pending(ob, formation, seat)
                && let Some(origin) = self.ledger.obligations.get(&target)
                && let Some(bid) = origin.author
                && let Some(v) = self.vendor(formation, bid)
            {
                pushunique(&mut avoid, v);
            }
        }
        let Some(form) = self.ledger.formations.get(formation) else {
            return avoid;
        };
        let isver = reservedseat(seat) || form.seats.get(seat).is_some_and(verifier);
        if isver {
            if strict || avoid.is_empty() {
                self.collectauthors(formation, seat, &mut avoid);
                self.collectseats(form, seat, false, &mut avoid);
            }
        } else if strict {
            self.collectseats(form, seat, true, &mut avoid);
        }
        avoid
    }

    pub(crate) fn vendor(&self, formation: &str, binding: u64) -> Option<Vendor> {
        let form = self.ledger.formations.get(formation)?;
        form.seats
            .values()
            .flat_map(|s| s.history.iter())
            .find(|b| b.id == binding)
            .map(|b| b.snapshot.vendor)
    }

    pub(super) fn collectauthors(&self, formation: &str, vseat: &str, avoid: &mut Vec<Vendor>) {
        let Some(form) = self.ledger.formations.get(formation) else {
            return;
        };
        for ob in self.ledger.obligations.values() {
            if ob.formation != formation || ob.state != State::Submitted {
                continue;
            }
            if !matches!(ob.duty, Duty::Implement | Duty::Repair) {
                continue;
            }
            if verifierslot(form, &ob.seat) != Some(vseat) {
                continue;
            }
            if let Some(bid) = ob.author
                && let Some(v) = self.vendor(formation, bid)
            {
                pushunique(avoid, v);
            }
        }
    }

    pub(super) fn collectseats(
        &self,
        form: &Formation,
        seat: &str,
        veronly: bool,
        avoid: &mut Vec<Vendor>,
    ) {
        if veronly {
            if let Some(vseat) = verifierslot(form, seat) {
                pushactive(form.seats.get(vseat), avoid);
            }
            return;
        }
        for (name, slot) in &form.seats {
            if name == seat || verifier(slot) {
                continue;
            }
            if verifierslot(form, name) != Some(seat) {
                continue;
            }
            pushactive(Some(slot), avoid);
        }
    }
}

pub(super) fn matches(cand: &Candidate, vendor: Vendor, model: &str, effort: Option<&str>) -> bool {
    if !cand.healthy || cand.vendor != vendor {
        return false;
    }
    cand.model == model && cand.effort.as_deref() == effort
}

fn samepin(snap: &Snapshot, pin: &Pin) -> bool {
    if pin.0 != snap.vendor || pin.1 != snap.model {
        return false;
    }
    pin.2 == snap.effort
}

fn pushunique(list: &mut Vec<Vendor>, vendor: Vendor) {
    if !list.contains(&vendor) {
        list.push(vendor);
    }
}

fn pushactive(slot: Option<&Seat>, avoid: &mut Vec<Vendor>) {
    let Some(slot) = slot else {
        return;
    };
    if let Some(cur) = slot.current
        && let Some(v) = slot
            .history
            .iter()
            .find(|b| b.id == cur && b.lifecycle == Lifecycle::Active)
            .map(|b| b.snapshot.vendor)
    {
        pushunique(avoid, v);
    }
}

fn pending(ob: &Obligation, formation: &str, seat: &str) -> Option<u64> {
    if ob.formation != formation || ob.seat != seat {
        return None;
    }
    if ob.duty == Duty::Verify && ob.state == State::Pending {
        return ob.against;
    }
    None
}
