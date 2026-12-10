use crate::engine::{Profile, paired};
use crate::model::{Duty, Obligation, Seat, Snapshot, State, Tier};
use crate::store::Store;
use std::path::PathBuf;

pub(super) fn required(
    store: &Store,
    cfg: &Profile<'_>,
    seat: &str,
    slot: &Seat,
) -> (String, Tier, PathBuf) {
    let (src, snap) = match author(store, cfg.formation, seat) {
        Some((src, snap)) => (Some(src), snap),
        None => (None, None),
    };
    let template = snap
        .map(|s| s.template.clone())
        .or_else(|| src.and_then(|s| s.template.clone()))
        .or_else(|| slot.template.clone())
        .unwrap_or_else(|| cfg.template.to_owned());
    let tier = slot
        .review
        .or_else(|| snap.map(|s| s.tier))
        .or_else(|| src.and_then(|s| s.tier))
        .or(slot.tier)
        .or(cfg.tier)
        .unwrap_or_default();
    let cwd = slot
        .cwd
        .clone()
        .or_else(|| snap.and_then(|s| s.cwd.clone()))
        .or_else(|| src.and_then(|s| s.cwd.clone()))
        .unwrap_or_else(|| cfg.cwd.to_path_buf());
    (template, tier, cwd)
}

fn author<'a>(
    store: &'a Store,
    formation: &str,
    seat: &str,
) -> Option<(&'a Seat, Option<&'a Snapshot>)> {
    let pending = store
        .ledger
        .obligations
        .values()
        .find(|o| awaiting(o, formation, seat));
    let against = if let Some(ob) = pending {
        store.ledger.obligations.get(&ob.against?)?
    } else {
        let form = store.ledger.formations.get(formation)?;
        store
            .ledger
            .obligations
            .values()
            .find(|o| sourced(o, formation) && paired(form, &o.seat) == Some(seat))?
    };
    let src = store
        .ledger
        .formations
        .get(formation)?
        .seats
        .get(&against.seat)?;
    let snap = against
        .author
        .and_then(|id| src.history.iter().find(|b| b.id == id))
        .map(|b| &b.snapshot);
    Some((src, snap))
}

fn sourced(ob: &Obligation, formation: &str) -> bool {
    if ob.formation != formation || ob.state != State::Submitted {
        return false;
    }
    matches!(ob.duty, Duty::Implement | Duty::Repair)
}

fn awaiting(ob: &Obligation, formation: &str, seat: &str) -> bool {
    if ob.formation != formation || ob.seat != seat {
        return false;
    }
    ob.duty == Duty::Verify && matches!(ob.state, State::Pending | State::Blocked)
}
