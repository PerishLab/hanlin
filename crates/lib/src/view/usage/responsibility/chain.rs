use super::evidence::{Actor, Entry, Event, Evidence, Kind, Link};
use crate::model::{Delivery, Duty, Obligation, State};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Chain {
    pub original: u64,
    pub outcome: Outcome,
    #[serde(rename = "first_binding")]
    pub binding: Option<u64>,
    #[serde(rename = "observed_binding_transfers_at_least")]
    pub transfers: usize,
    pub delivery: Option<Handoff>,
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
    let (terminal, authors) = route(&obligations);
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

    Chain {
        original: root.id,
        outcome,
        binding: first,
        transfers: attempts.len().saturating_sub(1),
        delivery,
        span: span(original, &obligations, settled.is_some()),
        assistants: obligations
            .iter()
            .filter(|ob| ob.seat != root.seat && matches!(ob.duty, Duty::Implement | Duty::Repair))
            .filter(|ob| !authors.contains(&ob.id))
            .filter(|ob| ob.worked())
            .map(|ob| ob.id)
            .collect(),
        assistance: resumes(&obligations, Actor::Worker),
        reviews: obligations
            .iter()
            .filter(|ob| ob.duty == Duty::Verify)
            .map(|ob| ob.id)
            .collect(),
        actions: Actions {
            resumes: resumes(&obligations, Actor::Coordinator),
            reassignment: None,
            correction: None,
            substitution: None,
        },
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

fn route(obligations: &[Entry]) -> (Option<&Entry>, BTreeSet<u64>) {
    let root = &obligations[0];
    let mut author = BTreeMap::from([(root.id, root.id)]);
    let mut candidates = BTreeMap::from([(root.id, root)]);
    let mut attempts = BTreeSet::from([root.id]);
    for ob in &obligations[1..] {
        let Some(parent) = ob.against.and_then(|id| author.get(&id).copied()) else {
            continue;
        };
        match ob.duty {
            Duty::Verify => {
                author.insert(ob.id, parent);
            }
            Duty::Repair => {
                author.insert(ob.id, ob.id);
                attempts.insert(ob.id);
                candidates.remove(&parent);
                candidates.insert(ob.id, ob);
            }
            Duty::Implement | Duty::Decide => {}
        }
    }
    let terminal = (candidates.len() == 1)
        .then(|| candidates.into_values().next())
        .flatten();
    (terminal, attempts)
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
    let bound = settled
        .then(|| {
            obligations
                .iter()
                .filter(|ob| matches!(ob.duty, Duty::Implement | Duty::Repair | Duty::Verify))
                .filter(|ob| matches!(ob.state, State::Approved | State::Rejected))
                .filter_map(|ob| Some((ob.created?, ob.id)))
                .max()
        })
        .flatten();
    let (bound, source) = bound.unzip();
    Span {
        enrollment: root.created,
        dispatch: first(|obs| obs.kind == Kind::Dispatch),
        start: first(|obs| obs.delivery == Delivery::Started),
        verdict: None,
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
