use super::rates::Card;
use crate::model::{Binding, Formation, Ledger, Obligation, Observation, Snapshot, Tier, Vendor};
use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default)]
pub struct Probe {
    pub formation: Option<String>,
    pub since: Option<u64>,
    pub until: Option<u64>,
    pub vendor: Option<Vendor>,
    pub tier: Option<Tier>,
    pub card: Card,
}

impl Probe {
    pub fn covers(&self, id: &str) -> bool {
        self.formation.as_deref().is_none_or(|want| want == id)
    }

    pub fn timed(&self) -> bool {
        self.since.is_some() || self.until.is_some()
    }

    pub fn window(&self, at: u64) -> bool {
        self.since.is_none_or(|s| at >= s) && self.until.is_none_or(|u| at <= u)
    }

    pub fn narrow(&self) -> bool {
        self.vendor.is_some() || self.tier.is_some()
    }

    pub fn band(&self, snap: &Snapshot) -> bool {
        self.vendor
            .is_none_or(|v| snap.selected().is_some_and(|selected| selected.vendor == v))
            && self.tier.is_none_or(|t| snap.tier == t)
    }

    pub fn accept(&self, ledger: &Ledger, obs: &Observation) -> bool {
        if !self.covers(&obs.formation) {
            return false;
        }
        if self.timed() {
            let Some(at) = stamp(ledger, obs) else {
                return false;
            };
            if !self.window(at) {
                return false;
            }
        }
        if !self.narrow() {
            return true;
        }
        snap(ledger, obs).is_some_and(|item| self.band(item))
    }
}

pub fn stamp(ledger: &Ledger, obs: &Observation) -> Option<u64> {
    if let Some(at) = obs.at {
        return Some(at);
    }
    let oid = obs.obligation?;
    let started = ledger.obligations.get(&oid)?.timing.as_ref()?.started?;
    millis(started)
}

pub fn covers(probe: &Probe, selected: Option<&BTreeSet<String>>, formation: &str) -> bool {
    selected.map_or_else(|| probe.covers(formation), |ids| ids.contains(formation))
}

pub fn obligation<'a>(book: &'a Ledger, obs: &Observation) -> Option<&'a Obligation> {
    let ob = book.obligations.get(&obs.obligation?)?;
    (ob.formation == obs.formation && ob.seat == obs.seat).then_some(ob)
}

impl Observation {
    pub(super) fn direct<'a>(&self, book: &'a Ledger) -> Option<&'a Obligation> {
        obligation(book, self).filter(|ob| ob.id.max(self.binding) < self.id)
    }
}

pub fn millis(at: SystemTime) -> Option<u64> {
    at.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| u64::try_from(d.as_millis()).ok())
}

pub fn snap<'a>(book: &'a Ledger, obs: &Observation) -> Option<&'a Snapshot> {
    bound(book.formations.get(&obs.formation)?, obs).map(|binding| &binding.snapshot)
}

pub fn bound<'a>(form: &'a Formation, obs: &Observation) -> Option<&'a Binding> {
    let seat = form.seats.get(&obs.seat)?;
    seat.history.iter().find(|b| b.id == obs.binding)
}

pub fn live<'a>(book: &'a Ledger, formation: &str, name: &str) -> Option<&'a Snapshot> {
    let slot = book.formations.get(formation)?.seats.get(name)?;
    let id = slot.current.or_else(|| slot.history.last().map(|b| b.id))?;
    slot.history
        .iter()
        .find(|b| b.id == id)
        .map(|b| &b.snapshot)
}

pub fn key(snap: &Snapshot) -> (String, String, String) {
    (
        snap.vendor.tag().to_owned(),
        snap.model.clone(),
        snap.tier.tag().to_owned(),
    )
}
