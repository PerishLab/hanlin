use super::Order;
use crate::error::{Class, Fault, Outcome};
use crate::model::{
    Activity, Binding, Delivery, Duty, Formation, Ledger, Lifecycle, Obligation, Relief, Seat,
    State,
};

impl Ledger {
    pub(super) fn replay(&self, original: &Obligation, order: &Order) -> Outcome<Option<Relief>> {
        let Some(found) = self
            .reliefs
            .iter()
            .find(|item| item.formation == original.formation && item.key == order.key)
        else {
            if matches!(
                original.state,
                State::Relieved | State::Approved | State::Rejected | State::Canceled
            ) {
                return Err(fault(Class::Conflict, "obligation already settled"));
            }
            return Ok(None);
        };
        if found.obligation == original.id
            && found.substitute == order.substitute
            && found.reason == order.reason
        {
            return Ok(Some(found.clone()));
        }
        Err(fault(Class::Conflict, "relief key already used"))
    }

    pub(super) fn covered(&self, delivery: &Obligation, review: &Obligation) -> Outcome<()> {
        let mut found = false;
        for ob in self.obligations.values() {
            if ob.formation != delivery.formation
                || ob.duty != Duty::Verify
                || ob.against != Some(delivery.id)
            {
                continue;
            }
            found = true;
            if !self.fitted(ob, review)? {
                return Err(fault(Class::Policy, "work scope differs"));
            }
            if ob.state != State::Relieved {
                return Err(fault(Class::Conflict, "required review still open"));
            }
        }
        if !found {
            return Err(fault(Class::Policy, "required review missing"));
        }
        Ok(())
    }

    pub(super) fn parent<'a>(
        &'a self,
        review: &Obligation,
        missing: &str,
    ) -> Outcome<&'a Obligation> {
        let id = review.against.ok_or_else(|| fault(Class::Input, missing))?;
        let ob = self
            .obligations
            .get(&id)
            .ok_or_else(|| fault(Class::Missing, "unknown obligation"))?;
        if ob.formation != review.formation {
            return Err(fault(
                Class::Policy,
                "target obligation belongs to another formation",
            ));
        }
        if !matches!(ob.duty, Duty::Implement | Duty::Repair) {
            return Err(fault(
                Class::Policy,
                "substitute subject is not the tested delivery",
            ));
        }
        Ok(ob)
    }

    pub(super) fn failed(&self, ob: &Obligation) -> bool {
        let Some(form) = self.formations.get(&ob.formation) else {
            return false;
        };
        let Some(binding) = current(form, &ob.seat) else {
            return false;
        };
        self.ended(ob.id, binding.id)
    }

    pub(super) fn unsettled(&self, ob: &Obligation) -> bool {
        let Some(form) = self.formations.get(&ob.formation) else {
            return false;
        };
        let Some(binding) = current(form, &ob.seat) else {
            return self.lingering(ob);
        };
        match self
            .observations
            .iter()
            .rev()
            .find(|item| item.binding == binding.id && item.obligation == Some(ob.id))
        {
            Some(item) => !conclusive(item.delivery),
            None => self
                .observations
                .iter()
                .any(|item| item.obligation == Some(ob.id) && item.binding != binding.id),
        }
    }

    pub(super) fn running(&self, ob: &Obligation) -> bool {
        let Some(form) = self.formations.get(&ob.formation) else {
            return false;
        };
        let Some(binding) = current(form, &ob.seat) else {
            return false;
        };
        if binding.lifecycle != Lifecycle::Active || binding.activity == Activity::Unknown {
            return false;
        }
        let live = binding.activity == Activity::Running || binding.outstanding.contains(&ob.id);
        live && !self.ended(ob.id, binding.id)
    }

    fn ended(&self, obligation: u64, binding: u64) -> bool {
        self.observations
            .iter()
            .rev()
            .find(|item| item.binding == binding && item.obligation == Some(obligation))
            .is_some_and(|item| terminal(item.delivery))
    }

    pub(super) fn scope(&self, left: &Obligation, right: &Obligation) -> Outcome<()> {
        let source = artifact(left)?;
        let other = artifact(right)?;
        self.objects(left, source, right, other)?;
        if self.fitted(left, right)? {
            Ok(())
        } else {
            Err(fault(Class::Policy, "work scope differs"))
        }
    }

    pub(super) fn aligned(&self, review: &Obligation, parent: &Obligation) -> Outcome<()> {
        let source = artifact(parent)?;
        match trimmed(review) {
            None => Ok(()),
            Some(other) => self.objects(parent, source, review, other),
        }
    }

    fn lingering(&self, ob: &Obligation) -> bool {
        self.observations
            .iter()
            .rev()
            .find(|item| item.formation == ob.formation && item.obligation == Some(ob.id))
            .is_some_and(|item| !conclusive(item.delivery))
    }

    fn objects(
        &self,
        left: &Obligation,
        source: &str,
        right: &Obligation,
        other: &str,
    ) -> Outcome<()> {
        if pathish(source) || pathish(other) {
            return Err(fault(Class::Input, "tested object missing"));
        }
        let kept = self
            .stable(&left.formation, source)
            .map_err(|_| fault(Class::Input, "tested object missing"))?;
        let seen = self
            .stable(&right.formation, other)
            .map_err(|_| fault(Class::Input, "tested object missing"))?;
        if kept != seen || plain(source) != plain(other) {
            return Err(fault(Class::Policy, "tested object differs"));
        }
        Ok(())
    }
}

fn trimmed(ob: &Obligation) -> Option<&str> {
    ob.artifact
        .as_deref()
        .map(str::trim)
        .filter(|item| !item.is_empty())
}

fn artifact(ob: &Obligation) -> Outcome<&str> {
    ob.artifact
        .as_deref()
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .ok_or_else(|| fault(Class::Input, "tested object missing"))
}

pub(super) fn plain(text: &str) -> String {
    let mut rest = text;
    let mut out = String::new();
    while let Some((head, tail)) = rest.split_once("[[material:") {
        out.push_str(head);
        let Some((_, after)) = tail.split_once("]]") else {
            out.push_str(tail);
            return out;
        };
        rest = after;
    }
    out.push_str(rest);
    out.trim().to_owned()
}

fn pathish(text: &str) -> bool {
    let bare = plain(text);
    rooted(&bare) || bare.contains('/') || bare.contains('\\')
}

fn rooted(bare: &str) -> bool {
    bare.starts_with('/') || bare.starts_with('.')
}

pub(super) fn holder(form: &Formation, binding: u64) -> Option<(&Seat, &Binding)> {
    form.seats.values().find_map(|seat| {
        seat.history
            .iter()
            .find(|item| item.id == binding)
            .map(|item| (seat, item))
    })
}

pub(super) fn keyed(value: &str) -> Outcome<()> {
    if value.trim().is_empty()
        || value.len() > 128
        || value
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(fault(Class::Input, "relief key required"));
    }
    Ok(())
}

pub(super) fn fault(class: Class, detail: &str) -> Fault {
    Fault::new(class, detail)
}

fn current<'a>(form: &'a Formation, seat: &str) -> Option<&'a Binding> {
    let slot = form.seats.get(seat)?;
    let id = slot.current?;
    slot.history.iter().find(|item| item.id == id)
}

fn terminal(delivery: Delivery) -> bool {
    matches!(
        delivery,
        Delivery::Failed | Delivery::Policy | Delivery::Limited | Delivery::Auth
    )
}

fn conclusive(delivery: Delivery) -> bool {
    terminal(delivery) || delivery == Delivery::Completed
}
