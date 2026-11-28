use crate::adaptor::{Event, classify};
use crate::board::Task;
use crate::engine::Assign;
use crate::error::{Fault, Outcome};
use crate::model::{Binding, Delivery, Duty, Lifecycle, Obligation, Post, State, Status};
use crate::store::Store;
use std::collections::BTreeMap;

pub struct Frame {
    pub closed: bool,
    pub pending: Vec<Obligation>,
    pub posts: Vec<Post>,
    pub bindings: BTreeMap<String, Binding>,
    pub currents: BTreeMap<String, Option<u64>>,
    pub total: usize,
    pub latest: u64,
}

pub fn promote(store: &mut Store, formation: &str) -> Outcome<()> {
    let verifier = store
        .ledger
        .formations
        .get(formation)
        .is_some_and(|f| f.seats.contains_key("verifier"));
    if !verifier {
        return Ok(());
    }
    let waiting =
        store.ledger.obligations.values().any(|o| {
            o.formation == formation && o.duty != Duty::Verify && o.state == State::Pending
        });
    if waiting {
        return Ok(());
    }
    let ready: Vec<Obligation> = store
        .ledger
        .obligations
        .values()
        .filter(|o| promotable(o, formation, store))
        .cloned()
        .collect();
    for sub in ready {
        store.assign(Task {
            formation: formation.to_owned(),
            seat: "verifier".to_owned(),
            duty: Duty::Verify,
            summary: format!(
                "Independently verify obligation #{} ({})",
                sub.id, sub.summary
            ),
            post: sub.post,
            artifact: sub.artifact,
            against: Some(sub.id),
        })?;
    }
    Ok(())
}

fn promotable(ob: &Obligation, formation: &str, store: &Store) -> bool {
    if ob.formation != formation || ob.state != State::Submitted {
        return false;
    }
    if ob.duty == Duty::Verify {
        return false;
    }
    !store
        .ledger
        .obligations
        .values()
        .any(|other| other.against == Some(ob.id))
}

pub fn provision(store: &mut Store, formation: &str, template: &str) -> Outcome<()> {
    let seats: Vec<String> = store
        .ledger
        .obligations
        .values()
        .filter(|o| o.formation == formation && o.state == State::Pending)
        .map(|o| o.seat.clone())
        .collect();
    for seat in seats {
        let vacant = store
            .ledger
            .formations
            .get(formation)
            .and_then(|f| f.seats.get(&seat))
            .is_some_and(|s| s.current.is_none());
        if vacant {
            let tag = store.allocate();
            store.bind(Assign {
                formation: formation.to_owned(),
                seat: seat.clone(),
                worker: format!("{seat}-{tag}"),
                role: None,
                template: template.to_owned(),
                pin: None,
                entry: "resident".to_owned(),
                confirmed: None,
                session: None,
            })?;
        }
    }
    Ok(())
}

pub fn snapshot(store: &Store, formation: &str) -> Outcome<Frame> {
    let Some(form) = store.ledger.formations.get(formation) else {
        return Ok(empty());
    };
    if form.status == Status::Closed {
        return Ok(empty());
    }
    let total = store
        .ledger
        .obligations
        .values()
        .filter(|o| o.formation == formation)
        .count();
    let pending = store
        .ledger
        .obligations
        .values()
        .filter(|o| o.formation == formation && o.state == State::Pending)
        .cloned()
        .collect();
    let posts: Vec<Post> = store
        .ledger
        .posts
        .iter()
        .filter(|p| p.formation == formation)
        .cloned()
        .collect();
    let latest = posts.last().map_or(0, |p| p.sequence);
    let mut bindings = BTreeMap::new();
    let mut currents = BTreeMap::new();
    for (name, seat) in &form.seats {
        currents.insert(name.clone(), seat.current);
        if let Some(cur) = seat.current
            && let Some(b) = seat.history.iter().find(|x| active(x, cur))
        {
            bindings.insert(name.clone(), b.clone());
        }
    }
    Ok(Frame {
        closed: false,
        pending,
        posts,
        bindings,
        currents,
        total,
        latest,
    })
}

fn active(item: &Binding, cur: u64) -> bool {
    item.id == cur && item.lifecycle == Lifecycle::Active
}

fn empty() -> Frame {
    Frame {
        closed: true,
        pending: Vec::new(),
        posts: Vec::new(),
        bindings: BTreeMap::new(),
        currents: BTreeMap::new(),
        total: 0,
        latest: 0,
    }
}

pub fn fresh(post: &Post, seat: &str, steered: u64) -> bool {
    if post.sequence <= steered || post.author == seat {
        return false;
    }
    post.mentions.iter().any(|m| m == seat)
}

pub fn failure(err: &Fault) -> (Delivery, String) {
    match classify(err.to_string()) {
        Event::Limited(d) => (Delivery::Limited, d),
        Event::Auth(d) => (Delivery::Auth, d),
        Event::Failed(d) | Event::Unknown(d) => (Delivery::Failed, d),
        Event::Accepted(_) | Event::Completed | Event::Closed => {
            (Delivery::Failed, err.to_string())
        }
    }
}
