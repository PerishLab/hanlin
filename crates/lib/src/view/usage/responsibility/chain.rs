use super::evidence::{Actor, Entry, Event, Evidence, Kind, Link};
use super::{Attempt, Endpoint, Interval};
use crate::model::{Delivery, Duty, Obligation, State};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Chain {
    pub original: u64,
    pub outcome: Outcome,
    #[serde(rename = "first_binding")]
    pub binding: Option<u64>,
    #[serde(rename = "observed_binding_transfers_at_least")]
    pub transfers: usize,
    pub delivery: Option<Handoff>,
    #[serde(rename = "first_result")]
    pub initial: Option<State>,
    #[serde(rename = "final_result")]
    pub last: Option<State>,
    pub continuations: Vec<Continuation>,
    #[serde(rename = "open_obligations")]
    pub pending: Vec<u64>,
    pub span: Span,
    pub obligations: Vec<Entry>,
    #[serde(rename = "assisting_obligations")]
    pub assistants: Vec<u64>,
    #[serde(rename = "assisting_posts")]
    pub assistance: Vec<u64>,
    #[serde(rename = "routine_reviews")]
    pub reviews: Vec<u64>,
    #[serde(rename = "root_actions")]
    pub actions: Actions,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Continuation {
    pub obligation: u64,
    pub predecessor: u64,
    pub correction: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Actions {
    pub resumes: Vec<u64>,
    pub reassignment: Option<bool>,
    pub correction: Option<bool>,
    #[serde(rename = "takeover")]
    pub substitution: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    #[serde(rename = "first_binding")]
    Original,
    Replacement,
    Unsettled,
    Failed,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Handoff {
    pub obligation: u64,
    pub seat: String,
    pub binding: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Span {
    #[serde(rename = "enrolled_at")]
    pub enrollment: Option<u64>,
    #[serde(rename = "first_observed_dispatch")]
    pub dispatch: Option<Event>,
    #[serde(rename = "first_observed_start")]
    pub start: Option<Event>,
    #[serde(rename = "last_required_verdict_at")]
    pub verdict: Option<u64>,
    #[serde(rename = "enrollment_to_verdict")]
    pub delivery: Interval,
    #[serde(rename = "verdict_lower_bound_obligation")]
    pub source: Option<u64>,
    #[serde(rename = "verdict_at_least")]
    pub bound: Option<u64>,
    #[serde(rename = "enrollment_to_verdict_at_least_ms")]
    pub elapsed: Option<u64>,
}

pub(super) fn build(evidence: &Evidence<'_>, root: &Obligation, members: &[&Obligation]) -> Chain {
    let obligations: Vec<_> = members.iter().map(|ob| evidence.obligation(ob)).collect();
    let original = &obligations[0];
    let attempts: Vec<_> = original.attempts().collect();
    let first = attempts
        .first()
        .map(|attempt| attempt.binding)
        .filter(|&first| candidate(evidence, root) == Some(first));
    let (leaves, authors) = crate::board::deliveries(root, members);
    let terminal = obligations
        .iter()
        .find(|ob| leaves.len() == 1 && leaves.contains(&ob.id));
    let unsettled = obligations
        .iter()
        .any(|ob| ob.open && ob.duty != Duty::Decide);
    let settled =
        terminal.filter(|ob| !unsettled && matches!(ob.state, State::Approved | State::Rejected));
    let delivery = settled
        .filter(|ob| ob.state == State::Approved)
        .and_then(|ob| {
            Some(Handoff {
                obligation: ob.id,
                seat: ob.seat.clone(),
                binding: ob.submission?,
            })
        });
    let outcome = match (&delivery, settled) {
        _ if unsettled => Outcome::Unsettled,
        (_, Some(ob)) if ob.state == State::Rejected => Outcome::Failed,
        (Some(delivery), _) if Some(delivery.binding) == first => Outcome::Original,
        (Some(delivery), _)
            if attempts
                .iter()
                .any(|attempt| attempt.binding != delivery.binding) =>
        {
            Outcome::Replacement
        }
        _ => Outcome::Unknown,
    };

    let continuations: Vec<_> = obligations
        .iter()
        .filter_map(|ob| {
            let predecessor = ob.continues?;
            let prior = obligations.iter().find(|prior| prior.id == predecessor)?;
            Some(Continuation {
                obligation: ob.id,
                predecessor,
                correction: prior.state == State::Approved,
            })
        })
        .collect();
    let mut assistance: BTreeSet<_> = resumes(&obligations, Actor::Worker).into_iter().collect();
    assistance.extend(members.iter().filter_map(|ob| {
        let post = evidence.posts.get(&ob.post?)?;
        let submitted = ob.author.is_some() && ob.author == post.binding && post.author == ob.seat;
        (ob.investigation.is_some() && submitted).then_some(post.sequence)
    }));
    Chain {
        original: root.id,
        outcome,
        binding: first,
        transfers: attempts.len().saturating_sub(1),
        delivery,
        initial: result(original),
        last: settled.and_then(result),
        pending: obligations
            .iter()
            .filter(|ob| ob.open)
            .map(|ob| ob.id)
            .collect(),
        span: span(original, &obligations, settled.is_some()),
        assistants: obligations
            .iter()
            .filter(|ob| ob.investigation.is_some() || auxiliary(ob, root, &authors))
            .map(|ob| ob.id)
            .collect(),
        assistance: assistance.into_iter().collect(),
        reviews: obligations
            .iter()
            .filter(|ob| ob.duty == Duty::Verify)
            .map(|ob| ob.id)
            .collect(),
        actions: Actions {
            resumes: resumes(&obligations, Actor::Coordinator),
            reassignment: None,
            correction: continuations
                .iter()
                .any(|step| step.correction)
                .then_some(true),
            substitution: None,
        },
        continuations,
        obligations,
    }
}

fn candidate(evidence: &Evidence<'_>, root: &Obligation) -> Option<u64> {
    let seat = evidence.form.seats.get(&root.seat)?;
    let ids = seat.history.iter().map(|binding| binding.id);
    ids.clone()
        .filter(|&id| id < root.id)
        .max()
        .or_else(|| ids.filter(|&id| id > root.id).min())
}

fn result(ob: &Entry) -> Option<State> {
    matches!(ob.state, State::Approved | State::Rejected).then_some(ob.state)
}

fn auxiliary(ob: &Entry, root: &Obligation, authors: &BTreeSet<u64>) -> bool {
    if ob.seat == root.seat || authors.contains(&ob.id) {
        return false;
    }
    matches!(ob.duty, Duty::Implement | Duty::Repair) && ob.worked()
}

fn span(root: &Entry, obligations: &[Entry], settled: bool) -> Span {
    let events = root.attempts().flat_map(|attempt| {
        attempt
            .observations
            .iter()
            .map(move |obs| (attempt.binding, obs))
    });
    let first = |predicate: fn(&super::Receipt) -> bool| {
        events
            .clone()
            .filter(|(_, obs)| predicate(obs))
            .min_by_key(|(_, obs)| obs.id)
            .map(|(binding, obs)| Event {
                binding,
                observation: obs.id,
                at: obs.at,
            })
    };
    let required = obligations
        .iter()
        .filter(|ob| matches!(ob.duty, Duty::Implement | Duty::Repair | Duty::Verify))
        .filter(|ob| matches!(ob.state, State::Approved | State::Rejected));
    let bound = settled
        .then(|| {
            required
                .clone()
                .filter_map(|ob| Some((ob.created?, ob.id)))
                .max()
        })
        .flatten();
    let (bound, source) = bound.unzip();
    let open = obligations
        .iter()
        .any(|ob| ob.duty != Duty::Decide && (ob.open || ob.state == State::Submitted));
    let verdict = (settled && !open && required.clone().all(|ob| ob.timeline.verdict.is_some()))
        .then(|| {
            required
                .filter_map(|ob| ob.timeline.verdict)
                .max_by_key(|e| e.id)
        })
        .flatten();
    Span {
        enrollment: root.created,
        dispatch: first(|obs| obs.kind == Kind::Dispatch),
        start: first(|obs| obs.delivery == Delivery::Started),
        verdict: verdict.and_then(|e| e.at),
        delivery: Interval::new(
            "enrollment_to_verdict",
            Some(Endpoint {
                id: root.id,
                at: root.created,
            }),
            verdict,
            open,
        ),
        source,
        bound,
        elapsed: bound
            .zip(root.created)
            .and_then(|(verdict, enrolled)| verdict.checked_sub(enrolled))
            .filter(|elapsed| *elapsed > 0),
    }
}

fn resumes(obligations: &[Entry], actor: Actor) -> Vec<u64> {
    obligations
        .iter()
        .flat_map(|ob| &ob.posts)
        .filter(|post| post.actor == actor && post.link == Link::Resume)
        .map(|post| post.sequence)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

impl Entry {
    pub(super) fn attempts(&self) -> impl Iterator<Item = &Attempt> + Clone {
        self.attempts
            .iter()
            .filter(|attempt| self.submission.is_none_or(|id| attempt.binding <= id))
    }

    pub(super) fn worked(&self) -> bool {
        self.attempts().any(|attempt| {
            attempt.submitted
                || attempt
                    .observations
                    .iter()
                    .any(|obs| matches!(obs.delivery, Delivery::Started | Delivery::Completed))
        })
    }
}
