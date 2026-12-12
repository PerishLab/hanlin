use crate::adaptor::Exhaustion;
use crate::error::{Class, Fault};
use crate::model::{
    Audit, Disposition, Lifecycle, Observation, Quota, Snapshot, Status, Trial, Vendor, epoch,
};
use crate::store::Store;
use crate::view::hash::digest;
use std::time::SystemTime;

const RESERVATION: u64 = 60_000;
const BACKOFF: u64 = 300_000;
const CEILING: u64 = 3_600_000;

pub(super) const BLOCKED: &str = "subscription supply unavailable";

pub(crate) fn blocked(detail: &str) -> Fault {
    Fault::new(Class::Policy, format!("{BLOCKED}: {detail}"))
}

pub(crate) fn reason(fault: &Fault) -> Option<&str> {
    fault.detail.strip_prefix(BLOCKED)?.strip_prefix(": ")
}

pub(crate) fn now() -> u64 {
    epoch(SystemTime::now()).unwrap_or(0)
}

pub(super) fn pool(snapshot: &Snapshot) -> Option<String> {
    if snapshot.vendor != Vendor::Agy || snapshot.entry != "agy-acp" {
        return None;
    }
    let mut namespace = Vec::new();
    let mut known = false;
    for name in [
        "HOME",
        "USERPROFILE",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "APPDATA",
        "LOCALAPPDATA",
    ] {
        let overridden = snapshot.env.iter().find(|(key, _)| {
            if cfg!(windows) {
                key.eq_ignore_ascii_case(name)
            } else {
                key.as_str() == name
            }
        });
        let value = overridden
            .map(|(_, value)| value.into())
            .or_else(|| std::env::var_os(name));
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            let path = std::path::Path::new(&value);
            let path = if path.is_absolute() {
                path.to_owned()
            } else {
                snapshot.cwd.as_ref()?.join(path)
            };
            let bytes = path.as_os_str().as_encoded_bytes();
            namespace.extend_from_slice(name.as_bytes());
            namespace.extend_from_slice(&bytes.len().to_le_bytes());
            namespace.extend_from_slice(bytes);
            known = true;
        }
    }
    known.then(|| format!("agy:{}:{}", snapshot.model, digest(&namespace)))
}

impl Store {
    pub(crate) fn cooldown(
        &self,
        snap: &Snapshot,
        at: u64,
        binding: Option<u64>,
    ) -> Option<String> {
        let quota = self.ledger.quotas.get(&pool(snap)?)?;
        let subject = format!("agy:{} (observation #{})", snap.model, quota.evidence);
        if at < quota.retry {
            let timing = if quota.reset {
                "provider reset estimate"
            } else {
                "local retry after backoff"
            };
            return Some(format!(
                "{subject}, {timing} at epoch ms {}; retry the requested tier after that time",
                quota.retry
            ));
        }
        if let Some(trial) = quota.trial.as_ref().filter(|trial| self.claimed(trial, at))
            && Some(trial.binding) != binding
        {
            return Some(format!(
                "{subject}, trial already assigned to binding {}; retry after its result",
                trial.binding
            ));
        }
        None
    }

    fn claimed(&self, trial: &Trial, at: u64) -> bool {
        (trial.started || trial.until > at)
            && self
                .ledger
                .formations
                .get(&trial.formation)
                .is_some_and(|form| {
                    form.status != Status::Closed
                        && form.seats.get(&trial.seat).is_some_and(|seat| {
                            seat.current == Some(trial.binding)
                                && seat.history.iter().any(|b| {
                                    b.id == trial.binding && b.lifecycle == Lifecycle::Active
                                })
                        })
                })
    }

    pub(super) fn claim(
        &mut self,
        target: (&str, &str, u64),
        snap: &Snapshot,
        at: u64,
    ) -> Option<String> {
        let quota = self.ledger.quotas.get_mut(&pool(snap)?)?;
        let (formation, seat, binding) = target;
        quota.trial = Some(Trial {
            formation: formation.to_owned(),
            seat: seat.to_owned(),
            binding,
            evidence: quota.evidence,
            until: at.saturating_add(RESERVATION),
            started: false,
        });
        Some(format!(
            "agy:{} trial after observation #{}",
            snap.model, quota.evidence
        ))
    }

