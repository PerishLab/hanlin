use super::Request;
use crate::error::{Class, Fault, Outcome};
use crate::model::{Binding, Formation, Ledger, OBSERVER, Obligation, Seat, epoch};
use crate::store::Store;
use std::collections::BTreeSet;
use std::time::SystemTime;

pub fn observer(slot: &Seat) -> bool {
    slot.name == OBSERVER || slot.role == OBSERVER
}

pub(super) fn ordinary(name: &str, role: Option<&str>) -> Outcome<()> {
    if name == OBSERVER || role == Some(OBSERVER) {
        return Err(reservation());
    }
    Ok(())
}

pub(crate) fn reservation() -> Fault {
    Fault::new(Class::Policy, "seat observer is reserved for close reviews")
}

impl Store {
    pub fn watch(&mut self, formation: &str, disabled: bool, after: Option<u64>) -> Outcome<()> {
        if after == Some(0) {
            return Err(Fault::new(Class::Input, "observer-after must be positive"));
        }
        let config = &mut self.open(formation)?.observer;
        if disabled {
            config.enabled = false;
        }
        if let Some(seconds) = after {
            config.after = seconds;
        }
        Ok(())
    }

    pub(crate) fn business(&self, formation: &str, seat: &str) -> Outcome<()> {
        let form = self.opened(formation)?;
        if seat == OBSERVER || form.seats.get(seat).is_some_and(observer) {
            return Err(reservation());
        }
        Ok(())
    }

    pub(crate) fn monitor(&mut self, req: Request) -> Outcome<Binding> {
        let form = self.opened(&req.formation)?;
        if !form.observer.enabled {
            return Err(reservation());
        }
        if form.seats.contains_key(OBSERVER) {
            self.revoke(&req.formation, OBSERVER)?;
        }
        self.insert(&req.formation, OBSERVER, OBSERVER)?;
        self.enroll(req, None)
    }

    pub(crate) fn settlements(&mut self, before: &Ledger) {
        let changed: BTreeSet<_> = self
            .ledger
            .obligations
            .values()
            .filter(|ob| {
                before
                    .obligations
                    .get(&ob.id)
                    .is_none_or(|old| old.state != ob.state)
            })
            .filter(|ob| {
                self.ledger
                    .formations
                    .get(&ob.formation)
                    .is_some_and(|form| business(form, ob))
            })
            .map(|ob| ob.formation.clone())
            .collect();
        let now = epoch(SystemTime::now());
        for id in changed {
            let form = &self.ledger.formations[&id];
            let open = self
                .ledger
                .obligations
                .values()
                .any(|ob| business(form, ob) && super::blocks(ob));
            if let Some(form) = self.ledger.formations.get_mut(&id) {
                form.settlement = if open { None } else { now };
            }
        }
    }
}

pub(crate) fn business(form: &Formation, ob: &Obligation) -> bool {
    ob.formation == form.id
        && form
            .seats
            .get(&ob.seat)
            .is_none_or(|slot| !observer(slot) && !slot.history.iter().any(|b| b.survey))
}
