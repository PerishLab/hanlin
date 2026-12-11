use super::{Request, missing};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Binding, Formation, Lifecycle, Seat, Snapshot, Tier};
use crate::store::Store;
use crate::template::exhausted;

pub fn verifier(slot: &Seat) -> bool {
    slot.name == "verifier" || slot.role == "verifier"
}

pub fn designation(seat: &str) -> String {
    if seat == "author" {
        "verifier".to_owned()
    } else {
        format!("verifier-{seat}")
    }
}

pub fn reserved(seat: &str) -> bool {
    seat == "verifier" || seat.starts_with("verifier-")
}

pub fn paired<'a>(form: &'a Formation, seat: &str) -> Option<&'a str> {
    if reserved(seat) || seat == crate::model::OBSERVER {
        return None;
    }
    if seat != "author" {
        let key = format!("verifier-{seat}");
        if form.seats.get(&key).is_some_and(verifier) {
            return form
                .seats
                .get_key_value(&key)
                .map(|(name, _)| name.as_str());
        }
    }
    form.seats
        .get("verifier")
        .filter(|slot| verifier(slot))
        .map(|_| "verifier")
}

impl Store {
    pub(super) fn reserve(&self, req: &Request, snap: &Snapshot) -> Outcome<()> {
        let form = self.opened(&req.formation)?;
        let Some(slot) = form.seats.get(&req.seat) else {
            return Err(missing("seat", &req.seat));
        };
        let strict = req.distinct || form.distinct;
        if !strict || verifier(slot) || super::observer(slot) {
            return Ok(());
        }
        self.reconsider(&req.formation, &req.seat, snap)
    }

    pub(crate) fn reconsider(&self, formation: &str, seat: &str, snap: &Snapshot) -> Outcome<()> {
        let form = self.opened(formation)?;
        let Some(vseat) = paired(form, seat).map(str::to_owned) else {
            return Ok(());
        };
        let Some(slot) = form.seats.get(&vseat) else {
            return Ok(());
        };
        let tpl = self
            .ledger
            .templates
            .get(&snap.template)
            .ok_or_else(|| missing("template", &snap.template))?;
        let mut avoid = vec![snap.lineage()];
        self.authors(formation, &vseat, &mut avoid);
        self.roles(form, &vseat, false, &mut avoid);
        let tier = slot.review.unwrap_or(snap.tier);
        if !tpl
            .pool(tier)
            .iter()
            .any(|c| slot.supply().allows(c) && !avoid.contains(&c.lineage()))
        {
            return Err(exhausted(&tpl.name));
        }
        let current = slot
            .current
            .and_then(|id| slot.history.iter().find(|b| b.id == id));
        if let Some(binding) = current.filter(|b| kept(b, snap, tier)) {
            self.compatible((formation, &vseat), &binding.snapshot, &avoid)?;
        }
        Ok(())
    }

    fn compatible(&self, target: (&str, &str), snap: &Snapshot, avoid: &[String]) -> Outcome<()> {
        self.membership(snap)?;
        let blocked = self.contrast(target.0, target.1, true);
        let key = snap.lineage();
        if avoid.contains(&key) || blocked.contains(&key) {
            return Err(Fault::new(
                Class::Policy,
                "existing verifier lineage matches author under distinct policy",
            ));
        }
        Ok(())
    }
}

fn kept(binding: &Binding, want: &Snapshot, tier: Tier) -> bool {
    if binding.lifecycle != Lifecycle::Active {
        return false;
    }
    let cur = &binding.snapshot;
    cur.template == want.template && cur.tier == tier && cur.cwd == want.cwd
}
