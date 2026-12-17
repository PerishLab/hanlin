mod review;

use super::Probe;
use super::scope::{covers, owner};
use crate::model::{Duty, Ledger, Obligation, State};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Quality {
    pub settled: u64,
    pub approved: u64,
    pub rejected: u64,
    #[serde(rename = "first_pass")]
    pub clean: u64,
    pub repairs: u64,
    #[serde(rename = "first_pass_rate", skip_serializing_if = "Option::is_none")]
    pub rate: Option<f64>,
    #[serde(rename = "avg_repairs", skip_serializing_if = "Option::is_none")]
    pub mean: Option<f64>,
    pub unattributed: u64,
    pub independent: u64,
    #[serde(rename = "by_configuration")]
    pub configurations: BTreeMap<&'static str, review::Counts>,
    #[serde(rename = "by_path")]
    pub paths: BTreeMap<&'static str, review::Counts>,
}

pub(super) fn tally(gate: Gate<'_>) -> Quality {
    let book = gate.book;
    let mut trees: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    for ob in book.obligations.values() {
        if let Some(id) = root(book, ob.id) {
            trees.entry(id).or_default().push(ob.id);
        }
    }
    let mut quality = Quality::default();
    let evidence = review::Evidence::new(book);
    for (id, members) in trees {
        let Some(apex) = book.obligations.get(&id) else {
            continue;
        };
        if !keep(&gate, apex, &members) {
            continue;
        }
        record(&mut quality, apex, &members, &evidence);
    }
    finish(&mut quality);
    quality
}

pub(super) struct Gate<'a> {
    pub book: &'a Ledger,
    pub probe: &'a Probe,
    pub selected: Option<&'a BTreeSet<String>>,
    pub hits: &'a BTreeSet<u64>,
    pub original: Option<u64>,
}

pub fn root(book: &Ledger, mut id: u64) -> Option<u64> {
    let mut seen = BTreeSet::new();
    loop {
        if !seen.insert(id) {
            return None;
        }
        let ob = book.obligations.get(&id)?;
        match ob.parent().and_then(|next| book.obligations.get(&next)) {
            Some(next) if next.formation == ob.formation => id = next.id,
            Some(_) => return None,
            _ => return (ob.duty == Duty::Implement).then_some(ob.id),
        }
    }
}

pub fn clan(book: &Ledger, hits: &BTreeSet<u64>) -> BTreeSet<u64> {
    let mut out = BTreeSet::new();
    let mut trees: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    for ob in book.obligations.values() {
        if let Some(id) = root(book, ob.id) {
            trees.entry(id).or_default().push(ob.id);
        } else if hits.contains(&ob.id) {
            out.insert(ob.id);
        }
    }
    for members in trees.into_values() {
        if members.iter().any(|id| hits.contains(id)) {
            out.extend(members);
        }
    }
    out
}

fn keep(gate: &Gate, apex: &Obligation, members: &[u64]) -> bool {
    if !covers(gate.probe, gate.selected, &apex.formation) {
        return false;
    }
    if gate.probe.narrow()
        && !owner(gate.book, apex).is_some_and(|bound| gate.probe.band(&bound.snapshot))
    {
        return false;
    }
    if let Some(id) = gate.original {
        return id == apex.id;
    }
    if gate.probe.timed() {
        return members.iter().any(|id| gate.hits.contains(id));
    }
    true
}

fn record(
    quality: &mut Quality,
    root: &Obligation,
    members: &[u64],
    evidence: &review::Evidence<'_>,
) {
    let book = evidence.book;
    let members: Vec<_> = members
        .iter()
        .filter_map(|id| book.obligations.get(id))
        .collect();
    let attempts: Vec<_> = members
        .iter()
        .copied()
        .filter(|ob| matches!(ob.duty, Duty::Implement | Duty::Repair))
        .collect();
    if members.iter().any(|ob| pending(ob)) {
        return;
    }
    let repairs = attempts.iter().filter(|ob| ob.duty == Duty::Repair).count() as u64;
    let continuation = attempts.iter().find(|ob| ob.continuation.is_some());
    let (last, first_pass) = if let Some(next) = continuation {
        let (leaves, _) = crate::board::deliveries(root, &members);
        if leaves.len() != 1 {
            return;
        }
        (
            leaves.first().and_then(|id| book.obligations.get(id)),
            root.state == State::Approved
                && !attempts
                    .iter()
                    .any(|ob| ob.id < next.id && ob.duty == Duty::Repair),
        )
    } else {
        (
            attempts.last().copied(),
            repairs == 0
                && attempts
                    .last()
                    .is_some_and(|ob| ob.state == State::Approved),
        )
    };
    let Some(last) = last.filter(|ob| matches!(ob.state, State::Approved | State::Rejected)) else {
        return;
    };
    quality.unattributed += u64::from(owner(book, root).is_none());
    evidence.group(
        quality,
        &attempts,
        review::Sample {
            approved: last.state == State::Approved,
            clean: first_pass,
            repairs,
        },
    );
}

fn pending(ob: &Obligation) -> bool {
    matches!(ob.duty, Duty::Implement | Duty::Repair | Duty::Verify)
        && matches!(ob.state, State::Pending | State::Blocked | State::Submitted)
}

fn finish(quality: &mut Quality) {
    for row in quality.paths.values() {
        quality.settled += row.settled;
        quality.approved += row.approved;
        quality.rejected += row.rejected;
        quality.clean += row.clean;
        quality.repairs += row.repairs;
        quality.independent += row.independent;
    }
    if quality.settled == 0 {
        quality.rate = None;
        quality.mean = None;
        return;
    }
    let n = quality.settled as f64;
    quality.rate = Some(quality.clean as f64 / n);
    quality.mean = Some(quality.repairs as f64 / n);
}
