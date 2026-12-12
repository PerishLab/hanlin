use super::Runner;
use crate::engine::observer;
use crate::error::Outcome;
use crate::model::{
    Duty, Formation, Ledger, Lifecycle, OBSERVER, Obligation, Observation, Progress, State, Status,
    Timeout, Watermark,
};
use crate::store::Store;
use serde_json::{Value, json};
use std::collections::BTreeMap;

struct Facts {
    observations: Vec<Value>,
    bindings: Vec<Value>,
    repairs: Vec<Value>,
    blocks: Vec<Value>,
}

impl Facts {
    fn empty(&self) -> bool {
        [
            &self.observations,
            &self.bindings,
            &self.repairs,
            &self.blocks,
        ]
        .into_iter()
        .all(Vec::is_empty)
    }
}

pub(super) struct Delta {
    pub mark: Watermark,
    pub facts: Value,
}

impl Runner {
    pub(in crate::daemon) fn deferred(&self) -> Outcome<bool> {
        Store::query(&self.cfg.home, |s| {
            Ok(s.ledger
                .formations
                .get(&self.cfg.formation)
                .is_some_and(|form| s.ledger.unreported(form)))
        })
    }
}

impl Ledger {
    pub(super) fn gather(&self, form: &Formation, now: u64) -> Option<Delta> {
        let config = &form.observer;
        if config
            .wake
            .is_some_and(|last| now.saturating_sub(last) < config.interval.saturating_mul(1000))
        {
            return None;
        }
        self.scan(form, now)
    }

    pub(super) fn scan(&self, form: &Formation, now: u64) -> Option<Delta> {
        let config = &form.observer;
        if !config.enabled || form.status == Status::Closed {
            return None;
        }
        let mut mark = config.watermark.clone();
        let work: Vec<_> = self
            .obligations
            .values()
            .filter(|ob| ob.formation == form.id)
            .collect();
        let facts = Facts {
            observations: self.observations(form, &mut mark),
            bindings: bindings(self, form, &mut mark),
            repairs: self.repairs(&work, &mut mark),
            blocks: blocks(&work, &mut mark),
        };
        let progress = self.progress(form, Some(now));
        let timeouts = timeouts(form, &progress, &mut mark);
        if timeouts.is_empty() && facts.empty() {
            return None;
        }
        let posts = self.posts(form, mark.post);
        mark.post = form.sequence;
        Some(Delta {
            mark,
            facts: json!({
                "observations": facts.observations,
                "replaced_bindings": facts.bindings,
                "repair_reviews": facts.repairs,
                "blocks": facts.blocks,
                "recent_posts": posts,
                "progress": progress,
                "timeouts": timeouts,
            }),
        })
    }

    fn observations(&self, form: &Formation, mark: &mut Watermark) -> Vec<Value> {
        let floor = mark.observation;
        let mut current: Vec<_> = self
            .observations
            .iter()
            .filter(|obs| unseen(form, floor, obs))
            .inspect(|obs| {
                mark.observation = mark.observation.max(obs.id);
            })
            .collect();
        current.sort_unstable_by_key(|obs| obs.id);
        current.into_iter()
            .map(|obs| {
                json!({"evidence": format!("Observation #{}", obs.id), "seat": obs.seat,
                "binding": format!("Binding #{}", obs.binding), "obligation": obs.obligation,
                "delivery": obs.delivery, "at": obs.at, "detail": excerpt(&obs.detail),
                "obligation_state": obs.obligation.and_then(|id| self.obligations.get(&id)).map(|ob| ob.state)})
            })
            .collect()
    }

    fn unreported(&self, form: &Formation) -> bool {
        form.observer.enabled
            && form.status == Status::Open
            && self
                .observations
                .iter()
                .filter(|obs| unseen(form, form.observer.watermark.observation, obs))
                .any(|obs| {
                    obs.obligation.is_none_or(|id| {
                        self.obligations
                            .get(&id)
                            .is_some_and(|ob| matches!(ob.state, State::Pending | State::Blocked))
                    })
                })
    }
}

fn unseen(form: &Formation, floor: u64, obs: &Observation) -> bool {
    let fresh = obs.id > floor && obs.formation == form.id && crate::view::abnormal(obs.delivery);
    let current = form
        .seats
        .get(&obs.seat)
        .is_some_and(|slot| slot.current == Some(obs.binding));
    fresh && obs.seat != OBSERVER && current
}

