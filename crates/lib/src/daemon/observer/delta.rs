use crate::engine::observer;
use crate::model::{
    Delivery, Duty, Formation, Ledger, Lifecycle, OBSERVER, Obligation, State, Watermark,
};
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

impl Ledger {
    pub(super) fn gather(&self, form: &Formation, now: u64, began: u64) -> Option<Delta> {
        let config = &form.observer;
        if !config.enabled
            || config
                .wake
                .is_some_and(|last| now.saturating_sub(last) < config.interval.saturating_mul(1000))
        {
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
        let elapsed = self.elapsed(&form.id, &work, (now, began));
        let mut timeout = false;
        for (id, seconds) in &elapsed {
            let bucket = seconds / config.after.max(1);
            if bucket > mark.timeouts.get(id).copied().unwrap_or(0) {
                mark.timeouts.insert(*id, bucket);
                timeout = true;
            }
        }
        if !timeout && facts.empty() {
            return None;
        }
        let posts = self.posts(form, mark.post);
        mark.post = form.sequence;
        let elapsed: Vec<_> = elapsed.into_iter().map(|(id, seconds)| {
        json!({"evidence": format!("Obligation #{id}"), "unsettled_seconds": seconds})
    }).collect();
        Some(Delta {
            mark,
            facts: json!({
                "observations": facts.observations,
                "replaced_bindings": facts.bindings,
                "repair_reviews": facts.repairs,
                "blocks": facts.blocks,
                "recent_posts": posts,
                "unsettled": elapsed,
            }),
        })
    }

    fn observations(&self, form: &Formation, mark: &mut Watermark) -> Vec<Value> {
        let floor = mark.observation;
        self.observations
            .iter()
            .filter(|obs| obs.id > floor && obs.formation == form.id && obs.seat != OBSERVER)
            .filter(|obs| crate::view::abnormal(obs.delivery))
            .inspect(|obs| {
                mark.observation = mark.observation.max(obs.id);
            })
            .filter(|obs| {
                obs.delivery != Delivery::Limited
                    || !self.supply.iter().any(|event| {
                        event.kind == crate::model::Disposition::Rerouted
                            && event.previous == Some(obs.binding)
                            && event.observation == Some(obs.id)
                    })
            })
            .map(|obs| {
                json!({"evidence": format!("Observation #{}", obs.id), "seat": obs.seat,
                "binding": format!("Binding #{}", obs.binding), "obligation": obs.obligation,
                "delivery": obs.delivery, "detail": excerpt(&obs.detail)})
            })
            .collect()
    }
}

fn bindings(ledger: &Ledger, form: &Formation, mark: &mut Watermark) -> Vec<Value> {
    let mut facts = Vec::new();
    for slot in form.seats.values().filter(|slot| !observer(slot)) {
        for pair in slot.history.windows(2) {
            if pair[0].lifecycle == Lifecycle::Revoked
                && mark.bindings.insert(pair[1].id)
                && !ledger.supply.iter().any(|event| {
                    event.kind == crate::model::Disposition::Rerouted
                        && event.previous == Some(pair[0].id)
                        && event.binding == pair[1].id
                })
            {
                facts.push(replacement(&slot.name, pair));
            }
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

impl Ledger {
    fn elapsed(&self, form: &str, work: &[&Obligation], clock: (u64, u64)) -> BTreeMap<u64, u64> {
        let mut first: BTreeMap<u64, u64> = BTreeMap::new();
        for obs in &self.observations {
            if obs.formation == form
                && obs.delivery == Delivery::Started
                && let (Some(id), Some(at)) = (obs.obligation, obs.at)
            {
                first
                    .entry(id)
                    .and_modify(|time| *time = (*time).min(at))
                    .or_insert(at);
            }
        }
        work.iter()
            .filter(|ob| matches!(ob.state, State::Pending | State::Blocked))
            .map(|ob| {
                let start = first.get(&ob.id).copied().or(ob.created).unwrap_or(clock.1);
                (ob.id, clock.0.saturating_sub(start) / 1000)
            })
            .collect()
    }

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

fn replacement(seat: &str, pair: &[crate::model::Binding]) -> Value {
    json!({"seat": seat, "revoked": format!("Binding #{}", pair[0].id),
        "replacement": format!("Binding #{}", pair[1].id)})
}

fn block(id: u64, reason: Option<&str>) -> Value {
    json!({"evidence": format!("Obligation #{id}"), "state": "blocked",
        "reason": reason.map(excerpt)})
}

fn excerpt(text: &str) -> String {
    text.chars().take(2000).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Request;
    use crate::model::{Observation, Tier};
    use crate::store::Store;
    use crate::template::Spec;

    fn sample(seat: &str, binding: u64, delivery: Delivery) -> Observation {
        Observation {
            id: 0,
            formation: "f".to_owned(),
            seat: seat.to_owned(),
            binding,
            obligation: None,
            delivery,
            detail: "sample".to_owned(),
            usage: None,
            elapsed: None,
            at: None,
        }
    }

    fn bind(store: &mut Store, seat: &str, worker: &str) -> u64 {
        store
            .bind(Request {
                formation: "f".to_owned(),
                seat: seat.to_owned(),
                worker: worker.to_owned(),
                role: None,
                template: "tpl".to_owned(),
                tier: Some(Tier::Standard),
                pin: None,
                entry: "resident".to_owned(),
                confirmed: None,
                session: None,
                cwd: None,
                distinct: false,
            })
            .expect("binding")
            .id
    }

    #[test]
    fn selective() {
        let dir = tempfile::tempdir().expect("ledger directory");
        Store::mutate(dir.path(), |store| {
            let candidate = serde_json::from_value(json!({
                "vendor": "codex", "model": "gpt-6.2-sol", "healthy": true
            }))
            .expect("candidate");
            store.define(Spec {
                name: "tpl".to_owned(),
                summary: String::new(),
                tier: Some(Tier::Standard),
                supply: vec![candidate],
                policy: None,
                charter: None,
            })?;
            store.create(
                "f",
                "goal",
                vec![("author".to_owned(), "author".to_owned())],
            )?;
            let old = bind(store, "author", "old");
            let replaced = store.observe(sample("author", old, Delivery::Limited))?;
            store.revoke("f", "author")?;
            let next = bind(store, "author", "next");
            store.redirect(("f", "author", next), old, Some(replaced.id));
            let form = &store.ledger.formations["f"];
            assert!(store.ledger.gather(form, 0, 0).is_none());

            let failed = store.observe(sample("author", old, Delivery::Limited))?;
            let unknown = store.observe(sample("author", next, Delivery::Unknown))?;
            let form = &store.ledger.formations["f"];
            let delta = store.ledger.gather(form, 0, 0).expect("real anomalies");
            let observations = delta.facts["observations"]
                .as_array()
                .expect("observations");
            let ids: Vec<_> = observations.iter().map(|obs| &obs["evidence"]).collect();
            assert_eq!(
                ids,
                [
                    &json!(format!("Observation #{}", failed.id)),
                    &json!(format!("Observation #{}", unknown.id))
                ]
            );
            assert_eq!(delta.facts["replaced_bindings"], json!([]));
            store.open("f")?.observer.watermark = delta.mark;
            let form = &store.ledger.formations["f"];
            assert!(store.ledger.gather(form, 0, 0).is_none());
            Ok(())
        })
        .expect("observer scan");
    }
}
