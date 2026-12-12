use crate::model::{Delivery, Formation, Ledger, Lifecycle, Observation, Progress, State, Status};
use crate::view::abnormal;
use std::collections::BTreeMap;

#[derive(Default)]
struct Evidence<'a> {
    latest: Option<&'a Observation>,
    failure: Option<&'a Observation>,
    superseded: Option<&'a Observation>,
}

impl Ledger {
    pub(crate) fn progress(&self, form: &Formation, now: Option<u64>) -> Vec<Progress> {
        let mut evidence: BTreeMap<(&str, Option<u64>), Evidence<'_>> = BTreeMap::new();
        for obs in self
            .observations
            .iter()
            .filter(|obs| obs.formation == form.id)
        {
            let Some(slot) = form.seats.get(&obs.seat) else {
                continue;
            };
            if obs.obligation.is_none() && !abnormal(obs.delivery) {
                continue;
            }
            let facts = evidence.entry((&obs.seat, obs.obligation)).or_default();
            if slot.current == Some(obs.binding) {
                latest(&mut facts.latest, obs);
                if abnormal(obs.delivery) {
                    latest(&mut facts.failure, obs);
                }
            } else if abnormal(obs.delivery)
                && slot
                    .history
                    .last()
                    .is_some_and(|binding| binding.id > obs.binding)
            {
                latest(&mut facts.superseded, obs);
            }
        }
        self.obligations
            .values()
            .filter(|ob| ob.formation == form.id)
            .map(|ob| {
                let mut facts = evidence
                    .remove(&(ob.seat.as_str(), Some(ob.id)))
                    .unwrap_or_default();
                if let Some(seat) = evidence.get(&(ob.seat.as_str(), None)) {
                    if let Some(obs) = seat.failure {
                        latest(&mut facts.failure, obs);
                    }
                    if let Some(obs) = seat.superseded {
                        latest(&mut facts.superseded, obs);
                    }
                }
                let current = form.seats.get(&ob.seat).and_then(|slot| {
                    slot.history
                        .last()
                        .filter(|binding| slot.current == Some(binding.id))
                });
                let pending = form.status == Status::Open
                    && matches!(ob.state, State::Pending | State::Blocked);
                let execution = match facts.latest.map(|obs| obs.delivery) {
                    Some(Delivery::Queued | Delivery::Accepted) | None => Delivery::Unknown,
                    Some(Delivery::Started)
                        if current.is_some_and(|b| b.lifecycle != Lifecycle::Active) =>
                    {
                        Delivery::Unknown
                    }
                    Some(Delivery::Completed)
                        if pending && current.is_some_and(|b| b.outstanding.contains(&ob.id)) =>
                    {
                        Delivery::Unknown
                    }
                    Some(delivery) => delivery,
                };
                let age = |at| match (pending, now, at) {
                    (true, Some(now), Some(at)) => now.checked_sub(at).map(|ms| ms / 1000),
                    _ => None,
                };
                Progress {
                    obligation: ob.id,
                    seat: ob.seat.clone(),
                    state: ob.state,
                    created: ob.created,
                    age: age(ob.created),
                    binding: current.map(|binding| binding.id),
                    execution,
                    observation: facts.latest.map(Into::into),
                    elapsed: age(facts.latest.and_then(|obs| obs.at)),
                    failure: facts.failure.map(Into::into),
                    superseded: facts.superseded.map(Into::into),
                    submission: ob.author,
                }
            })
            .collect()
    }
}

fn latest<'a>(latest: &mut Option<&'a Observation>, observation: &'a Observation) {
    if latest.is_none_or(|old| old.id < observation.id) {
        *latest = Some(observation);
    }
}
