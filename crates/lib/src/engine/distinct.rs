use super::{Request, Supply, missing, quota};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Duty, Formation, Lifecycle, Route, Seat, Snapshot, State};
use crate::store::Store;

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
        if form
            .seats
            .get(&key)
            .is_some_and(|slot| verifier(slot) && !slot.managed)
        {
            return form
                .seats
                .get_key_value(&key)
                .map(|(name, _)| name.as_str());
        }
    }
    form.seats
        .get("verifier")
        .filter(|slot| verifier(slot) && !slot.managed)
        .map(|_| "verifier")
}

impl Store {
    pub(super) fn reserve(&self, req: &Request, snap: &Snapshot) -> Outcome<()> {
        let form = self.opened(&req.formation)?;
        if reserved(&req.seat) || (!req.distinct && !form.distinct) {
            return Ok(());
        }
        let slot = form
            .seats
            .get(&req.seat)
            .ok_or_else(|| missing("seat", &req.seat))?;
        if verifier(slot) || super::observer(slot) {
            return Ok(());
        }
        self.reconsider(&req.formation, &req.seat, snap)
    }

    pub(crate) fn reconsider(&self, formation: &str, seat: &str, snap: &Snapshot) -> Outcome<()> {
        let form = self.opened(formation)?;
        let Some(slot) = form.seats.get(seat) else {
            return Ok(());
        };
        let pending: Vec<_> = self
            .ledger
            .obligations
            .values()
            .filter(|ob| {
                let pending = matches!(ob.duty, Duty::Implement | Duty::Repair)
                    && matches!(ob.state, State::Pending | State::Blocked);
                ob.formation == formation && ob.seat == seat && pending
            })
            .collect();
        if pending.is_empty() {
            if let Some(view) = form.verification(slot) {
                self.reservation(form, &view.route, snap)?;
            }
        } else {
            for ob in pending {
                if let Some(route) = &ob.verification {
                    self.reservation(form, route, snap)?;
                } else if let Some(name) = paired(form, seat) {
                    self.reservation(
                        form,
                        &Route::Automatic {
                            seat: name.to_owned(),
                            profile: crate::model::Settings {
                                template: None,
                                tier: form.seats[name].review,
                            },
                        },
                        snap,
                    )?;
                }
            }
        }
        Ok(())
    }

    fn reservation(&self, form: &Formation, route: &Route, snap: &Snapshot) -> Outcome<()> {
        let Route::Automatic { seat, profile } = route else {
            return Ok(());
        };
        let slot = form.seats.get(seat);
        let template = profile.template.as_deref().unwrap_or(&snap.template);
        let tier = profile.tier.unwrap_or(snap.tier);
        let cwd = slot
            .and_then(|slot| slot.cwd.clone())
            .or_else(|| snap.cwd.clone());
        let mut avoid = if slot.is_some_and(|slot| !slot.managed) {
            self.contrast(&form.id, seat, true)
        } else {
            Vec::new()
        };
        avoid.push(snap.lineage());
        let supply = slot.map_or(Supply::Any, Seat::supply);
        if let Some(binding) = slot.and_then(|slot| {
            slot.history
                .iter()
                .find(|b| Some(b.id) == slot.current && b.lifecycle == Lifecycle::Active)
        }) {
            let cur = &binding.snapshot;
            let profile = cur.template == template && cur.tier == tier && cur.cwd == cwd;
            let matches = profile && supply.accepts(cur);
            let healthy = self.membership(cur).is_ok();
            let distinct = !avoid.contains(&cur.lineage());
            let available = binding.session.is_some()
                || self.cooldown(cur, quota::now(), Some(binding.id)).is_none();
            let eligible = healthy && distinct && available;
            if matches && eligible {
                return Ok(());
            }
            if matches && !distinct && slot.is_some_and(|slot| !slot.managed) {
                return Err(Fault::new(
                    Class::Policy,
                    "existing verifier lineage matches author under distinct policy",
                ));
            }
        }
        let req = Request {
            formation: form.id.clone(),
            seat: seat.clone(),
            worker: String::new(),
            role: None,
            template: template.to_owned(),
            tier: Some(tier),
            pin: None,
            entry: "resident".to_owned(),
            confirmed: None,
            session: None,
            cwd,
            distinct: true,
        };
        self.select(&req, supply, (&avoid, None), (tier, true))?;
        Ok(())
    }
}
