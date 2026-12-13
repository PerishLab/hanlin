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
