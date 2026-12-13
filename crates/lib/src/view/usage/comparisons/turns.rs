use super::super::{reconcile::activity::History, scope};
use crate::model::{
    Binding, Delivery, Duty, Formation, Ledger, OBSERVER, Obligation, Observation, Snapshot,
};
use serde::Serialize;
use std::collections::BTreeMap;

pub(super) type Index<'a> = BTreeMap<u64, BTreeMap<u64, Run<'a>>>;
type Changes<'a> = BTreeMap<u64, Vec<(&'a Binding, &'a Binding)>>;

pub(super) struct Run<'a> {
    obligation: u64,
    bound: &'a Binding,
    receipts: Vec<u64>,
    conflicts: Vec<u64>,
    pub turns: Vec<Turn<'a>>,
}

#[derive(Serialize)]
pub(super) struct Side<'a> {
    obligation: u64,
    binding: u64,
    observations: Vec<u64>,
    #[serde(rename = "completed_turns")]
    completed: usize,
    #[serde(rename = "unattributed_turns")]
    unattributed: usize,
    #[serde(
        rename = "conflicting_observations",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub conflicts: Vec<u64>,
    #[serde(rename = "token_meter")]
    meter: Option<Meter<'a>>,
    #[serde(skip)]
    pub snapshot: Option<&'a Snapshot>,
    #[serde(skip)]
    pub turns: Vec<Turn<'a>>,
}

#[derive(Serialize)]
struct Meter<'a> {
    vendor: &'a str,
    #[serde(rename = "request_model")]
    model: &'a str,
    #[serde(rename = "confirmed_model")]
    confirmed: Option<&'a str>,
}

#[derive(Clone)]
pub(super) struct Turn<'a> {
    pub complete: &'a Observation,
    trigger: Option<u64>,
    started: Option<u64>,
    pub wait: Option<u64>,
}

pub(super) fn index<'a>(book: &'a Ledger, form: &'a Formation) -> Index<'a> {
    let mut conflicts: BTreeMap<u64, Vec<&Observation>> = BTreeMap::new();
    let mut receipts = BTreeMap::new();
    for obs in book
        .observations
        .iter()
        .filter(|obs| obs.formation == form.id)
    {
        match receipts.entry(obs.id) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(obs);
            }
            std::collections::btree_map::Entry::Occupied(entry) if *entry.get() != obs => {
                conflicts.entry(obs.id).or_default().push(obs);
            }
            _ => {}
        }
    }
    let mut history = History::default();
    let mut index = Index::new();
    for obs in receipts.values().copied() {
        if let Some(aliases) = conflicts.get(&obs.id) {
            for receipt in std::iter::once(obs).chain(aliases.iter().copied()) {
                history.forget(receipt);
                collision(book, form, receipt, &mut index);
            }
            continue;
        }
        let Some(bound) = business(form, obs) else {
            continue;
        };
        let ob = obs.direct(book);
        let attribution = history.observe(obs, ob.map(|ob| ob.id));
        let Some(ob) = ob.filter(|_| direct(obs)) else {
            continue;
        };
        let run = run(&mut index, ob.id, bound);
        run.receipts.push(obs.id);
        if obs.delivery == Delivery::Completed {
            let trigger = attribution.trigger.filter(|trigger| {
                attribution.appends.is_empty()
                    && attribution.started.is_none_or(|start| start >= *trigger)
            });
            let started = trigger.and(attribution.started);
            let wait = trigger
                .zip(started)
                .and_then(|(sent, start)| wait(&receipts, sent, start));
            run.turns.push(Turn {
                complete: obs,
                trigger,
                started,
                wait,
            });
        }
    }
    index
}

fn collision<'a>(book: &Ledger, form: &'a Formation, receipt: &Observation, index: &mut Index<'a>) {
    if let Some(bound) = business(form, receipt)
        && let Some(ob) = receipt.direct(book).filter(|_| direct(receipt))
    {
        let conflicts = &mut run(index, ob.id, bound).conflicts;
        conflicts.push(receipt.id);
        conflicts.dedup();
    }
}

fn run<'a, 'b>(index: &'b mut Index<'a>, obligation: u64, bound: &'a Binding) -> &'b mut Run<'a> {
    index
        .entry(obligation)
        .or_default()
        .entry(bound.id)
        .or_insert_with(|| Run {
            obligation,
            bound,
            receipts: Vec::new(),
            conflicts: Vec::new(),
            turns: Vec::new(),
        })
}

fn business<'a>(form: &'a Formation, obs: &Observation) -> Option<&'a Binding> {
    form.seats
        .get(&obs.seat)
        .filter(|seat| !crate::engine::observer(seat))?;
    scope::bound(form, obs).filter(|bound| bound.role != OBSERVER)
}

