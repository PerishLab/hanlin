use super::Probe;
use super::scope::{covers, live};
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
}

pub fn tally(
    book: &Ledger,
    probe: &Probe,
    selected: Option<&BTreeSet<String>>,
    hits: &BTreeSet<u64>,
) -> Quality {
    let mut trees: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    for ob in book.obligations.values() {
        if let Some(id) = root(book, ob.id) {
            trees.entry(id).or_default().push(ob.id);
        }
    }
    let mut quality = Quality::default();
    let gate = Gate {
        book,
        probe,
        selected,
        hits,
    };
    for (id, members) in trees {
        let Some(apex) = book.obligations.get(&id) else {
            continue;
        };
        if !keep(&gate, apex, &members) {
            continue;
        }
        record(&mut quality, book, &members);
    }
    finish(&mut quality);
    quality
}

struct Gate<'a> {
    book: &'a Ledger,
    probe: &'a Probe,
    selected: Option<&'a BTreeSet<String>>,
    hits: &'a BTreeSet<u64>,
}

pub fn root(book: &Ledger, mut id: u64) -> Option<u64> {
    let mut seen = BTreeSet::new();
    loop {
        if !seen.insert(id) {
            return None;
        }
        let ob = book.obligations.get(&id)?;
        match ob.against.and_then(|next| book.obligations.get(&next)) {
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
    if gate.probe.narrow() {
        let Some(snap) = live(gate.book, &apex.formation, &apex.seat) else {
            return false;
        };
        if !gate.probe.band(snap) {
            return false;
        }
    }
    if gate.probe.timed() {
        return members.iter().any(|id| gate.hits.contains(id));
    }
    true
}

fn record(quality: &mut Quality, book: &Ledger, members: &[u64]) {
    let mut attempts: Vec<&Obligation> = members
        .iter()
        .filter_map(|id| book.obligations.get(id))
        .filter(|ob| matches!(ob.duty, Duty::Implement | Duty::Repair))
        .collect();
    attempts.sort_by_key(|ob| ob.id);
    let Some(last) = attempts.last() else {
        return;
    };
    let open = members
        .iter()
        .filter_map(|id| book.obligations.get(id))
        .any(pending);
    if open || !matches!(last.state, State::Approved | State::Rejected) {
        return;
    }
    let repairs = attempts.iter().filter(|ob| ob.duty == Duty::Repair).count() as u64;
    quality.settled = quality.settled.saturating_add(1);
    quality.repairs = quality.repairs.saturating_add(repairs);
    if last.state == State::Approved {
        quality.approved = quality.approved.saturating_add(1);
        if repairs == 0 {
            quality.clean = quality.clean.saturating_add(1);
        }
    } else {
        quality.rejected = quality.rejected.saturating_add(1);
    }
}

fn pending(ob: &Obligation) -> bool {
    matches!(ob.duty, Duty::Implement | Duty::Repair | Duty::Verify)
        && matches!(ob.state, State::Pending | State::Blocked | State::Submitted)
}

fn finish(quality: &mut Quality) {
    if quality.settled == 0 {
        quality.rate = None;
        quality.mean = None;
        return;
    }
    let n = quality.settled as f64;
    quality.rate = Some(quality.clean as f64 / n);
    quality.mean = Some(quality.repairs as f64 / n);
}
