mod detail;
mod entry;
pub mod evaluation;
mod format;
pub(crate) mod hash;
pub mod mount;
mod root;
mod text;
mod token;
mod usage;

use crate::engine;
use crate::error::{Class, Fault, Outcome};
use crate::model::{
    Activity, Binding, Delivery, Duty, Formation, Lifecycle, Obligation, Observation, Origin, Slot,
    State, Status, View, epoch,
};
use crate::store::Store;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
pub use usage::responsibility;
pub use usage::{Accounting, Billing, Card, Probe, Report, instant};

pub struct Waiter<'a> {
    pub home: &'a Path,
    pub formation: &'a str,
    pub since: u64,
    pub timeout: u64,
    pub settled: bool,
}

impl Store {
    pub fn formations(&self, origin: Option<&Origin>) -> Vec<Formation> {
        self.ledger
            .formations
            .values()
            .filter(|form| origin.is_none_or(|source| form.origin.as_ref() == Some(source)))
            .cloned()
            .collect()
    }

    pub fn observe(&mut self, item: Observation) -> Outcome<Observation> {
        self.timestamp(item, SystemTime::now())
    }

    pub fn timestamp(&mut self, item: Observation, observed: SystemTime) -> Outcome<Observation> {
        self.record(item, observed, false)
    }

    pub(crate) fn record(
        &mut self,
        mut item: Observation,
        observed: SystemTime,
        continuing: bool,
    ) -> Outcome<Observation> {
        let pending = item.obligation.filter(|id| {
            self.ledger.obligations.get(id).is_some_and(|ob| {
                ob.formation == item.formation && ob.seat == item.seat && ob.state == State::Pending
            })
        });
        let id = self.allocate();
        let slot = self.slot(&item.formation, &item.seat)?;
        let current = slot.current == Some(item.binding);
        let Some(entry) = slot.history.iter_mut().find(|b| b.id == item.binding) else {
            return Err(Fault::new(Class::Missing, "unknown binding"));
        };
        let active = current && entry.lifecycle == Lifecycle::Active;
        entry.activity = match item.delivery {
            Delivery::Started if active => Activity::Running,
            Delivery::Queued if active && entry.activity == Activity::Idle => Activity::Waiting,
            Delivery::Completed if active && continuing => Activity::Waiting,
            Delivery::Completed => Activity::Idle,
            Delivery::Started | Delivery::Queued | Delivery::Accepted => entry.activity,
            Delivery::Limited | Delivery::Auth | Delivery::Policy => Activity::Waiting,
            Delivery::Unknown | Delivery::Failed => Activity::Unknown,
        };
        match item.delivery {
            Delivery::Started | Delivery::Queued if active => {
                if let Some(oid) = pending {
                    entry.outstanding.insert(oid);
                    entry.flights.entry(oid).or_insert(id);
                }
            }
            Delivery::Completed if !continuing => {
                entry.outstanding.clear();
                entry.flights.clear();
            }
            _ => {}
        }
        if active && item.delivery == Delivery::Started {
            let ob = pending.and_then(|id| self.ledger.obligations.get_mut(&id));
            if let Some(timing) = ob.and_then(|ob| ob.timing.as_mut()) {
                timing.started.get_or_insert(observed);
            }
        }
        item.id = id;
        if item.at.is_none() {
            item.at = observed
                .duration_since(UNIX_EPOCH)
                .ok()
                .and_then(|d| u64::try_from(d.as_millis()).ok());
        }
        self.ledger.observations.push(item.clone());
        Ok(item)
    }

