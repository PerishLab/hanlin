use crate::model::{Delivery, Observation};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(in crate::view::usage) struct History<'a> {
    active: BTreeMap<(&'a str, &'a str, u64), Attempt>,
    origin: BTreeMap<u64, (u64, u64)>,
    failed: BTreeMap<(u64, u64), u64>,
    completed: BTreeSet<(u64, u64)>,
}

#[derive(Default)]
struct Attempt {
    trigger: Option<(u64, u64, Kind)>,
    started: Option<u64>,
    ambiguous: bool,
    appends: Vec<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(in crate::view::usage) struct Attribution {
    pub kind: Kind,
    pub trigger: Option<u64>,
    pub prior: Option<u64>,
    #[serde(rename = "busy_appends")]
    pub appends: Vec<u64>,
    #[serde(skip)]
    pub started: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::view::usage) enum Kind {
    Dispatch,
    Handoff,
    Retry,
    Reminder,
    #[default]
    Unattributed,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Dispatch => "dispatch",
            Self::Handoff => "handoff",
            Self::Retry => "retry",
            Self::Reminder => "reminder",
            Self::Unattributed => "unattributed",
        }
    }
}

impl<'a> History<'a> {
    pub fn forget(&mut self, obs: &'a Observation) {
        self.active
            .remove(&(obs.formation.as_str(), obs.seat.as_str(), obs.binding));
    }

    pub fn observe(&mut self, obs: &'a Observation, obligation: Option<u64>) -> Attribution {
        let key = (obs.formation.as_str(), obs.seat.as_str(), obs.binding);
        match obs.delivery {
            Delivery::Completed => {
                let attempt = self.active.remove(&key).unwrap_or_default();
                let attribution = self.attribute(obs, obligation, attempt);
                if let Some(id) = obligation {
                    self.origin.entry(id).or_insert((obs.binding, obs.id));
                    self.failed.remove(&(id, obs.binding));
                    self.completed.insert((id, obs.binding));
                }
                attribution
            }
            Delivery::Failed
            | Delivery::Policy
            | Delivery::Unknown
            | Delivery::Limited
            | Delivery::Auth => {
                self.active.remove(&key);
                if let Some(id) = obligation {
                    self.origin.entry(id).or_insert((obs.binding, obs.id));
                    self.failed.insert((id, obs.binding), obs.id);
                }
                Attribution::default()
            }
            Delivery::Queued | Delivery::Accepted | Delivery::Started => {
                let attempt = self.active.entry(key).or_default();
                match obs.detail.as_str() {
                    "busy_append" => attempt.appends.push(obs.id),
                    "dispatched" => attempt.trigger(obs, obligation, Kind::Dispatch),
                    "reminder" => attempt.trigger(obs, obligation, Kind::Reminder),
                    _ if obs.delivery == Delivery::Started => {
                        attempt.ambiguous |= attempt
                            .trigger
                            .is_some_and(|(_, id, _)| Some(id) != obligation);
                    }
                    _ => {}
                }
                let started = obs.delivery == Delivery::Started && obs.detail != "busy_append";
                let dispatched = obs.detail == "dispatched";
                if started {
                    attempt.started.get_or_insert(obs.id);
                }
                if let Some(id) = obligation
                    && (started || dispatched)
                {
                    self.origin.entry(id).or_insert((obs.binding, obs.id));
                }
                Attribution::default()
            }
        }
    }

    fn attribute(
        &self,
        obs: &Observation,
        obligation: Option<u64>,
        attempt: Attempt,
    ) -> Attribution {
        let mut out = Attribution {
            appends: attempt.appends,
            ..Attribution::default()
        };
        let Some((trigger, id, kind)) = attempt.trigger else {
            return out;
        };
        if obligation != Some(id) || attempt.ambiguous {
            return out;
        }
        out.trigger = Some(trigger);
        out.started = attempt.started;
        if !out.appends.is_empty() {
            return out;
        }
        if matches!(kind, Kind::Reminder) {
            out.kind = kind;
        } else if let Some(&prior) = self.failed.get(&(id, obs.binding)) {
            out.kind = Kind::Retry;
            out.prior = Some(prior);
        } else if let Some(&(binding, prior)) = self.origin.get(&id)
            && binding < obs.binding
            && !self.completed.contains(&(id, obs.binding))
        {
            out.kind = Kind::Handoff;
            out.prior = Some(prior);
        } else {
            out.kind = kind;
        }
        out
    }
}

impl Attempt {
    fn trigger(&mut self, obs: &Observation, obligation: Option<u64>, kind: Kind) {
        self.ambiguous |= self.trigger.is_some() || obligation.is_none();
        self.trigger = obligation.map(|id| (obs.id, id, kind));
    }
}
