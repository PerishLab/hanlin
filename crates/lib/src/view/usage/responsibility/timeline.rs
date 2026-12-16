use super::Attempt;
use crate::model::{Change, Delivery, Duty, Ledger, Obligation, State, Transition};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Endpoint {
    pub id: u64,
    pub at: Option<u64>,
}

impl From<Transition> for Endpoint {
    fn from(event: Transition) -> Self {
        Self {
            id: event.id,
            at: Some(event.at),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Interval {
    pub kind: &'static str,
    pub start: Option<Endpoint>,
    pub end: Option<Endpoint>,
    pub state: &'static str,
    #[serde(rename = "duration_ms")]
    pub duration: Option<u64>,
}

impl Interval {
    pub(super) fn new(
        kind: &'static str,
        start: Option<Endpoint>,
        end: Option<Endpoint>,
        open: bool,
    ) -> Self {
        let (state, duration) = match (start.and_then(|p| p.at), end.and_then(|p| p.at)) {
            (Some(a), Some(b)) => match b.checked_sub(a) {
                Some(ms) => ("computed", Some(ms)),
                None => ("clock_regression", None),
            },
            (Some(_), None) if end.is_none() && open => ("open", None),
            _ => ("missing", None),
        };
        Self {
            kind,
            start,
            end,
            state,
            duration,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Timeline {
    pub transitions: Vec<Transition>,
    pub intervals: Vec<Interval>,
    pub verdict: Option<Endpoint>,
}

#[derive(Default)]
pub(super) struct History {
    events: BTreeMap<u64, Vec<Transition>>,
    verdicts: BTreeMap<u64, Endpoint>,
}

impl History {
    pub fn new(book: &Ledger, formation: &str) -> Self {
        let mut history = Self::default();
        let mut events = BTreeMap::new();
        for event in &book.transitions {
            if book
                .obligations
                .get(&event.obligation)
                .is_some_and(|ob| ob.formation == formation)
            {
                events.entry(event.id).or_insert(*event);
            }
        }
        for event in events.into_values() {
            history
                .events
                .entry(event.obligation)
                .or_default()
                .push(event);
            if let Change::Approved { target } | Change::Rejected { target } = event.change {
                history.verdicts.insert(event.obligation, event.into());
                if let Some(id) = target {
                    history.verdicts.insert(id, event.into());
                }
            }
        }
        history
    }

    pub fn timeline(&self, ob: &Obligation, attempts: &[Attempt]) -> Timeline {
        let transitions = self.events.get(&ob.id).cloned().unwrap_or_default();
        let verdict = self.verdicts.get(&ob.id).copied();
        let created = Some(Endpoint {
            id: ob.id,
            at: ob.created,
        });
        let started = attempts
            .iter()
            .flat_map(|a| &a.observations)
            .filter(|r| r.delivery == Delivery::Started)
            .min_by_key(|r| r.id)
            .map(|r| Endpoint { id: r.id, at: r.at });
        let submitted = transitions
            .iter()
            .find(|e| e.change == Change::Submitted)
            .copied()
            .map(Endpoint::from);
        let awaiting = matches!(ob.state, State::Pending | State::Blocked);
        let mut intervals = vec![Interval::new(
            "created_to_start",
            created,
            started,
            awaiting,
        )];
        let submission = submitted.is_some() || ob.author.is_some() || ob.state == State::Submitted;
        if submission || (awaiting && ob.duty != Duty::Verify) {
            intervals.push(Interval::new(
                "created_to_submission",
                created,
                submitted,
                awaiting,
            ));
            intervals.push(Interval::new(
                "start_to_submission",
                started,
                submitted,
                awaiting,
            ));
        }
        let judged = verdict.is_some() || matches!(ob.state, State::Approved | State::Rejected);
        if submission && (ob.duty != Duty::Decide || judged) {
            intervals.push(Interval::new(
                "submission_to_verdict",
                submitted,
                verdict,
                ob.state == State::Submitted && ob.duty != Duty::Decide,
            ));
        } else if ob.duty == Duty::Verify || judged {
            intervals.push(Interval::new(
                "created_to_verdict",
                created,
                verdict,
                awaiting,
            ));
        }
        intervals.extend(waits(ob, &transitions));
        Timeline {
            transitions,
            intervals,
            verdict,
        }
    }
}

fn waits(ob: &Obligation, events: &[Transition]) -> Vec<Interval> {
    let mut blocks: BTreeMap<_, _> = ob.blocks.keys().map(|&id| (id, None)).collect();
    let mut resumes = BTreeMap::new();
    let mut waits = Vec::new();
    for &event in events {
        match event.change {
            Change::Blocked => {
                blocks.insert(event.id, Some(event.at));
            }
            Change::Resumed {
                block: Some(id), ..
            } if id < event.id => {
                blocks.entry(id).or_default();
                resumes.entry(id).or_insert(Endpoint::from(event));
            }
            Change::Resumed { .. } => {
                waits.push(Interval::new("blocked", None, Some(event.into()), false));
            }
            _ => {}
        }
    }
    let current = ob.state == State::Blocked;
    if blocks.is_empty() && current {
        waits.push(Interval::new("blocked", None, None, false));
    }
    let last = blocks.keys().next_back().copied();
    for (id, at) in blocks {
        let start = Some(Endpoint { id, at });
        waits.push(Interval::new(
            "blocked",
            start,
            resumes.remove(&id),
            current && Some(id) == last,
        ));
    }
    waits
}
