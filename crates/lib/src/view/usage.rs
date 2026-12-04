mod text;

use super::format;
use crate::error::{Class, Fault, Outcome};
use crate::model::{Delivery, Duty, Ledger, Obligation, Observation, Snapshot, Usage};
use crate::store::Store;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Counts {
    pub implement: u64,
    pub verify: u64,
    pub repair: u64,
    pub decide: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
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
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Slice {
    pub vendor: String,
    pub model: String,
    pub tier: String,
    #[serde(flatten)]
    pub stats: Stats,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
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
}

type Bands = BTreeMap<(String, String, String), Stats>;

impl Store {
    pub fn usage(&self, formation: Option<&str>) -> Outcome<Report> {
        if let Some(id) = formation
            && !self.ledger.formations.contains_key(id)
        {
            return Err(Fault::new(Class::Missing, "unknown formation"));
        }
        Ok(tally(&self.ledger, formation))
    }
}

struct Walk<'a> {
    book: &'a Ledger,
    report: Report,
    bands: Bands,
}

fn tally(ledger: &Ledger, filter: Option<&str>) -> Report {
    let mut walk = Walk {
        book: ledger,
        report: Report {
            formation: filter.map(str::to_owned),
            stats: Stats::default(),
            vendors: BTreeMap::new(),
            tiers: Vec::new(),
            roles: BTreeMap::new(),
            formations: filter.is_none().then(BTreeMap::new),
            seats: filter.is_some().then(BTreeMap::new),
        },
        bands: Bands::new(),
    };
    for obs in &ledger.observations {
        if wanted(&obs.formation, filter) {
            walk.ingest(obs);
        }
    }
    for ob in ledger.obligations.values() {
        if wanted(&ob.formation, filter) {
            walk.role(ob);
        }
    }
    walk.done()
}

impl Walk<'_> {
    fn ingest(&mut self, obs: &Observation) {
        turn(&mut self.report.stats, obs);
        if let Some(map) = self.report.formations.as_mut() {
            turn(map.entry(obs.formation.clone()).or_default(), obs);
        }
        if let Some(map) = self.report.seats.as_mut() {
            turn(map.entry(obs.seat.clone()).or_default(), obs);
        }
        if let Some(oid) = obs.obligation
            && let Some(ob) = self.book.obligations.get(&oid)
        {
            turn(
                self.report
                    .roles
                    .entry(format::duty(ob.duty).to_owned())
                    .or_default(),
                obs,
            );
        }
        let Some(snap) = snap(self.book, obs) else {
            return;
        };
        turn(
            self.report
                .vendors
                .entry(snap.vendor.tag().to_owned())
                .or_default(),
            obs,
        );
        turn(self.bands.entry(key(snap)).or_default(), obs);
    }

    fn role(&mut self, ob: &Obligation) {
        let kind = ob.duty;
        bump(&mut self.report.stats.duties, kind);
        bump(
            &mut self
                .report
                .roles
                .entry(format::duty(kind).to_owned())
                .or_default()
                .duties,
            kind,
        );
        if let Some(map) = self.report.formations.as_mut() {
            bump(
                &mut map.entry(ob.formation.clone()).or_default().duties,
                kind,
            );
        }
        if let Some(map) = self.report.seats.as_mut() {
            bump(&mut map.entry(ob.seat.clone()).or_default().duties, kind);
        }
        let Some(snap) = live(self.book, &ob.formation, &ob.seat) else {
            return;
        };
        bump(
            &mut self
                .report
                .vendors
                .entry(snap.vendor.tag().to_owned())
                .or_default()
                .duties,
            kind,
        );
        bump(&mut self.bands.entry(key(snap)).or_default().duties, kind);
    }

    fn done(mut self) -> Report {
        self.report.tiers = self
            .bands
            .into_iter()
            .map(|((vendor, model, tier), mut stats)| {
                seal(&mut stats);
                Slice {
                    vendor,
                    model,
                    tier,
                    stats,
                }
            })
            .collect();
        finish(&mut self.report);
        self.report
    }
}

fn turn(stats: &mut Stats, obs: &Observation) {
    match obs.delivery {
        Delivery::Completed => {
            stats.completed = stats.completed.saturating_add(1);
            if obs.usage.as_ref().is_some_and(|u| !u.vacant()) {
                stats.reported = stats.reported.saturating_add(1);
                if let Some(usage) = &obs.usage {
                    stats.tokens.get_or_insert_with(Usage::default).merge(usage);
                }
            } else {
                stats.unreported = stats.unreported.saturating_add(1);
            }
        }
        Delivery::Limited => stats.limited = stats.limited.saturating_add(1),
        Delivery::Failed => stats.failed = stats.failed.saturating_add(1),
        Delivery::Unknown => stats.unknown = stats.unknown.saturating_add(1),
        _ => {}
    }
    if let Some(ms) = obs.elapsed {
        stats.elapsed = stats.elapsed.saturating_add(ms);
    }
}

fn bump(counts: &mut Counts, kind: Duty) {
    match kind {
        Duty::Implement => counts.implement = counts.implement.saturating_add(1),
        Duty::Verify => counts.verify = counts.verify.saturating_add(1),
        Duty::Repair => counts.repair = counts.repair.saturating_add(1),
        Duty::Decide => counts.decide = counts.decide.saturating_add(1),
    }
}

fn finish(report: &mut Report) {
    seal(&mut report.stats);
    for stats in report.vendors.values_mut() {
        seal(stats);
    }
    for stats in report.roles.values_mut() {
        seal(stats);
    }
    if let Some(map) = report.formations.as_mut() {
        for stats in map.values_mut() {
            seal(stats);
        }
    }
    if let Some(map) = report.seats.as_mut() {
        for stats in map.values_mut() {
            seal(stats);
        }
    }
}

fn seal(stats: &mut Stats) {
    if stats.reported == 0 {
        stats.tokens = None;
    }
}

fn wanted(formation: &str, filter: Option<&str>) -> bool {
    filter.is_none_or(|id| id == formation)
}

fn snap<'a>(book: &'a Ledger, obs: &Observation) -> Option<&'a Snapshot> {
    let seat = book.formations.get(&obs.formation)?.seats.get(&obs.seat)?;
    seat.history
        .iter()
        .find(|b| b.id == obs.binding)
        .map(|b| &b.snapshot)
}

fn live<'a>(book: &'a Ledger, formation: &str, name: &str) -> Option<&'a Snapshot> {
    let slot = book.formations.get(formation)?.seats.get(name)?;
    let id = slot.current.or_else(|| slot.history.last().map(|b| b.id))?;
    slot.history
        .iter()
        .find(|b| b.id == id)
        .map(|b| &b.snapshot)
}

fn key(snap: &Snapshot) -> (String, String, String) {
    (
        snap.vendor.tag().to_owned(),
        snap.model.clone(),
        snap.tier.tag().to_owned(),
    )
}
