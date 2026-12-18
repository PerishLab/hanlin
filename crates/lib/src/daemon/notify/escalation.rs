use super::Runner;
use crate::adaptor::caller::deliver;
use crate::error::Outcome;
use crate::model::{Callback, Caller, Escalation, Post, Status, View};
use crate::store::Store;
use std::collections::BTreeSet;
use std::path::Path;

pub(super) fn tracked(view: &View) -> impl Iterator<Item = &Escalation> {
    view.escalations
        .iter()
        .filter(|e| e.current && e.initial.is_some())
}

impl Store {
    pub(super) fn notices(&self, view: &mut View) -> bool {
        let watched: BTreeSet<_> = tracked(view).map(|e| e.obligation).collect();
        if watched.is_empty() {
            return true;
        }
        if !tracked(view).any(|e| e.initial == Some(Callback::Pending)) {
            view.blocked.retain(|ob| !watched.contains(&ob.id));
            self.faults(view);
            return !view.blocked.is_empty() || !view.unknowns.is_empty();
        }
        view.escalations
            .retain(|e| e.current && e.initial == Some(Callback::Pending));
        let eligible: BTreeSet<_> = view.escalations.iter().map(|e| e.obligation).collect();
        view.blocked.retain(|ob| eligible.contains(&ob.id));
        view.unknowns
            .retain(|u| u.obligation.is_some_and(|id| eligible.contains(&id)));
        view.reviews.clear();
        view.awaiting.clear();
        !view.blocked.is_empty()
    }

    fn faults(&self, view: &mut View) {
        let mut affected = BTreeSet::new();
        view.unknowns.retain(|u| {
            let Some(event) = view
                .escalations
                .iter()
                .find(|e| e.current && e.initial.is_some() && Some(e.obligation) == u.obligation)
            else {
                return true;
            };
            let Some(block) = event.block else {
                return false;
            };
            let fresh = self
                .ledger
                .watches
                .get(&block)
                .is_some_and(|w| u.id > block.max(w.observed));
            if !event.available || !fresh {
                return false;
            }
            affected.insert(block);
            true
        });
        view.escalations
            .retain(|e| e.block.is_some_and(|id| affected.contains(&id)));
    }
}

pub(super) fn command(home: &Path, obligation: u64, block: u64) -> String {
    let path = home.display().to_string();
    #[cfg(windows)]
    let path = path.replace('\'', "''");
    #[cfg(not(windows))]
    let path = path.replace('\'', "'\\''");
    format!(
        "Acknowledge without resuming: `hanlin --home '{path}' obligation acknowledge --obligation {obligation} --block {block}`."
    )
}

impl Runner {
    pub(in crate::daemon) fn alert(&self, block: u64) -> Outcome<()> {
        let formation = &self.cfg.formation;
        let target = Store::query(&self.cfg.home, |s| Ok(s.alert(formation, block)))?;
        let (callback, detail) = match target {
            None => (Callback::Cancelled, None),
            Some((caller, post, obligation)) => {
                let title = format!("Hanlin · {formation}");
                let body = format!(
                    "Formation `{formation}` post {} from `hanlin`: {} {}",
                    post.reference,
                    post.body,
                    command(&self.cfg.home, obligation, block)
                );
                match deliver(&caller, &title, &body) {
                    Ok(()) => (Callback::Delivered, None),
                    Err(err) => (Callback::Unknown, Some(err.to_string())),
                }
            }
        };
        Store::mutate(&self.cfg.home, |s| {
            if let Some(reminder) = s
                .ledger
                .watches
                .get_mut(&block)
                .and_then(|w| w.reminder.as_mut())
            {
                reminder.callback = callback;
                reminder.detail = detail;
            }
            Ok(())
        })
    }
}

impl Store {
    pub(super) fn attention(&mut self, view: &View, caller: &Caller, status: Callback) {
        for event in tracked(view) {
            let Some(watch) = event.block.and_then(|id| self.ledger.watches.get_mut(&id)) else {
                continue;
            };
            if !watch.matches(caller) {
                continue;
            }
            if event.initial == Some(Callback::Pending) {
                watch.initial = status;
            }
            for item in &view.unknowns {
                if item.obligation == Some(event.obligation) {
                    watch.observed = watch.observed.max(item.id);
                }
            }
        }
    }

    fn alert(&self, formation: &str, block: u64) -> Option<(Caller, Post, u64)> {
        let form = self.ledger.formations.get(formation)?;
        let watch = self.ledger.watches.get(&block)?;
        let ob = self.ledger.obligations.get(&watch.obligation)?;
        if form.status != Status::Open || ob.formation != formation {
            return None;
        }
        if !ob.paused(block) || watch.acknowledged.is_some() || watch.unavailable(form).is_some() {
            return None;
        }
        let sequence = watch.reminder.as_ref()?.post;
        let post = self
            .ledger
            .posts
            .iter()
            .rev()
            .find(|p| p.formation == formation && p.sequence == sequence)?;
        Some((form.caller.clone()?, post.clone(), ob.id))
    }
}
