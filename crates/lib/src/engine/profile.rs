use super::{Profile, reviewer};
use crate::model::{Duty, Obligation, Route, Seat, State, Tier};
use crate::store::Store;
use std::path::PathBuf;

pub(crate) fn required(
    store: &Store,
    cfg: &Profile<'_>,
    seat: &str,
    slot: &Seat,
) -> (String, Tier, PathBuf) {
    let target = target(store, cfg.formation, seat);
    let src = target.and_then(|ob| store.ledger.formations[cfg.formation].seats.get(&ob.seat));
    let snap = src
        .zip(target.and_then(|ob| ob.author))
        .and_then(|(src, id)| {
            src.history
                .iter()
                .find(|binding| binding.id == id)
                .map(|binding| &binding.snapshot)
        });
    let plan = target.and_then(|ob| match &ob.verification {
        Some(Route::Automatic {
            seat: paired,
            profile,
        }) if paired == seat => Some(profile),
        _ => None,
    });
    let template = plan
        .and_then(|profile| profile.template.clone())
        .or_else(|| snap.map(|s| s.template.clone()))
        .or_else(|| src.and_then(|s| s.template.clone()))
        .or_else(|| slot.template.clone())
        .unwrap_or_else(|| cfg.template.to_owned());
    let tier = plan
        .map_or(slot.review, |profile| profile.tier)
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

pub(super) fn target<'a>(store: &'a Store, formation: &str, seat: &str) -> Option<&'a Obligation> {
    let pending = store
        .ledger
        .obligations
        .values()
        .find(|o| awaiting(o, formation, seat));
    if let Some(ob) = pending {
        return store.ledger.obligations.get(&ob.against?);
    }
    let form = store.ledger.formations.get(formation)?;
    store.ledger.obligations.values().find(|o| {
        sourced(o, formation)
            && reviewer(form, o) == Some(seat)
            && !store
                .ledger
                .obligations
                .values()
                .any(|child| child.against == Some(o.id))
    })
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
