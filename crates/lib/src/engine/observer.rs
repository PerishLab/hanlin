use super::Request;
use crate::error::{Class, Fault, Outcome};
use crate::model::{Binding, Lifecycle, OBSERVER, Seat};
use crate::store::Store;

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
    Fault::new(
        Class::Policy,
        "seat observer is reserved for read-only reminders",
    )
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
        if let Some(slot) = form.seats.get(OBSERVER) {
            if slot.role != OBSERVER {
                return Err(reservation());
            }
            let previous = slot.current.filter(|id| Some(*id) != form.observer.flight);
            if let Some(binding) = slot
                .history
                .iter()
                .find(|b| Some(b.id) == previous && b.lifecycle == Lifecycle::Active)
                && self.membership(&binding.snapshot).is_ok()
            {
                return Ok(binding.clone());
            }
            self.revoke(&req.formation, OBSERVER)?;
        }
        self.insert(&req.formation, OBSERVER, OBSERVER)?;
        self.enroll(req, None)
    }
}
