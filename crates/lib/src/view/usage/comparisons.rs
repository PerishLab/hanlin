mod metrics;
mod turns;

use super::responsibility;
use crate::model::{Duty, Formation, Ledger, Obligation};
use metrics::Metric;
use serde::Serialize;
use std::collections::BTreeMap;
use turns::{Index, Side};

#[derive(Serialize)]
pub(crate) struct Comparison<'a> {
    original: u64,
    kind: Kind,
    scope: Scope,
    via: Option<u64>,
    before: Side<'a>,
    after: Side<'a>,
    metrics: Vec<Metric>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Repair,
    Reverification,
    Reassignment,
    Repeat,
    Continuation,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Scope {
    #[serde(rename = "linked_deliveries")]
    Related,
    #[serde(rename = "same_obligation")]
    Shared,
}

pub(crate) fn collect<'a>(book: &'a Ledger, form: &'a Formation) -> Vec<Comparison<'a>> {
    let (groups, _) = responsibility::groups(book, form);
    let index = turns::index(book, form);
    let mut rows = Vec::new();
    let changes = turns::reassignments(book, form);
    for (original, members) in groups {
        let chain: BTreeMap<_, _> = members.into_iter().map(|ob| (ob.id, ob)).collect();
        for ob in chain.values().copied().filter(|ob| business(ob)) {
            let resolve = |ob| turns::resolve(ob, form, &index);
            if let Some((kind, ancestor, via)) = relation(ob, &chain)
                && let (Some(before), Some(after)) = (resolve(ancestor), resolve(ob))
            {
                rows.push(Comparison::new(original, kind, via, (before, after)));
            }
            repeated(&mut rows, original, ob.id, &index);
            for &(before, after) in changes.get(&ob.id).into_iter().flatten() {
                let before = turns::endpoint(ob, before, &index);
                let after = turns::endpoint(ob, after, &index);
                rows.push(Comparison::new(
                    original,
                    Kind::Reassignment,
                    None,
                    (before, after),
                ));
            }
        }
    }
    rows
}

fn delivery(ob: &Obligation) -> bool {
    matches!(ob.duty, Duty::Implement | Duty::Repair) && ob.investigation.is_none()
}

fn business(ob: &Obligation) -> bool {
    delivery(ob) || (ob.duty == Duty::Verify && ob.investigation.is_none())
}

fn relation<'a>(
    ob: &Obligation,
    chain: &BTreeMap<u64, &'a Obligation>,
) -> Option<(Kind, &'a Obligation, Option<u64>)> {
    let parent = |ob: &Obligation| chain.get(&ob.parent()?).copied();
    let prior = parent(ob).filter(|ob| business(ob))?;
    match ob.duty {
        Duty::Repair if prior.duty == Duty::Verify => parent(prior)
            .filter(|ob| delivery(ob))
            .map(|base| (Kind::Repair, base, Some(prior.id))),
        Duty::Repair if delivery(prior) => Some((Kind::Repair, prior, None)),
        Duty::Verify if prior.duty == Duty::Repair => parent(prior)
            .filter(|review| review.duty == Duty::Verify && business(review))
            .filter(|review| parent(review).is_some_and(delivery))
            .map(|review| (Kind::Reverification, review, Some(prior.id))),
        Duty::Implement if ob.continuation.is_some() && delivery(prior) => {
            Some((Kind::Continuation, prior, None))
        }
        _ => None,
    }
}

fn repeated<'a>(rows: &mut Vec<Comparison<'a>>, original: u64, ob: u64, index: &Index<'a>) {
    let Some(runs) = index.get(&ob) else {
        return;
    };
    for run in runs.values() {
        for pair in run.turns.windows(2) {
            if run.consecutive(pair) {
                rows.push(Comparison::new(
                    original,
                    Kind::Repeat,
                    None,
                    (run.turn(&pair[0]), run.turn(&pair[1])),
                ));
            }
        }
    }
}

impl<'a> Comparison<'a> {
    fn new(original: u64, kind: Kind, via: Option<u64>, sides: (Side<'a>, Side<'a>)) -> Self {
        let (before, after) = sides;
        let scope = match kind {
            Kind::Repair | Kind::Reverification | Kind::Continuation => Scope::Related,
            Kind::Reassignment | Kind::Repeat => Scope::Shared,
        };
        let metrics = metrics::compare(&before, &after);
        Self {
            original,
            kind,
            scope,
            via,
            before,
            after,
            metrics,
        }
    }
}

impl crate::store::Store {
    pub fn evidence(&self, id: &str) -> crate::error::Outcome<serde_json::Value> {
        use crate::error::{Class, Fault};
        let form = self
            .ledger
            .formations
            .get(id)
            .ok_or_else(|| Fault::new(Class::Missing, format!("unknown formation: {id}")))?;
        let ledger = &self.ledger;
        let bindings: Vec<_> = form
            .seats
            .values()
            .flat_map(|seat| seat.history.iter().map(move |bound| binding(seat, bound)))
            .collect();
        let obligations: Vec<_> = ledger
            .obligations
            .values()
            .filter(|ob| ob.formation == id)
            .collect();
        let observations: Vec<_> = ledger
            .observations
            .iter()
            .filter(|obs| obs.formation == id)
            .collect();
        let posts: Vec<_> = ledger
            .posts
            .iter()
            .filter(|post| post.formation == id)
            .collect();
        let supply: Vec<_> = ledger
            .supply
            .iter()
            .filter(|row| row.formation == id)
            .collect();
        let reassignments: Vec<_> = ledger
            .reassignments
            .values()
            .filter(|row| row.plan.formation == id)
            .map(|row| {
                serde_json::json!({
                    "obligation": row.plan.obligation,
                    "previous": row.plan.previous,
                    "binding": row.binding
                })
            })
            .collect();
        let evaluations: Vec<_> = ledger
            .assessments
            .iter()
            .filter(|event| {
                ledger
                    .obligations
                    .get(&event.obligation)
                    .is_some_and(|ob| ob.formation == id)
            })
            .collect();
        let reliefs: Vec<_> = ledger
            .reliefs
            .iter()
            .filter(|row| row.formation == id)
            .collect();
        Ok(serde_json::json!({
            "formation": id,
            "goal": form.goal,
            "business_settled_at": form.settlement,
            "obligations": obligations,
            "bindings": bindings,
            "observations": observations,
            "posts": posts,
            "supply_events": supply,
            "reassignments": reassignments,
            "evaluations": evaluations,
            "reliefs": reliefs,
            "materials": self.materials(id)?,
            "comparisons": collect(ledger, form)
        }))
    }
}

fn binding(seat: &crate::model::Seat, bound: &crate::model::Binding) -> serde_json::Value {
    let selected = bound.snapshot.selected();
    serde_json::json!({
        "seat": seat.name,
        "id": bound.id,
        "role": bound.role,
        "lifecycle": bound.lifecycle,
        "current": seat.current == Some(bound.id),
        "vendor": selected.map(|snap| snap.vendor),
        "request_model": selected.map(|snap| snap.model.as_str()),
        "effort": selected.and_then(|snap| snap.effort.as_deref()),
        "confirmed_model": selected.and_then(|snap| snap.confirmed.as_deref()),
        "tier": bound.snapshot.tier,
        "sponsor": bound.sponsor,
        "constraint": bound.constraint
    })
}
