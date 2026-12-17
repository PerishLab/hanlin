pub(crate) mod comparisons;
mod quality;
mod rates;
mod reconcile;
pub mod responsibility;
mod scope;
mod tally;
mod text;
mod walk;
mod when;

use super::format;
use crate::error::{Class, Fault, Outcome};
use crate::model::{Ledger, Usage};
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
    #[serde(skip_serializing_if = "zero")]
    pub policy: u64,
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

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Estimate {
    pub matched: u64,
    pub estimated: u64,
    pub missing: u64,
    #[serde(rename = "known_subtotal")]
    pub subtotal: Option<f64>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimate: Option<Estimate>,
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
    #[serde(rename = "by_binding", skip_serializing_if = "Option::is_none")]
    pub bindings: Option<BTreeMap<u64, Stats>>,
    #[serde(rename = "deliveries")]
    pub quality: Quality,
    #[serde(rename = "rejection_to_repair")]
    pub delays: responsibility::Delays,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub responsibility: Option<responsibility::Responsibility>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reconciliation: Option<reconcile::Reconciliation>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub costs: BTreeMap<String, f64>,
    #[serde(rename = "rate_source")]
    pub source: &'static str,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub estimates: BTreeMap<String, Estimate>,
    #[serde(rename = "priced_turns")]
    pub priced: u64,
    #[serde(rename = "subscription_turns")]
    pub subscribed: u64,
    #[serde(rename = "unpriced_turns")]
    pub open: u64,
}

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
        report.responsibility = Some(responsibility::project(&self.ledger, form, &probe, None));
        Ok(report)
    }

    pub fn chain(&self, mut probe: Probe, original: u64) -> Outcome<Report> {
        if probe
            .since
            .zip(probe.until)
            .is_some_and(|(since, until)| since > until)
        {
            return Err(Fault::new(Class::Input, "since must be at or before until"));
        }
        let form = self
            .ledger
            .obligations
            .get(&original)
            .filter(|ob| ob.parent().is_none() && ob.duty == crate::model::Duty::Implement)
            .filter(|ob| probe.covers(&ob.formation))
            .and_then(|ob| self.ledger.formations.get(&ob.formation))
            .ok_or_else(|| {
                Fault::new(Class::Missing, "unknown original implementation in scope")
            })?;
        probe.formation = Some(form.id.clone());
        let responsibility = responsibility::project(&self.ledger, form, &probe, Some(original));
        let members = responsibility
            .chains
            .iter()
            .flat_map(|chain| &chain.obligations)
            .map(|ob| ob.id)
            .collect();
        let focus = walk::Focus { original, members };
        let mut report = walk::collect(&self.ledger, &probe, None, Some(&focus));
        report.responsibility = Some(responsibility);
        Ok(report)
    }
}

fn tally(ledger: &Ledger, probe: &Probe, selected: Option<&BTreeSet<String>>) -> Report {
    walk::collect(ledger, probe, selected, None)
}

fn zero(n: &u64) -> bool {
    *n == 0
}