fn direct(obs: &Observation) -> bool {
    obs.detail != "busy_append"
        && (!matches!(obs.delivery, Delivery::Queued | Delivery::Accepted)
            || matches!(obs.detail.as_str(), "dispatched" | "reminder"))
}

fn wait(receipts: &BTreeMap<u64, &Observation>, sent: u64, start: u64) -> Option<u64> {
    let dispatch = receipts.get(&sent)?;
    if sent >= start || !matches!(dispatch.delivery, Delivery::Queued | Delivery::Accepted) {
        return None;
    }
    receipts.get(&start)?.at?.checked_sub(dispatch.at?)
}

pub(super) fn resolve<'a>(
    ob: &Obligation,
    form: &'a Formation,
    index: &Index<'a>,
) -> Option<Side<'a>> {
    let seat = form
        .seats
        .get(&ob.seat)
        .filter(|seat| !crate::engine::observer(seat))?;
    let proved = if ob.duty == Duty::Verify {
        ob.judged
    } else {
        ob.author.filter(|_| ob.artifact.is_some())
    };
    if let Some(id) = proved {
        let bound = seat
            .history
            .iter()
            .find(|bound| bound.id == id && bound.role != OBSERVER)?;
        if ob.duty == Duty::Verify
            || ob
                .worker
                .as_ref()
                .is_none_or(|worker| *worker == bound.worker)
        {
            return Some(endpoint(ob, bound, index));
        }
        return None;
    }
    let runs = index.get(&ob.id)?;
    (runs.len() == 1)
        .then(|| runs.values().next().map(Run::side))
        .flatten()
}

pub(super) fn reassignments<'a>(book: &'a Ledger, form: &'a Formation) -> Changes<'a> {
    let mut changes = BTreeMap::new();
    for change in book
        .reassignments
        .values()
        .filter(|change| change.plan.formation == form.id)
    {
        let plan = &change.plan;
        let Some(seat) = form
            .seats
            .get(&plan.seat)
            .filter(|seat| !crate::engine::observer(seat))
        else {
            continue;
        };
        let valid = book
            .obligations
            .get(&plan.obligation)
            .filter(|ob| ob.id < change.binding)
            .is_some_and(|ob| {
                ob.formation == form.id && ob.seat == plan.seat && ob.duty == plan.duty
            });
        if !valid {
            continue;
        }
        if let Some(pair) = seat.history.windows(2).find(|pair| {
            pair[0].id == plan.previous
                && pair[1].id == change.binding
                && pair.iter().all(|bound| bound.role != OBSERVER)
        }) {
            changes
                .entry(plan.obligation)
                .or_insert_with(Vec::new)
                .push((&pair[0], &pair[1]));
        }
    }
    for pairs in changes.values_mut() {
        pairs.sort_by_key(|(before, after)| (before.id, after.id));
        pairs.dedup_by_key(|(before, after)| (before.id, after.id));
    }
    changes
}

pub(super) fn endpoint<'a>(ob: &Obligation, bound: &'a Binding, index: &Index<'a>) -> Side<'a> {
    index
        .get(&ob.id)
        .and_then(|runs| runs.get(&bound.id))
        .map_or_else(
            || Side::new(ob.id, bound, Vec::new(), Vec::new()),
            Run::side,
        )
}

impl<'a> Run<'a> {
    pub fn side(&self) -> Side<'a> {
        let mut side = Side::new(
            self.obligation,
            self.bound,
            self.receipts.clone(),
            self.turns.clone(),
        );
        side.conflicts = self.conflicts.clone();
        side
    }

    pub fn consecutive(&self, pair: &[Turn<'_>]) -> bool {
        pair.iter().all(Turn::measured)
            && !self
                .conflicts
                .iter()
                .any(|id| (pair[0].complete.id..pair[1].complete.id).contains(id))
    }

    pub fn turn(&self, turn: &Turn<'a>) -> Side<'a> {
        let mut receipts: Vec<_> = [turn.trigger, turn.started, Some(turn.complete.id)]
            .into_iter()
            .flatten()
            .collect();
        receipts.dedup();
        Side::new(self.obligation, self.bound, receipts, vec![turn.clone()])
    }
}

impl<'a> Side<'a> {
    fn new(
        obligation: u64,
        bound: &'a Binding,
        observations: Vec<u64>,
        turns: Vec<Turn<'a>>,
    ) -> Self {
        let snapshot = bound.snapshot.selected();
        let meter = snapshot.map(|snap| Meter {
            vendor: snap.vendor.tag(),
            model: &snap.model,
            confirmed: snap.confirmed.as_deref(),
        });
        Self {
            obligation,
            binding: bound.id,
            observations,
            completed: turns.len(),
            unattributed: turns.iter().filter(|turn| !turn.measured()).count(),
            conflicts: Vec::new(),
            meter,
            snapshot,
            turns,
        }
    }
}

impl Turn<'_> {
    pub fn measured(&self) -> bool {
        self.trigger.is_some()
    }
}
