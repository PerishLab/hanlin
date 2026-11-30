use super::{Assign, missing};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Lifecycle, Seat, Snapshot, Vendor};
use crate::store::Store;
use crate::template::exhausted;

pub(crate) fn verifier(slot: &Seat) -> bool {
    slot.name == "verifier" || slot.role == "verifier"
}

impl Store {
    pub(super) fn reserve(&self, req: &Assign, snap: &Snapshot) -> Outcome<()> {
        let form = self.checkopen(&req.formation)?;
        let Some(slot) = form.seats.get(&req.seat) else {
            return Err(missing("seat", &req.seat));
        };
        if verifier(slot) || !(req.distinct || form.distinct) {
            return Ok(());
        }
        self.checkreserve(&req.formation, &req.seat, snap)
    }

    pub(crate) fn checkreserve(&self, formation: &str, seat: &str, snap: &Snapshot) -> Outcome<()> {
        let form = self.checkopen(formation)?;
        let Some(slot) = form.seats.get("verifier") else {
            return Ok(());
        };
        let tpl = self
            .ledger
            .templates
            .get(&snap.template)
            .ok_or_else(|| missing("template", &snap.template))?;
        let mut avoid = vec![snap.vendor];
        self.collectauthors(formation, &mut avoid);
        self.collectseats(form, seat, false, &mut avoid);
        let tier = slot.tier.unwrap_or(snap.tier);
        if !tpl
            .pool(tier)
            .iter()
            .any(|c| c.healthy && !avoid.contains(&c.vendor))
        {
            return Err(exhausted(&tpl.name));
        }
        let current = slot
            .current
            .and_then(|id| slot.history.iter().find(|b| b.id == id));
        if let Some(binding) = current.filter(|b| b.lifecycle == Lifecycle::Active) {
            self.checkverifier(formation, &binding.snapshot, &avoid)?;
        }
        Ok(())
    }

    fn checkverifier(&self, formation: &str, snap: &Snapshot, avoid: &[Vendor]) -> Outcome<()> {
        self.validmember(&snap.template, snap, None)?;
        let blocked = self.contrast(formation, "verifier", true);
        if avoid.contains(&snap.vendor) || blocked.contains(&snap.vendor) {
            return Err(Fault::new(
                Class::Policy,
                "existing verifier vendor matches author under distinct policy",
            ));
        }
        Ok(())
    }
}
