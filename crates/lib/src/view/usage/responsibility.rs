mod chain;
mod delay;
mod evidence;
mod text;
mod timeline;

use super::Probe;
use crate::model::{Duty, Formation, Ledger, Obligation, State};
use evidence::Evidence;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub use chain::{Actions, Chain, Handoff, Outcome, Span};
pub use delay::{Delay, Delays};
pub use evidence::{Actor, Attempt, Entry, Event, Kind, Link, Receipt, Reroute, Signal};
pub use timeline::{Endpoint, Interval, Timeline};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Responsibility {
    pub since: Option<u64>,
    pub until: Option<u64>,
    pub enrolled: usize,
    pub counts: Counts,
    pub chains: Vec<Chain>,
    #[serde(rename = "unknown_enrollment")]
    pub undated: Vec<u64>,
    #[serde(rename = "other_obligations")]
    pub other: Vec<Entry>,
    #[serde(rename = "unlinked_board_signals")]
    pub signals: Vec<Signal>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Counts {
    #[serde(rename = "first_binding")]
    pub original: usize,
    pub replacement: usize,
    pub unsettled: usize,
    pub failed: usize,
    pub unknown: usize,
}

pub(super) fn project(
    book: &Ledger,
    form: &Formation,
    probe: &Probe,
    original: Option<u64>,
) -> Responsibility {
    let evidence = Evidence::new(book, form);
    let (groups, outside) = groups(book, form);
    let mut other = Vec::new();
    let mut linked = BTreeSet::new();
    let mut undated = Vec::new();

    for ob in outside {
        if original.is_none() && enroll(ob, probe, &mut undated) {
            let fact = evidence.obligation(ob);
            linked.extend(fact.posts.iter().map(|post| post.sequence));
            other.push(fact);
        }
    }

    let mut chains = Vec::new();
    let mut counts = Counts::default();
    for members in groups.into_values() {
        let root = members[0];
        if original.is_some_and(|id| root.id != id) || !enroll(root, probe, &mut undated) {
            continue;
        }
        let chain = chain::build(&evidence, root, &members);
        linked.extend(
            chain
                .obligations
                .iter()
                .flat_map(|ob| ob.posts.iter().map(|post| post.sequence)),
        );
        match chain.outcome {
            Outcome::Original => counts.original += 1,
            Outcome::Replacement => counts.replacement += 1,
            Outcome::Unsettled => counts.unsettled += 1,
            Outcome::Failed => counts.failed += 1,
            Outcome::Unknown => counts.unknown += 1,
        }
        chains.push(chain);
    }
    undated.sort_unstable();
    Responsibility {
        since: probe.since,
        until: probe.until,
        enrolled: chains.len(),
        counts,
        chains,
        undated,
        other,
        signals: evidence
            .posts
            .values()
            .filter(|_| original.is_none())
            .filter(|post| !linked.contains(&post.sequence))
            .filter(|post| {
                post.author == "coordinator"
                    || post.reply
                    || post.mentions.iter().any(|name| name == "coordinator")
            })
            .map(|post| evidence.post(post, Link::Unlinked))
            .collect(),
    }
}

pub(super) fn groups<'a>(
    book: &'a Ledger,
    form: &Formation,
) -> (BTreeMap<u64, Vec<&'a Obligation>>, Vec<&'a Obligation>) {
    grouped(
        book.obligations
            .values()
            .filter(|ob| ob.formation == form.id),
    )
}

fn grouped<'a>(
    items: impl Iterator<Item = &'a Obligation>,
) -> (BTreeMap<u64, Vec<&'a Obligation>>, Vec<&'a Obligation>) {
    let mut roots = BTreeMap::new();
    let mut groups: BTreeMap<u64, Vec<&Obligation>> = BTreeMap::new();
    let mut outside = Vec::new();
    for ob in items {
        let root = match ob.parent() {
            Some(parent) => roots.get(&(&ob.formation, parent)).copied(),
            None => (ob.duty == Duty::Implement).then_some(ob.id),
        };
        if let Some(root) = root {
            roots.insert((&ob.formation, ob.id), root);
            groups.entry(root).or_default().push(ob);
        } else {
            outside.push(ob);
        }
    }
    (groups, outside)
}

fn enroll(ob: &Obligation, probe: &Probe, unknown: &mut Vec<u64>) -> bool {
    match ob.created {
        Some(at) => probe.window(at),
        None if probe.timed() => {
            unknown.push(ob.id);
            false
        }
        None => true,
    }
}

fn open(ob: &Obligation) -> bool {
    matches!(ob.state, State::Pending | State::Blocked)
        || (ob.state == State::Submitted && ob.duty != Duty::Decide)
}