fn bindings(ledger: &Ledger, form: &Formation, mark: &mut Watermark) -> Vec<Value> {
    let mut facts = Vec::new();
    for slot in form.seats.values().filter(|slot| !observer(slot)) {
        let [.., previous, replacement] = slot.history.as_slice() else {
            continue;
        };
        if previous.lifecycle != Lifecycle::Revoked {
            continue;
        }
        if slot.current == Some(replacement.id)
            && mark.bindings.insert(replacement.id)
            && !ledger.supply.iter().any(|event| {
                event.kind == crate::model::Disposition::Rerouted
                    && event.previous == Some(previous.id)
                    && event.binding == replacement.id
            })
        {
            facts.push(
                json!({"seat": slot.name, "previous": format!("Binding #{}", previous.id),
                    "replacement": format!("Binding #{}", replacement.id)}),
            );
        }
    }
    facts
}

impl Ledger {
    fn repairs(&self, work: &[&Obligation], mark: &mut Watermark) -> Vec<Value> {
        let mut groups: BTreeMap<u64, Vec<&Obligation>> = BTreeMap::new();
        for ob in work.iter().copied().filter(|ob| {
            ob.duty == Duty::Verify && (ob.rejection.is_some() || ob.state == State::Rejected)
        }) {
            groups.entry(self.root(ob)).or_default().push(ob);
        }
        groups
            .into_iter()
            .filter(|(_, reviews)| reviews.len() >= 2)
            .flat_map(|(root, reviews)| reviews.into_iter().map(move |ob| (root, ob)))
            .filter(|(_, ob)| mark.reviews.insert(ob.id))
            .map(|(root, ob)| {
                json!({"evidence": format!("Obligation #{}", ob.id),
            "root": format!("Obligation #{root}"), "verdict": ob.rejection.as_deref().or(ob.verdict.as_deref()).map(excerpt)})
            })
            .collect()
    }

    fn root<'a>(&'a self, mut ob: &'a Obligation) -> u64 {
        while let Some(prior) = ob.against.and_then(|id| self.obligations.get(&id)) {
            if prior.id >= ob.id || prior.formation != ob.formation {
                break;
            }
            ob = prior;
        }
        ob.id
    }
}

fn blocks(work: &[&Obligation], mark: &mut Watermark) -> Vec<Value> {
    let mut facts = Vec::new();
    for ob in work {
        for (event, reason) in &ob.blocks {
            if mark.blocks.insert(*event) {
                facts.push(block(ob.id, Some(reason)));
            }
        }
        if ob.blocks.is_empty() && ob.state == State::Blocked && mark.blocks.insert(ob.id) {
            facts.push(block(ob.id, ob.verdict.as_deref()));
        }
    }
    facts
}

fn timeouts(form: &Formation, progress: &[Progress], mark: &mut Watermark) -> Vec<Value> {
    let mut due = Vec::new();
    for row in progress.iter().filter(|row| row.state == State::Pending) {
        let latest = row.observation.as_ref().map(|obs| obs.id);
        if row
            .failure
            .as_ref()
            .is_some_and(|obs| latest.is_none_or(|id| obs.id >= id))
        {
            continue;
        }
        let initial = latest.is_none()
            && form
                .seats
                .get(&row.seat)
                .is_none_or(|slot| slot.history.len() <= 1);
        let Some(seconds) = (if initial { row.age } else { row.elapsed }) else {
            continue;
        };
        let timer = Timeout {
            binding: row.binding,
            observation: latest,
            bucket: seconds / form.observer.after.max(1),
        };
        if timer.bucket == 0
            || mark.timers.get(&row.obligation).is_some_and(|prior| {
                timer.binding == prior.binding
                    && timer.observation == prior.observation
                    && timer.bucket <= prior.bucket
            })
        {
            continue;
        }
        due.push(json!({"obligation": row.obligation, "binding": row.binding,
            "basis": if initial { "obligation_creation" } else { "current_observation" },
            "seconds": seconds}));
        mark.timers.insert(row.obligation, timer);
    }
    due
}

impl Ledger {
    fn posts(&self, form: &Formation, floor: u64) -> Vec<Value> {
        let mut posts: Vec<_> = self
            .posts
            .iter()
            .rev()
            .filter(|post| {
                post.formation == form.id && post.sequence > floor && post.author != OBSERVER
            })
            .take(12)
            .map(|post| {
                json!({"evidence": format!("Post #{}", post.sequence), "author": post.author,
            "body": excerpt(&post.body)})
            })
            .collect();
        posts.reverse();
        posts
    }
}

fn block(id: u64, reason: Option<&str>) -> Value {
    json!({"evidence": format!("Obligation #{id}"), "state": "blocked",
        "reason": reason.map(excerpt)})
}

fn excerpt(text: &str) -> String {
    text.chars().take(2000).collect()
}

#[cfg(test)]
mod tests;