    pub(crate) fn probe(&mut self, target: (&str, &str, u64), snap: &Snapshot, at: u64) {
        let Some(key) = pool(snap) else { return };
        let Some(quota) = self.ledger.quotas.get(&key) else {
            return;
        };
        if quota
            .trial
            .as_ref()
            .is_some_and(|trial| trial.binding == target.2 && trial.started)
        {
            return;
        }
        if let Some(detail) = self.claim(target, snap, at) {
            if let Some(trial) = self
                .ledger
                .quotas
                .get_mut(&key)
                .and_then(|quota| quota.trial.as_mut())
            {
                trial.started = true;
            }
            self.audit(target, at, Disposition::Probing, detail);
        }
    }

    pub(crate) fn deplete(&mut self, item: &Observation, evidence: Exhaustion) {
        let Some(key) = self.scope(item) else {
            return;
        };
        let at = item.at.unwrap_or_else(now);
        let prior = self.ledger.quotas.remove(&key);
        let strikes = prior
            .as_ref()
            .map_or(1, |quota| quota.strikes.saturating_add(1));
        let deadline = evidence.delay.and_then(|delay| at.checked_add(delay));
        let retry = deadline.unwrap_or_else(|| at.saturating_add(backoff(strikes)));
        let trial = prior
            .and_then(|quota| quota.trial)
            .filter(|trial| trial.binding != item.binding);
        self.ledger.quotas.insert(
            key,
            Quota {
                evidence: item.id,
                retry,
                reset: deadline.is_some(),
                strikes,
                trial,
            },
        );
        let basis = if deadline.is_some() {
            "provider reset estimate"
        } else {
            "local backoff"
        };
        self.audit(
            (&item.formation, &item.seat, item.binding),
            at,
            Disposition::Exhausted,
            format!("observation #{}; {basis} until epoch ms {retry}", item.id),
        );
    }

    pub(crate) fn conclude(&mut self, item: &Observation, completed: bool) {
        let Some(key) = self.scope(item) else {
            return;
        };
        let Some(quota) = self.ledger.quotas.get_mut(&key) else {
            return;
        };
        let Some(trial) = quota.trial.take_if(|trial| trial.binding == item.binding) else {
            return;
        };
        if !trial.started {
            return;
        }
        let at = item.at.unwrap_or_else(now);
        let target = (&*item.formation, &*item.seat, item.binding);
        if completed && trial.evidence == quota.evidence {
            self.ledger.quotas.remove(&key);
            self.audit(
                target,
                at,
                Disposition::Recovered,
                format!(
                    "trial completed in observation #{} after exhaustion observation #{}",
                    item.id, trial.evidence
                ),
            );
        } else {
            if trial.evidence == quota.evidence {
                quota.reset = false;
                quota.retry = at.saturating_add(backoff(quota.strikes));
            }
            self.audit(
                target,
                at,
                Disposition::Inconclusive,
                format!(
                    "observation #{} did not clear exhaustion observation #{}",
                    item.id, trial.evidence
                ),
            );
        }
    }

    fn scope(&self, item: &Observation) -> Option<String> {
        let slot = self
            .ledger
            .formations
            .get(&item.formation)?
            .seats
            .get(&item.seat)?;
        let binding = slot.history.iter().find(|entry| entry.id == item.binding)?;
        pool(&binding.snapshot)
    }

    pub(crate) fn redirect(
        &mut self,
        target: (&str, &str, u64),
        previous: u64,
        observation: Option<u64>,
    ) {
        self.audit(
            target,
            now(),
            Disposition::Rerouted,
            format!(
                "binding {} replaced binding {previous} after subscription exhaustion",
                target.2
            ),
        );
        if let Some(event) = self.ledger.supply.last_mut() {
            event.previous = Some(previous);
            event.observation = observation;
        }
    }

    pub(super) fn audit(
        &mut self,
        target: (&str, &str, u64),
        at: u64,
        kind: Disposition,
        detail: String,
    ) {
        let id = self.allocate();
        self.ledger.supply.push(Audit {
            id,
            formation: target.0.to_owned(),
            seat: target.1.to_owned(),
            binding: target.2,
            at,
            kind,
            previous: None,
            observation: None,
            detail,
        });
    }
}

fn backoff(strikes: u8) -> u64 {
    (BACKOFF << strikes.saturating_sub(1).min(4)).min(CEILING)
}
