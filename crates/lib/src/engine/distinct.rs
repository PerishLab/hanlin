use super::{Assign, missing};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Binding, Formation, Lifecycle, Seat, Snapshot, Tier, Vendor};
use crate::store::Store;
use crate::template::exhausted;

pub fn verifier(slot: &Seat) -> bool {
    slot.name == "verifier" || slot.role == "verifier"
}

pub fn verifierseat(seat: &str) -> String {
    if seat == "author" {
        "verifier".to_owned()
    } else {
        format!("verifier-{seat}")
    }
}

pub fn reservedseat(seat: &str) -> bool {
    seat == "verifier" || seat.starts_with("verifier-")
}

pub fn verifierslot<'a>(form: &'a Formation, seat: &str) -> Option<&'a str> {
    if reservedseat(seat) {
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
        let Some(vseat) = verifierslot(form, seat).map(str::to_owned) else {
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
        let mut avoid = vec![snap.vendor];
        self.collectauthors(formation, &vseat, &mut avoid);
        self.collectseats(form, &vseat, false, &mut avoid);
        let tier = slot.review.unwrap_or(snap.tier);
        if !tpl
            .pool(tier)
            .iter()
            .any(|c| slot.supply().allows(c) && !avoid.contains(&c.vendor))
        {
            return Err(exhausted(&tpl.name));
        }
        let current = slot
            .current
            .and_then(|id| slot.history.iter().find(|b| b.id == id));
        if let Some(binding) = current.filter(|b| kept(b, snap, tier)) {
            self.checkverifier((formation, &vseat), &binding.snapshot, &avoid)?;
        }
        Ok(())
    }

    fn checkverifier(
        &self,
        target: (&str, &str),
        snap: &Snapshot,
        avoid: &[Vendor],
    ) -> Outcome<()> {
        self.validmember(snap)?;
        let blocked = self.contrast(target.0, target.1, true);
        if avoid.contains(&snap.vendor) || blocked.contains(&snap.vendor) {
            return Err(Fault::new(
                Class::Policy,
                "existing verifier vendor matches author under distinct policy",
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
