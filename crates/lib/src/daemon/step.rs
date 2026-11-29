use super::Config;
use crate::adaptor::{Event, classify};
use crate::board::Task;
use crate::engine::Assign;
use crate::error::{Fault, Outcome};
use crate::model::{
    Binding, Delivery, Duty, Lifecycle, Obligation, Post, Seat, State, Status, Tier,
};
use crate::store::Store;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

pub struct Frame {
    pub closed: bool,
    pub pending: Vec<Obligation>,
    pub posts: Vec<Post>,
    pub bindings: BTreeMap<String, Binding>,
    pub currents: BTreeMap<String, Option<u64>>,
    pub delivered: BTreeMap<String, BTreeSet<u64>>,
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
    if !matches!(ob.duty, Duty::Implement | Duty::Repair) {
        return false;
    }
    !store
        .ledger
        .obligations
        .values()
        .any(|other| other.against == Some(ob.id))
}

pub fn provision(store: &mut Store, cfg: &Config) -> Outcome<()> {
    let seats: Vec<String> = store
        .ledger
        .obligations
        .values()
        .filter(|o| o.formation == cfg.formation && o.state == State::Pending)
        .map(|o| o.seat.clone())
        .collect();
    for seat in seats {
        let spec = store
            .ledger
            .formations
            .get(&cfg.formation)
            .and_then(|f| f.seats.get(&seat))
            .filter(|s| s.current.is_none())
            .map(|s| target(store, cfg, s));
        if let Some((template, tier, cwd)) = spec {
            let tag = store.allocate();
            store.bind(Assign {
                formation: cfg.formation.clone(),
                seat: seat.clone(),
                worker: format!("{seat}-{tag}"),
                role: None,
                template,
                tier: Some(tier),
                pin: None,
                entry: "resident".to_owned(),
                confirmed: None,
                session: None,
                cwd: Some(cwd),
                distinct: false,
            })?;
        }
    }
    Ok(())
}

fn target(store: &Store, cfg: &Config, slot: &Seat) -> (String, Tier, PathBuf) {
    if slot.name == "verifier" || slot.role == "verifier" {
        let origin = verifysource(store, cfg, &slot.name);
        let tpl = origin
            .and_then(|s| s.template.as_deref())
            .or(slot.template.as_deref())
            .unwrap_or(&cfg.template)
            .to_owned();
        let tier = origin
            .and_then(|s| s.tier)
            .or(slot.tier)
            .unwrap_or(cfg.tier);
        let cwd = origin
            .and_then(|s| s.cwd.clone())
            .or_else(|| slot.cwd.clone())
            .unwrap_or_else(|| cfg.cwd.clone());
        return (tpl, tier, cwd);
    }
    let tpl = slot.template.as_deref().unwrap_or(&cfg.template).to_owned();
    let tier = slot.tier.unwrap_or(cfg.tier);
    let cwd = slot.cwd.clone().unwrap_or_else(|| cfg.cwd.clone());
    (tpl, tier, cwd)
}

fn verifysource<'a>(store: &'a Store, cfg: &Config, seat: &str) -> Option<&'a Seat> {
    let ob = store.ledger.obligations.values().find(|o| {
        if o.formation != cfg.formation || o.seat != seat {
            return false;
        }
        o.duty == Duty::Verify && o.state == State::Pending
    })?;
    let against = store.ledger.obligations.get(&ob.against?)?;
    store
        .ledger
        .formations
        .get(&cfg.formation)?
        .seats
        .get(&against.seat)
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
        pending,
        posts,
        bindings,
        currents,
        delivered,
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
        delivered: BTreeMap::new(),
        latest: 0,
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
        Event::Failed(d) | Event::Unknown(d) => (Delivery::Failed, d),
        Event::Accepted(_) | Event::Completed | Event::Closed => {
            (Delivery::Failed, err.to_string())
        }
    }
}

impl Store {
    pub(super) fn firstpending(
        &self,
        formation: &str,
        seat: &str,
        ids: &[u64],
    ) -> Option<Obligation> {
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
        for id in &binding.inflight {
            if let Some(ob) = self.ledger.obligations.get(id)
                && ob.state == State::Pending
            {
                return Some(ob.clone());
            }
        }
        None
    }

    pub(super) fn origintarget(
        &self,
        formation: &str,
        id: u64,
    ) -> Option<(String, Option<PathBuf>)> {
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
