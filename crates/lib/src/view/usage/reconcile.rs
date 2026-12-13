pub(super) mod accounting;
pub(super) mod activity;
pub(super) mod text;

use super::{Billing, Probe, Report, Stats, format, scope, tally};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Delivery, Ledger, Obligation, Observation, Snapshot, Usage};
use crate::store::Store;
use accounting::{Comparable, Layout};
use activity::{Attribution, History};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Reconciliation {
    #[serde(rename = "selected_formations")]
    selected: BTreeSet<String>,
    excluded: Excluded,
    meters: Vec<Meter>,
    #[serde(rename = "by_delivery_state")]
    states: BTreeMap<String, Stats>,
    #[serde(rename = "by_activity")]
    activities: BTreeMap<String, Stats>,
    #[serde(rename = "by_seat")]
    seats: BTreeMap<String, BTreeMap<String, Stats>>,
    #[serde(rename = "authentication_observations")]
    authentication: u64,
    turns: Vec<Turn>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
struct Excluded {
    #[serde(rename = "completed_without_time")]
    undated: u64,
    #[serde(rename = "completed_without_binding")]
    unbound: u64,
    #[serde(rename = "duplicate_observations")]
    duplicates: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Meter {
    vendor: String,
    model: String,
    tier: String,
    billing: Billing,
    layout: Layout,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Turn {
    observation: u64,
    formation: String,
    seat: String,
    binding: u64,
    at: Option<u64>,
    vendor: Option<String>,
    model: Option<String>,
    tier: Option<String>,
    billing: Billing,
    obligation: Option<u64>,
    duty: Option<&'static str>,
    #[serde(rename = "delivery_state")]
    state: Option<&'static str>,
    usage: Option<Usage>,
    comparable: Comparable,
    missing: Option<Missing>,
    attribution: Attribution,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Missing {
    observation: &'static str,
    #[serde(rename = "upstream_reason")]
    reason: &'static str,
}

pub(super) struct Collector<'a> {
    book: &'a Ledger,
    probe: &'a Probe,
    selected: &'a BTreeSet<String>,
    seen: BTreeSet<u64>,
    history: History<'a>,
    meters: BTreeMap<(String, String, String), Meter>,
    report: Reconciliation,
}

impl<'a> Collector<'a> {
    pub fn new(book: &'a Ledger, probe: &'a Probe, selected: &'a BTreeSet<String>) -> Self {
        Self {
            book,
            probe,
            selected,
            seen: BTreeSet::new(),
            history: History::default(),
            meters: BTreeMap::new(),
            report: Reconciliation {
                selected: selected.clone(),
                ..Reconciliation::default()
            },
        }
    }

    pub fn observe(&mut self, obs: &'a Observation) -> Option<Comparable> {
        if !self.selected.contains(&obs.formation) {
            return None;
        }
        if !self.seen.insert(obs.id) {
            self.report.excluded.duplicates += 1;
            return None;
        }
        let snap = scope::snap(self.book, obs);
        let ob = scope::obligation(self.book, obs);
        let attribution = snap
            .map(|_| self.history.observe(obs, ob.map(|ob| ob.id)))
            .unwrap_or_default();
        if !self.accept(obs, snap) {
            return None;
        }
        let comparison = if obs.delivery == Delivery::Completed {
            self.complete(obs, snap.and_then(Snapshot::selected), ob, attribution)
        } else {
            Comparable::default()
        };
        let state = ob.map(|ob| format::state(ob.state));
        tally::turn(
            self.report
                .states
                .entry(state.unwrap_or("unknown").into())
                .or_default(),
            obs,
            Some(comparison),
        );
        tally::turn(
            self.report
                .seats
                .entry(obs.formation.clone())
                .or_default()
                .entry(obs.seat.clone())
                .or_default(),
            obs,
            Some(comparison),
        );
        self.report.authentication += u64::from(obs.delivery == Delivery::Auth);
        Some(comparison)
    }

    fn accept(&mut self, obs: &Observation, snap: Option<&Snapshot>) -> bool {
        let completed = u64::from(obs.delivery == Delivery::Completed);
        if self.probe.timed() {
            let Some(at) = obs.at else {
                self.report.excluded.undated += completed;
                return false;
            };
            if !self.probe.window(at) {
                return false;
            }
        }
        if !self.probe.narrow() {
            return true;
        }
        let Some(snap) = snap else {
            self.report.excluded.unbound += completed;
            return false;
        };
        self.probe.band(snap)
    }

    fn complete(
        &mut self,
        obs: &Observation,
        snap: Option<&Snapshot>,
        ob: Option<&Obligation>,
        attribution: Attribution,
    ) -> Comparable {
        let meter = snap.map(|snap| {
            self.meters
                .entry(scope::key(snap))
                .or_insert_with_key(|(vendor, model, tier)| {
                    let rule = self.probe.card.pick(snap.vendor, &snap.model);
                    Meter {
                        vendor: vendor.clone(),
                        model: model.clone(),
                        tier: tier.clone(),
                        billing: rule.map(|rule| rule.billing()).unwrap_or_default(),
                        layout: Layout::new(snap.vendor, rule),
                    }
                })
        });
        let layout = meter.as_ref().map(|meter| meter.layout).unwrap_or_default();
        let billing = meter
            .as_ref()
            .map(|meter| meter.billing)
            .unwrap_or_default();
        let raw = obs.usage.as_ref().filter(|raw| !raw.vacant());
        let comparable = raw.map(|raw| layout.compare(raw)).unwrap_or_default();
        tally::turn(
            self.report
                .activities
                .entry(attribution.kind.name().into())
                .or_default(),
            obs,
            Some(comparable),
        );
        self.report.turns.push(Turn {
            observation: obs.id,
            formation: obs.formation.clone(),
            seat: obs.seat.clone(),
            binding: obs.binding,
            at: obs.at,
            vendor: snap.map(|snap| snap.vendor.tag().to_owned()),
            model: snap.map(|snap| snap.model.clone()),
            tier: snap.map(|snap| snap.tier.tag().to_owned()),
            billing,
            obligation: ob.map(|ob| ob.id),
            duty: ob.map(|ob| format::duty(ob.duty)),
            state: ob.map(|ob| format::state(ob.state)),
            usage: raw.cloned(),
            comparable,
            missing: raw.is_none().then_some(Missing {
                observation: if obs.usage.is_none() {
                    "usage_absent"
                } else {
                    "no_token_fields"
                },
                reason: "unknown",
            }),
            attribution,
        });
        comparable
    }

    pub fn finish(mut self) -> Reconciliation {
        self.report.meters = self.meters.into_values().collect();
        for stats in self
            .report
            .states
            .values_mut()
            .chain(self.report.activities.values_mut())
            .chain(
                self.report
                    .seats
                    .values_mut()
                    .flat_map(|seats| seats.values_mut()),
            )
        {
            tally::seal(stats);
        }
        self.report
    }
}

impl Store {
    pub fn reconcile(&self, probe: Probe, selected: BTreeSet<String>) -> Outcome<Report> {
        if selected.is_empty() || probe.formation.is_some() {
            return Err(Fault::new(Class::Input, "select an explicit formation set"));
        }
        if matches!((probe.since, probe.until), (Some(since), Some(until)) if since > until) {
            return Err(Fault::new(Class::Input, "since must be at or before until"));
        }
        for id in &selected {
            if !self.ledger.formations.contains_key(id) {
                return Err(Fault::new(
                    Class::Missing,
                    format!("unknown formation: {id}"),
                ));
            }
        }
        Ok(super::tally(&self.ledger, &probe, Some(&selected)))
    }
}
