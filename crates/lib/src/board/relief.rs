mod gate;
mod identity;
mod scan;

use crate::error::{Class, Fault, Outcome};
use crate::model::{Duty, Relief, State, epoch};
use crate::store::Store;
use std::time::SystemTime;

pub struct Order {
    pub obligation: u64,
    pub substitute: u64,
    pub reason: String,
    pub key: String,
}

impl Store {
    pub fn relieve(&mut self, order: Order) -> Outcome<Relief> {
        let original = self
            .ledger
            .obligations
            .get(&order.obligation)
            .cloned()
            .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
        self.opened(&original.formation)?;
        self.business(&original.formation, &original.seat)?;
        scan::keyed(&order.key)?;
        if order.reason.trim().is_empty() {
            return Err(Fault::new(Class::Input, "relief reason required"));
        }
        self.collaboration(&original.formation, &order.reason)?;
        if let Some(found) = self.ledger.replay(&original, &order)? {
            return Ok(found);
        }
        if order.substitute == original.id {
            return Err(Fault::new(
                Class::Policy,
                "substitute cannot be the original obligation",
            ));
        }
        let substitute = self
            .ledger
            .obligations
            .get(&order.substitute)
            .cloned()
            .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
        if self.ledger.running(&original) {
            return Err(Fault::new(Class::Conflict, "obligation still in flight"));
        }
        match original.duty {
            Duty::Decide => self.answered(&original, &substitute)?,
            Duty::Verify => self.invalid(&original, &substitute)?,
            Duty::Implement | Duty::Repair => self.delivery(&original, &substitute)?,
        }
        let record = Relief {
            id: self.allocate(),
            formation: original.formation.clone(),
            obligation: original.id,
            substitute: substitute.id,
            other: substitute.formation.clone(),
            reason: order.reason,
            key: order.key,
            at: epoch(SystemTime::now()),
        };
        self.ledger.reliefs.push(record.clone());
        let saved = self
            .ledger
            .obligations
            .get_mut(&original.id)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
        saved.state = State::Relieved;
        saved.relief = Some(record.id);
        self.retire(&original.formation, &original.seat, None, original.id);
        Ok(record)
    }
}