    pub fn inspect(&self, formation: &str) -> Outcome<View> {
        let form = self
            .ledger
            .formations
            .get(formation)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown formation"))?;
        let seats = form
            .seats
            .values()
            .map(|s| {
                let active = s
                    .current
                    .and_then(|id| s.history.iter().find(|b| b.id == id))
                    .cloned();
                Slot {
                    seat: s.name.clone(),
                    role: s.role.clone(),
                    active,
                    verification: form.verification(s),
                }
            })
            .collect();
        let waiting: Vec<Obligation> = self
            .ledger
            .obligations
            .values()
            .filter(|o| o.formation == formation && o.state == State::Pending)
            .cloned()
            .collect();
        let reviews: Vec<Obligation> = self
            .ledger
            .obligations
            .values()
            .filter(|o| {
                o.formation == formation && !matches!(o.state, State::Pending | State::Blocked)
            })
            .cloned()
            .collect();
        let blocked: Vec<Obligation> = self
            .ledger
            .obligations
            .values()
            .filter(|o| o.formation == formation && o.state == State::Blocked)
            .cloned()
            .collect();
        let awaiting = reviews
            .iter()
            .filter(|o| submitted(o) && engine::reviewer(form, o).is_none())
            .map(|o| o.id)
            .collect();
        let closable = waiting.is_empty() && blocked.is_empty() && !reviews.iter().any(submitted);
        let unknowns = self
            .ledger
            .observations
            .iter()
            .filter(|o| self.unresolved(form, o))
            .cloned()
            .collect();
        let mut reassignments: Vec<_> = self
            .ledger
            .reassignments
            .values()
            .filter(|receipt| receipt.plan.formation == formation)
            .cloned()
            .collect();
        for receipt in &mut reassignments {
            self.project(&mut receipt.plan);
        }
        reassignments.sort_by_key(|receipt| receipt.binding);
        let serving = self.serving(formation);
        let warning =
            Store::warning(formation, serving).filter(|_| form.status == Status::Open && !closable);
        Ok(View {
            revision: self.ledger.revision,
            formation: form.id.clone(),
            goal: form.goal.clone(),
            status: form.status,
            sequence: form.sequence,
            distinct: form.distinct,
            verification: form.verification,
            caller: form.caller.clone(),
            unavailable: None,
            origin: form.origin.clone(),
            seats,
            waiting,
            posts: self.ledger.signals(form, serving),
            escalations: self
                .ledger
                .escalations(form, serving, epoch(SystemTime::now())),
            blocked,
            reviews,
            awaiting,
            closable,
            serving,
            warning,
            unknowns,
            progress: self.ledger.progress(form, epoch(SystemTime::now())),
            supply: self
                .ledger
                .supply
                .iter()
                .filter(|event| event.formation == formation)
                .cloned()
                .collect(),
            reassignments,
        })
    }

    fn unresolved(&self, form: &Formation, obs: &Observation) -> bool {
        if obs.formation != form.id || !abnormal(obs.delivery) {
            return false;
        }
        let active = form
            .seats
            .get(&obs.seat)
            .is_some_and(|s| s.current == Some(obs.binding));
        if !active {
            return false;
        }
        match obs.obligation {
            None => true,
            Some(id) => self
                .ledger
                .obligations
                .get(&id)
                .is_some_and(|ob| matches!(ob.state, State::Pending | State::Blocked)),
        }
    }
}

fn submitted(ob: &Obligation) -> bool {
    ob.state == State::Submitted && matches!(ob.duty, Duty::Implement | Duty::Repair)
}

pub(crate) fn abnormal(delivery: Delivery) -> bool {
    matches!(
        delivery,
        Delivery::Unknown
            | Delivery::Failed
            | Delivery::Policy
            | Delivery::Limited
            | Delivery::Auth
    )
}

pub(crate) fn outstanding(binding: &Binding) -> bool {
    binding.activity == Activity::Waiting || !binding.outstanding.is_empty()
}

pub fn settled(view: &View) -> bool {
    if !view.unknowns.is_empty() {
        return true;
    }
    if !view.waiting.is_empty() || (view.reviews.is_empty() && view.blocked.is_empty()) {
        return false;
    }
    if view.seats.iter().any(|s| {
        s.active.as_ref().is_some_and(|b| {
            b.lifecycle == Lifecycle::Active && (b.activity == Activity::Running || outstanding(b))
        })
    }) {
        return false;
    }
    !view.reviews.iter().any(|o| {
        submitted(o)
            && !view.awaiting.contains(&o.id)
            && !view
                .blocked
                .iter()
                .any(|review| review.duty == Duty::Verify && review.against == Some(o.id))
    })
}

pub fn wait(home: &Path, formation: &str, since: u64, timeout: u64) -> Outcome<View> {
    block(&Waiter {
        home,
        formation,
        since,
        timeout,
        settled: false,
    })
}

pub fn block(spec: &Waiter<'_>) -> Outcome<View> {
    let start = Instant::now();
    let limit = Duration::from_secs(spec.timeout);
    loop {
        let view = Store::query(spec.home, |store| store.inspect(spec.formation))?;
        let fresh = spec.since == 0 || view.revision > spec.since;
        let ready = if spec.settled {
            fresh && settled(&view)
        } else {
            view.revision > spec.since
        };
        if ready {
            return Ok(view);
        }
        if start.elapsed() >= limit {
            return Err(Fault::new(
                Class::Timeout,
                "wait timed out before target state",
            ));
        }
        thread::sleep(Duration::from_millis(100));
    }
}
