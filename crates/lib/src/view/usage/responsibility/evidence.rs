use crate::model::{
    Binding, Delivery, Disposition, Duty, Formation, Ledger, Lifecycle, Obligation, Observation,
    Post, Relief, State,
};
use serde::Serialize;
use std::collections::BTreeMap;

pub(super) struct Evidence<'a> {
    pub form: &'a Formation,
    pub posts: BTreeMap<u64, &'a Post>,
    index: BTreeMap<u64, &'a Post>,
    observations: BTreeMap<u64, Vec<&'a Observation>>,
    reroutes: BTreeMap<u64, Vec<Reroute>>,
    reliefs: BTreeMap<u64, &'a Relief>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Entry {
    pub id: u64,
    pub seat: String,
    pub duty: Duty,
    pub state: State,
    pub against: Option<u64>,
    #[serde(rename = "investigation_of", skip_serializing_if = "Option::is_none")]
    pub investigation: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continues: Option<u64>,
    pub created: Option<u64>,
    pub open: bool,
    #[serde(rename = "active_binding")]
    pub active: Option<u64>,
    #[serde(rename = "submission_binding")]
    pub submission: Option<u64>,
    #[serde(rename = "judgment_binding", skip_serializing_if = "Option::is_none")]
    pub judge: Option<u64>,
    pub attempts: Vec<Attempt>,
    pub posts: Vec<Signal>,
    #[serde(rename = "automatic_reroutes")]
    pub reroutes: Vec<Reroute>,
    #[serde(rename = "relief", skip_serializing_if = "Option::is_none")]
    pub basis: Option<Basis>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Basis {
    pub id: u64,
    pub substitute: u64,
    pub formation: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Attempt {
    pub binding: u64,
    pub lifecycle: Lifecycle,
    pub submitted: bool,
    pub observations: Vec<Receipt>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Receipt {
    pub id: u64,
    pub delivery: Delivery,
    pub at: Option<u64>,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Dispatch,
    Reminder,
    #[serde(rename = "busy_append")]
    Append,
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Event {
    pub observation: u64,
    pub binding: u64,
    pub at: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Reroute {
    pub audit: u64,
    #[serde(rename = "previous_binding")]
    pub previous: u64,
    #[serde(rename = "next_binding")]
    pub next: u64,
    pub observation: u64,
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Signal {
    pub id: u64,
    pub sequence: u64,
    pub actor: Actor,
    pub seat: Option<String>,
    pub binding: Option<u64>,
    pub link: Link,
    #[serde(rename = "reply_request")]
    pub reply: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Actor {
    #[serde(rename = "root_seat")]
    Coordinator,
    #[serde(rename = "child_seat")]
    Worker,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    Reference,
    #[serde(rename = "prior_reference")]
    Prior,
    Resume,
    #[serde(rename = "reply_request")]
    Request,
    Unlinked,
}

impl<'a> Evidence<'a> {
    pub fn new(book: &'a Ledger, form: &'a Formation) -> Self {
        let posts: BTreeMap<_, _> = book
            .posts
            .iter()
            .filter(|post| post.formation == form.id)
            .map(|post| (post.sequence, post))
            .collect();
        let index = posts.values().map(|post| (post.id, *post)).collect();
        let reliefs = book
            .reliefs
            .iter()
            .filter(|item| item.formation == form.id)
            .map(|item| (item.obligation, item))
            .collect();
        let mut observations: BTreeMap<u64, Vec<&Observation>> = BTreeMap::new();
        let mut receipts = BTreeMap::new();
        for obs in book
            .observations
            .iter()
            .filter(|obs| obs.formation == form.id)
        {
            let Some(ob) = obs.obligation.and_then(|id| book.obligations.get(&id)) else {
                continue;
            };
            if ob.formation != form.id || ob.seat != obs.seat {
                continue;
            }
            if ob.id.max(obs.binding) >= obs.id || binding(form, &ob.seat, obs.binding).is_none() {
                continue;
            }
            if let std::collections::btree_map::Entry::Vacant(item) = receipts.entry(obs.id) {
                observations.entry(ob.id).or_default().push(obs);
                item.insert(obs);
            }
        }
        let mut reroutes: BTreeMap<u64, Vec<Reroute>> = BTreeMap::new();
        for audit in book
            .supply
            .iter()
            .filter(|item| item.formation == form.id && item.kind == Disposition::Rerouted)
        {
            let Some(obs) = audit.observation.and_then(|id| receipts.get(&id)) else {
                continue;
            };
            let Some(obligation) = obs.obligation else {
                continue;
            };
            if obs.seat != audit.seat || audit.previous != Some(obs.binding) {
                continue;
            }
            if obs.id >= audit.binding || binding(form, &audit.seat, audit.binding).is_none() {
                continue;
            }
            reroutes.entry(obligation).or_default().push(Reroute {
                audit: audit.id,
                previous: obs.binding,
                next: audit.binding,
                observation: obs.id,
                at: audit.at,
            });
        }
        Self {
            form,
            posts,
            index,
            observations,
            reroutes,
            reliefs,
        }
    }

    pub fn obligation(&self, ob: &Obligation) -> Entry {
        let active = self
            .form
            .seats
            .get(&ob.seat)
            .and_then(|seat| seat.current)
            .filter(|&id| {
                binding(self.form, &ob.seat, id).is_some_and(|b| b.lifecycle == Lifecycle::Active)
            });
        let submission = ob
            .author
            .filter(|_| ob.artifact.is_some())
            .and_then(|id| binding(self.form, &ob.seat, id))
            .filter(|b| ob.worker.as_ref().is_none_or(|worker| worker == &b.worker));
        let mut attempts = BTreeMap::new();
        if let Some(b) = submission {
            attempts.insert(b.id, attempt(b, true));
        }
        let judge = ob
            .judged
            .and_then(|id| binding(self.form, &ob.seat, id))
            .map(|b| b.id);
        for obs in self.observations.get(&ob.id).into_iter().flatten() {
            if let Some(b) = binding(self.form, &ob.seat, obs.binding) {
                attempts
                    .entry(b.id)
                    .or_insert_with(|| attempt(b, false))
                    .observations
                    .push(Receipt::from(*obs));
            }
        }
        for attempt in attempts.values_mut() {
            attempt.observations.sort_by_key(|obs| obs.id);
        }
        Entry {
            id: ob.id,
            seat: ob.seat.clone(),
            duty: ob.duty,
            state: ob.state,
            against: ob.against,
            investigation: ob.investigation,
            continues: ob.continuation.as_ref().map(|link| link.predecessor),
            created: ob.created,
            open: super::open(ob),
            active,
            submission: submission.map(|b| b.id),
            judge,
            attempts: attempts.into_values().collect(),
            posts: self.references(ob),
            reroutes: self.reroutes.get(&ob.id).cloned().unwrap_or_default(),
            basis: self.reliefs.get(&ob.id).map(|item| Basis {
                id: item.id,
                substitute: item.substitute,
                formation: item.other.clone(),
                reason: item.reason.clone(),
            }),
        }
    }

    fn references(&self, ob: &Obligation) -> Vec<Signal> {
        let mut posts = BTreeMap::new();
        for (seq, link) in [
            (ob.post, Link::Reference),
            (ob.prior, Link::Prior),
            (ob.resume, Link::Resume),
        ] {
            if let Some(post) = seq.and_then(|seq| self.posts.get(&seq)) {
                posts.insert(post.sequence, self.post(post, link));
            }
        }
        if ob.duty == Duty::Decide
            && let Some((_, post)) = self.index.range(..ob.id).next_back()
            && post.reply
            && crate::board::targets(&post.mentions)
                .iter()
                .enumerate()
                .any(|(i, seat)| {
                    seat == &ob.seat && post.id.checked_add(i as u64 + 1) == Some(ob.id)
                })
        {
            posts.insert(post.sequence, self.post(post, Link::Request));
        }
        posts.into_values().collect()
    }

    pub fn post(&self, post: &Post, link: Link) -> Signal {
        let binding = post
            .binding
            .filter(|&id| binding(self.form, &post.author, id).is_some());
        let actor = match (post.author.as_str(), post.binding, binding) {
            ("coordinator", None, _) => Actor::Coordinator,
            (_, _, Some(_)) => Actor::Worker,
            _ => Actor::Unknown,
        };
        Signal {
            id: post.id,
            sequence: post.sequence,
            actor,
            seat: (actor != Actor::Unknown).then(|| post.author.clone()),
            binding,
            link,
            reply: post.reply,
        }
    }
}

impl From<&Observation> for Receipt {
    fn from(obs: &Observation) -> Self {
        let kind = match obs.detail.as_str() {
            "dispatched" => Kind::Dispatch,
            "reminder" => Kind::Reminder,
            "busy_append" => Kind::Append,
            _ => Kind::Other,
        };
        Self {
            id: obs.id,
            at: obs.at,
            delivery: obs.delivery,
            kind,
        }
    }
}

fn attempt(binding: &Binding, submitted: bool) -> Attempt {
    Attempt {
        binding: binding.id,
        lifecycle: binding.lifecycle,
        submitted,
        observations: Vec::new(),
    }
}

fn binding<'a>(form: &'a Formation, seat: &str, id: u64) -> Option<&'a Binding> {
    form.seats.get(seat)?.history.iter().find(|b| b.id == id)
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
