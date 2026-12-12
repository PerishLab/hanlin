mod quality;
mod rates;
mod reconcile;
pub mod responsibility;
mod scope;
mod tally;
mod text;
mod when;

use super::format;
use crate::error::{Class, Fault, Outcome};
use crate::model::{Delivery, Ledger, Obligation, Observation, Snapshot, Usage};
use crate::store::Store;
use quality::Quality;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub use rates::{Billing, Card};
pub use reconcile::accounting::Accounting;
pub use scope::Probe;
pub use when::instant;

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Counts {
    pub implement: u64,
    pub verify: u64,
    pub repair: u64,
    pub decide: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Stats {
    pub completed: u64,
    pub reported: u64,
    pub unreported: u64,
    pub limited: u64,
    pub failed: u64,
    pub unknown: u64,
    pub duties: Counts,
    #[serde(rename = "elapsed_ms")]
    pub elapsed: u64,
    pub tokens: Option<Usage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accounting: Option<Accounting>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Slice {
    pub vendor: String,
    pub model: String,
    pub tier: String,
    pub billing: Billing,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    #[serde(flatten)]
    pub stats: Stats,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formation: Option<String>,
    #[serde(flatten)]
    pub stats: Stats,
    #[serde(rename = "by_vendor")]
    pub vendors: BTreeMap<String, Stats>,
    #[serde(rename = "by_tier")]
    pub tiers: Vec<Slice>,
    #[serde(rename = "by_duty")]
    pub roles: BTreeMap<String, Stats>,
    #[serde(rename = "by_formation", skip_serializing_if = "Option::is_none")]
    pub formations: Option<BTreeMap<String, Stats>>,
    #[serde(rename = "by_seat", skip_serializing_if = "Option::is_none")]
    pub seats: Option<BTreeMap<String, Stats>>,
    #[serde(rename = "deliveries")]
    pub quality: Quality,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub responsibility: Option<responsibility::Responsibility>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reconciliation: Option<reconcile::Reconciliation>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub costs: BTreeMap<String, f64>,
    #[serde(rename = "priced_turns")]
    pub priced: u64,
    #[serde(rename = "subscription_turns")]
    pub subscribed: u64,
    #[serde(rename = "unpriced_turns")]
    pub open: u64,
}

type Bands = BTreeMap<(String, String, String), Stats>;

impl Store {
    pub fn usage(&self, formation: Option<&str>) -> Outcome<Report> {
        self.report(Probe {
            formation: formation.map(str::to_owned),
            ..Probe::default()
        })
    }

    pub fn report(&self, probe: Probe) -> Outcome<Report> {
        if let Some(id) = probe.formation.as_deref()
            && !self.ledger.formations.contains_key(id)
        {
            return Err(Fault::new(Class::Missing, "unknown formation"));
        }
        Ok(tally(&self.ledger, &probe, None))
    }

    pub fn trace(&self, probe: Probe) -> Outcome<Report> {
        let Some(formation) = probe.formation.as_deref() else {
            return Err(Fault::new(
                Class::Input,
                "responsibility requires a formation",
            ));
        };
        if matches!((probe.since, probe.until), (Some(since), Some(until)) if since > until) {
            return Err(Fault::new(Class::Input, "since must be at or before until"));
        }
        let form = self
            .ledger
            .formations
            .get(formation)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown formation"))?;
        let mut report = tally(&self.ledger, &probe, None);
        report.responsibility = Some(responsibility::project(&self.ledger, form, &probe));
        Ok(report)
    }
}

struct Walk<'a> {
    book: &'a Ledger,
    probe: &'a Probe,
    report: Report,
    bands: Bands,
    hits: BTreeSet<u64>,
    clan: BTreeSet<u64>,
    selected: Option<&'a BTreeSet<String>>,
}

fn tally(ledger: &Ledger, probe: &Probe, selected: Option<&BTreeSet<String>>) -> Report {
    let mut walk = Walk {
        book: ledger,
        probe,
        report: blank(probe),
        bands: Bands::new(),
        hits: BTreeSet::new(),
        clan: BTreeSet::new(),
        selected,
    };
    let mut reconciliation = selected.map(|ids| reconcile::Collector::new(ledger, probe, ids));
    if let Some(ids) = selected {
        walk.report.formations = Some(
            ids.iter()
                .map(|id| (id.clone(), Stats::default()))
                .collect(),
        );
    }
    for obs in &ledger.observations {
        let comparison = match reconciliation.as_mut() {
            Some(collector) => {
                let Some(comparison) = collector.observe(obs) else {
                    continue;
                };
                Some(comparison)
            }
            None if probe.accept(ledger, obs) => None,
            None => continue,
        };
        if let Some(oid) = obs
            .obligation
            .filter(|_| selected.is_none() || scope::obligation(ledger, obs).is_some())
        {
            walk.hits.insert(oid);
        }
        walk.ingest(obs, comparison);
    }
    walk.clan = if probe.timed() {
        quality::clan(ledger, &walk.hits)
    } else {
        BTreeSet::new()
    };
    for ob in ledger.obligations.values() {
        walk.role(ob);
    }
    walk.report.reconciliation = reconciliation.map(reconcile::Collector::finish);
    walk.done()
}

fn blank(probe: &Probe) -> Report {
    Report {
        formation: probe.formation.clone(),
        stats: Stats::default(),
        vendors: BTreeMap::new(),
        tiers: Vec::new(),
        roles: BTreeMap::new(),
        formations: probe.formation.is_none().then(BTreeMap::new),
        seats: probe.formation.is_some().then(BTreeMap::new),
        quality: Quality::default(),
        responsibility: None,
        reconciliation: None,
        costs: BTreeMap::new(),
        priced: 0,
        subscribed: 0,
        open: 0,
    }
}

impl Walk<'_> {
    fn ingest(&mut self, obs: &Observation, comparison: Option<reconcile::accounting::Comparable>) {
        tally::turn(&mut self.report.stats, obs, comparison);
        if let Some(map) = self.report.formations.as_mut() {
            tally::turn(
                map.entry(obs.formation.clone()).or_default(),
                obs,
                comparison,
            );
        }
        if let Some(map) = self.report.seats.as_mut() {
            tally::turn(map.entry(obs.seat.clone()).or_default(), obs, comparison);
        }
        let linked = if self.selected.is_some() {
            scope::obligation(self.book, obs)
        } else {
            obs.obligation.and_then(|id| self.book.obligations.get(&id))
        };
        if linked.is_some() || self.selected.is_some() {
            let duty = linked.map_or("unknown", |ob| format::duty(ob.duty));
            tally::turn(
                self.report.roles.entry(duty.to_owned()).or_default(),
                obs,
                comparison,
            );
        }
        let Some(snap) = scope::snap(self.book, obs) else {
            if self.selected.is_some() {
                tally::turn(
                    self.report.vendors.entry("unknown".to_owned()).or_default(),
                    obs,
                    comparison,
                );
            }
            self.bill(obs, None);
            return;
        };
        tally::turn(
            self.report
                .vendors
                .entry(snap.vendor.tag().to_owned())
                .or_default(),
            obs,
            comparison,
        );
        tally::turn(
            self.bands.entry(scope::key(snap)).or_default(),
            obs,
            comparison,
        );
        self.bill(obs, Some(snap));
    }

    fn bill(&mut self, obs: &Observation, snap: Option<&Snapshot>) {
        if obs.delivery != Delivery::Completed {
            return;
        }
        let rule = snap.and_then(|s| self.probe.card.pick(s.vendor, &s.model));
        match rule.map(rates::Rule::billing) {
            Some(Billing::Priced) => self.report.priced = self.report.priced.saturating_add(1),
            Some(Billing::Subscription) => {
                self.report.subscribed = self.report.subscribed.saturating_add(1)
            }
            _ => self.report.open = self.report.open.saturating_add(1),
        }
    }

    fn role(&mut self, ob: &Obligation) {
        if !scope::covers(self.probe, self.selected, &ob.formation) {
            return;
        }
        if self.probe.timed() && !self.clan.contains(&ob.id) {
            return;
        }
        if self.probe.narrow() {
            let Some(snap) = scope::live(self.book, &ob.formation, &ob.seat) else {
                return;
            };
            if !self.probe.band(snap) {
                return;
            }
        }
        let kind = ob.duty;
        tally::bump(&mut self.report.stats.duties, kind);
        tally::bump(
            &mut self
                .report
                .roles
                .entry(format::duty(kind).to_owned())
                .or_default()
                .duties,
            kind,
        );
        if let Some(map) = self.report.formations.as_mut() {
            tally::bump(
                &mut map.entry(ob.formation.clone()).or_default().duties,
                kind,
            );
        }
        if let Some(map) = self.report.seats.as_mut() {
            tally::bump(&mut map.entry(ob.seat.clone()).or_default().duties, kind);
        }
        let Some(snap) = scope::live(self.book, &ob.formation, &ob.seat) else {
            return;
        };
        tally::bump(
            &mut self
                .report
                .vendors
                .entry(snap.vendor.tag().to_owned())
                .or_default()
                .duties,
            kind,
        );
        tally::bump(
            &mut self.bands.entry(scope::key(snap)).or_default().duties,
            kind,
        );
    }

    fn done(mut self) -> Report {
        let card = &self.probe.card;
        self.report.tiers = self
            .bands
            .into_iter()
            .map(|(band, mut stats)| tally::slice(card, band, &mut stats, self.selected.is_none()))
            .collect();
        for row in &self.report.tiers {
            if let (Some(cur), Some(cost)) = (&row.currency, row.cost) {
                *self.report.costs.entry(cur.clone()).or_insert(0.0) += cost;
            }
        }
        tally::finish(&mut self.report);
        self.report.quality = quality::tally(self.book, self.probe, self.selected, &self.hits);
        self.report
    }
}
