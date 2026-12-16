mod verification;
use super::Runner;
use super::prompt::Brief;
use crate::adaptor::{Event, classify};
use crate::error::{Fault, Outcome};
use crate::model::{Binding, Decision, Delivery, Lifecycle, Obligation, Post, State, Status};
use crate::store::Store;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
pub(super) use verification::readyvseats;
pub use verification::{lift, promote};

pub struct Frame {
    pub closed: bool,
    pub held: bool,
    pub pending: Vec<Obligation>,
    pub posts: Vec<Post>,
    pub(super) recipients: BTreeMap<u64, crate::engine::assist::Recipient>,
    pub bindings: BTreeMap<String, Binding>,
    pub currents: BTreeMap<String, Option<u64>>,
    pub delivered: BTreeMap<String, BTreeSet<u64>>,
    pub latest: u64,
    pub(super) decision: Decision,
}

impl Runner {
    pub(super) fn claim(&mut self, seat: &str, pair: (u64, u64)) -> Outcome<Option<Brief>> {
        let mut context = None;
        self.update(|s, form| {
            if s.dispatchable(form, seat, pair) {
                context = Some(s.register(form, seat, pair)?);
            }
            Ok(())
        })?;
        Ok(context)
    }

    pub(super) fn closed(&mut self) -> Outcome<bool> {
        let closed = Store::query(&self.cfg.home, |s| Ok(s.closed(&self.cfg.formation)))?;
        if closed {
            self.shutdown();
        }
        Ok(closed)
    }

    pub(super) fn update(
        &mut self,
        apply: impl FnOnce(&mut Store, &str) -> Outcome<()>,
    ) -> Outcome<bool> {
        let form = &self.cfg.formation;
        let open = Store::mutate(&self.cfg.home, |s| {
            if s.closed(form) {
                return Ok(false);
            }
            apply(s, form)?;
            Ok(true)
        })?;
        if !open {
            self.shutdown();
        }
        Ok(open)
    }
}

pub fn snapshot(store: &Store, formation: &str) -> Outcome<Frame> {
    let Some(form) = store.ledger.formations.get(formation) else {
        return Ok(empty());
    };
    if form.status == Status::Closed {
        return Ok(empty());
    }
    let pending = store
        .ledger
        .obligations
        .values()
        .filter(|o| o.formation == formation && o.state == State::Pending)
        .cloned()
        .collect();
    let held =
        store.ledger.obligations.values().any(|ob| {
            ob.formation == formation && ob.state == State::Blocked && ob.refusal.is_none()
        });
    let posts: Vec<Post> = store
        .ledger
        .posts
        .iter()
        .filter(|p| p.formation == formation)
        .cloned()
        .collect();
    let latest = posts.last().map_or(0, |p| p.sequence);
    let recipients = posts
        .iter()
        .filter_map(|post| store.recipient(post).map(|parent| (post.sequence, parent)))
        .collect();
    let mut bindings = BTreeMap::new();
    let mut currents = BTreeMap::new();
    let mut delivered = BTreeMap::new();
    for (name, seat) in &form.seats {
        currents.insert(name.clone(), seat.current);
        delivered.insert(name.clone(), seat.delivered.clone());
        if let Some(cur) = seat.current
            && let Some(b) = seat.history.iter().find(|x| active(x, cur))
        {
            bindings.insert(name.clone(), b.clone());
        }
    }
    Ok(Frame {
        closed: false,
        held,
        pending,
        posts,
        recipients,
        bindings,
        currents,
        delivered,
        latest,
        decision: store.decision(formation)?,
    })
}

fn active(item: &Binding, cur: u64) -> bool {
    item.id == cur && item.lifecycle == Lifecycle::Active
}

fn empty() -> Frame {
    Frame {
        closed: true,
        held: false,
        pending: Vec::new(),
        posts: Vec::new(),
        recipients: BTreeMap::new(),
        bindings: BTreeMap::new(),
        currents: BTreeMap::new(),
        delivered: BTreeMap::new(),
        latest: 0,
        decision: Decision::default(),
    }
}

pub fn fresh(post: &Post, seat: &str, watermark: u64, steered: &BTreeSet<u64>) -> bool {
    if steered.contains(&post.sequence) {
        return false;
    }
    if !post.reply && (post.author == seat || post.sequence <= watermark) {
        return false;
    }
    post.mentions.iter().any(|m| m == seat)
}

pub fn failure(err: &Fault) -> (Delivery, String) {
    match classify(err.to_string()) {
        Event::Limited(d) => (Delivery::Limited, d),
        Event::Auth(d) => (Delivery::Auth, d),
        Event::Policy(d) => (Delivery::Policy, d),
        Event::Failed(d) | Event::Unknown(d) => (Delivery::Failed, d),
        Event::Accepted(_)
        | Event::Started(_)
        | Event::Completed(_)
        | Event::Exhausted(..)
        | Event::Closed => (Delivery::Failed, err.to_string()),
    }
}

impl Store {
    pub(super) fn dispatchable(&self, formation: &str, seat: &str, pair: (u64, u64)) -> bool {
        self.verify(formation, seat, pair.0).is_ok()
            && self.ledger.obligations.get(&pair.1).is_some_and(|ob| {
                ob.formation == formation && ob.seat == seat && ob.state == State::Pending
            })
    }

    pub(super) fn closed(&self, formation: &str) -> bool {
        self.ledger
            .formations
            .get(formation)
            .is_some_and(|form| form.status == Status::Closed)
    }

    pub(super) fn unsettled(&self, obligation: Option<u64>) -> Option<u64> {
        obligation.filter(|id| {
            self.ledger
                .obligations
                .get(id)
                .is_some_and(|ob| matches!(ob.state, State::Pending | State::Blocked))
        })
    }

    pub(super) fn earliest(&self, formation: &str, seat: &str, ids: &[u64]) -> Option<Obligation> {
        for id in ids {
            if let Some(ob) = self.ledger.obligations.get(id)
                && ob.state == State::Pending
            {
                return Some(ob.clone());
            }
        }
        let slot = self.ledger.formations.get(formation)?.seats.get(seat)?;
        let bid = slot.current?;
        let binding = slot.history.iter().find(|b| b.id == bid)?;
        for id in &binding.outstanding {
            if let Some(ob) = self.ledger.obligations.get(id)
                && ob.state == State::Pending
            {
                return Some(ob.clone());
            }
        }
        None
    }

    pub(super) fn provenance(&self, formation: &str, id: u64) -> Option<(String, Option<PathBuf>)> {
        let ob = self.ledger.obligations.get(&id)?;
        let seat = self.ledger.formations.get(formation)?.seats.get(&ob.seat)?;
        let hist = ob
            .author
            .and_then(|bid| seat.history.iter().find(|b| b.id == bid));
        Some((
            ob.seat.clone(),
            hist.and_then(|b| b.snapshot.cwd.clone())
                .or_else(|| seat.cwd.clone()),
        ))
    }
}
