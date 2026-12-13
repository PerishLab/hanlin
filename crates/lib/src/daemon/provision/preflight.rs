use super::jobs;
use crate::engine::{Profile, verifier};
use crate::error::Outcome;
use crate::model::Source;
use crate::store::Store;

pub fn preflight(store: &Store, cfg: &Profile<'_>) -> Outcome<()> {
    let form = store.opened(cfg.formation)?;
    let strict = form.distinct && form.seats.values().any(verifier);
    if !strict && !form.seats.values().any(|slot| slot.supply().restricted()) {
        return Ok(());
    }
    let mut preview = store.clone();
    let jobs = jobs(store, cfg.formation);
    for (seat, _) in &jobs {
        let slot = preview.opened(cfg.formation)?.seats.get(seat);
        if slot.is_some_and(|s| s.supply().restricted() || (strict && !verifier(s))) {
            preview.align(cfg, seat)?;
        }
    }
    let form = preview.opened(cfg.formation)?;
    for (seat, slot) in &form.seats {
        if let Some(binding) = preview.current(cfg.formation, seat) {
            let snap = &binding.snapshot;
            if seat == cfg.seat && slot.supply().restricted() {
                preview.membership(snap)?;
            }
            let scheduled = seat == cfg.seat || jobs.iter().any(|(job, _)| job == seat);
            let legacy = form
                .verification(slot)
                .is_some_and(|view| view.source == Source::Legacy);
            let relevant = scheduled || legacy;
            if strict && relevant && !verifier(slot) {
                preview.reconsider(cfg.formation, seat, snap)?;
            }
        }
    }
    Ok(())
}
