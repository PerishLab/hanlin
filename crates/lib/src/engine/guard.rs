use super::distinct::{paired, reserved, verifier};
use super::{Pin, reviewer};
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

    pub(crate) fn independence(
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
            Some(id) => self.impartial(formation, id, pair),
            None => self.distinctcheck(formation, None, pair.0),
        }
    }

    pub(crate) fn impartial(&self, formation: &str, target: u64, pair: (u64, &str)) -> Outcome<()> {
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
            self.membership(&vb.snapshot)?;
        }
        let Some(abid) = author else {
            return Ok(());
        };
        if let (Some(av), Some(vv)) = (
            self.lineage(formation, abid),
            self.lineage(formation, binding),
        ) && av == vv
        {
            return Err(Fault::new(
                Class::Policy,
                "verifier lineage matches artifact author under distinct policy",
            ));
        }
        Ok(())
    }

    pub(crate) fn membership(&self, snap: &Snapshot) -> Outcome<()> {
        let template = &snap.template;
        let tpl = self.pool(template, snap.tier)?;
        let pool = tpl.pool(snap.tier);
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

    pub(crate) fn contrast(&self, formation: &str, seat: &str, strict: bool) -> Vec<String> {
        let mut avoid = Vec::new();
        for ob in self.ledger.obligations.values() {
            if let Some(target) = pending(ob, formation, seat)
                && let Some(origin) = self.ledger.obligations.get(&target)
                && let Some(bid) = origin.author
                && let Some(key) = self.lineage(formation, bid)
            {
                include(&mut avoid, key);
            }
        }
        let Some(form) = self.ledger.formations.get(formation) else {
            return avoid;
        };
        let isver = reserved(seat) || form.seats.get(seat).is_some_and(verifier);
        if !isver {
            if strict {
                self.roles(form, seat, true, &mut avoid);
            }
            return avoid;
        }
        if form.seats.get(seat).is_some_and(|slot| slot.managed) {
            if let Some(target) = super::profile::target(self, formation, seat) {
                if let Some(key) = target.author.and_then(|bid| self.lineage(formation, bid)) {
                    include(&mut avoid, key);
                }
            } else {
                self.pairs(form, seat, &mut avoid);
            }
        } else if strict || avoid.is_empty() {
            self.authors(formation, seat, &mut avoid);
            self.roles(form, seat, false, &mut avoid);
        }
        avoid
    }

    pub(crate) fn lineage(&self, formation: &str, binding: u64) -> Option<String> {
        let form = self.ledger.formations.get(formation)?;
        form.seats
            .values()
            .flat_map(|s| s.history.iter())
            .find(|b| b.id == binding)
            .map(|b| b.snapshot.lineage())
    }

    pub(super) fn authors(&self, formation: &str, vseat: &str, avoid: &mut Vec<String>) {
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
            if reviewer(form, ob) != Some(vseat)
                || self
                    .ledger
                    .obligations
                    .values()
                    .any(|other| other.against == Some(ob.id))
            {
                continue;
            }
            if let Some(bid) = ob.author
                && let Some(key) = self.lineage(formation, bid)
            {
                include(avoid, key);
            }
        }
    }

    fn pairs(&self, form: &Formation, verifier: &str, avoid: &mut Vec<String>) {
        for ob in self.ledger.obligations.values() {
            let pending = matches!(ob.duty, Duty::Implement | Duty::Repair)
                && matches!(ob.state, State::Pending | State::Blocked);
            if ob.formation == form.id && pending && reviewer(form, ob) == Some(verifier) {
                occupied(form.seats.get(&ob.seat), avoid);
            }
        }
    }

    pub(super) fn roles(
        &self,
        form: &Formation,
        seat: &str,
        veronly: bool,
        avoid: &mut Vec<String>,
    ) {
        if veronly {
            if let Some(vseat) = paired(form, seat) {
                occupied(form.seats.get(vseat), avoid);
            }
            return;
        }
        for (name, slot) in &form.seats {
            if name == seat || verifier(slot) {
                continue;
            }
            if paired(form, name) != Some(seat) {
                continue;
            }
            occupied(Some(slot), avoid);
        }
    }
}

pub(super) fn matches(cand: &Candidate, vendor: Vendor, model: &str, effort: Option<&str>) -> bool {
    if !cand.healthy || cand.vendor != vendor {
        return false;
    }
    cand.model == model && cand.effort.as_deref() == effort
}

pub(super) fn pinned(snap: &Snapshot, pin: &Pin) -> bool {
    if pin.0 != snap.vendor || pin.1 != snap.model {
        return false;
    }
    pin.2 == snap.effort
}

fn include(list: &mut Vec<String>, key: String) {
    if !list.contains(&key) {
        list.push(key);
    }
}

fn occupied(slot: Option<&Seat>, avoid: &mut Vec<String>) {
    let Some(slot) = slot else {
        return;
    };
    if let Some(cur) = slot.current
        && let Some(key) = slot
            .history
            .iter()
            .find(|b| b.id == cur && b.lifecycle == Lifecycle::Active)
            .map(|b| b.snapshot.lineage())
    {
        include(avoid, key);
    }
}

fn pending(ob: &Obligation, formation: &str, seat: &str) -> Option<u64> {
    if ob.formation != formation || ob.seat != seat {
        return None;
    }
    if ob.duty == Duty::Verify && matches!(ob.state, State::Pending | State::Blocked) {
        return ob.against;
    }
    None
}
