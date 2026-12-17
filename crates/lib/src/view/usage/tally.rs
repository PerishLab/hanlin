use super::rates::{Card, Rule};
use super::reconcile::accounting::Comparable;
use super::{Counts, Estimate, Report, Slice, Stats};
use crate::model::{Delivery, Duty, Observation, Usage, Vendor};

pub fn turn(stats: &mut Stats, obs: &Observation, comparison: Option<Comparable>) {
    match obs.delivery {
        Delivery::Completed => {
            stats.completed = stats.completed.saturating_add(1);
            if let Some(comparison) = comparison {
                let accounting = stats.accounting.get_or_insert_with(Default::default);
                if let Some(raw) = &obs.usage {
                    accounting.observe(raw, comparison);
                }
            }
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
        Delivery::Policy => stats.policy = stats.policy.saturating_add(1),
        Delivery::Unknown => stats.unknown = stats.unknown.saturating_add(1),
        _ => {}
    }
    if let Some(ms) = obs.elapsed {
        stats.elapsed = stats.elapsed.saturating_add(ms);
    }
}

pub fn bump(counts: &mut Counts, kind: Duty) {
    match kind {
        Duty::Implement => counts.implement = counts.implement.saturating_add(1),
        Duty::Verify => counts.verify = counts.verify.saturating_add(1),
        Duty::Repair => counts.repair = counts.repair.saturating_add(1),
        Duty::Decide => counts.decide = counts.decide.saturating_add(1),
    }
}

pub fn finish(report: &mut Report) {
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
    if let Some(map) = report.bindings.as_mut() {
        for stats in map.values_mut() {
            seal(stats);
        }
    }
}

pub fn seal(stats: &mut Stats) {
    if stats.reported == 0 {
        stats.tokens = None;
    }
    stats.coverage = (stats.completed > 0).then(|| stats.reported as f64 / stats.completed as f64);
}

impl Estimate {
    pub(super) fn record(&mut self, cost: Option<f64>) {
        self.matched += 1;
        if let Some(cost) = cost {
            self.estimated += 1;
            *self.subtotal.get_or_insert(0.0) += cost;
        } else {
            self.missing += 1;
        }
    }

    fn complete(&self) -> Option<f64> {
        self.subtotal.filter(|_| self.missing == 0)
    }
}

pub fn costs(report: &mut Report, original: bool) {
    for row in &mut report.tiers {
        if original {
            row.estimate = None;
            if let (Some(currency), Some(cost)) = (&row.currency, row.cost) {
                *report.costs.entry(currency.clone()).or_default() += cost;
            }
        } else if let (Some(currency), Some(estimate)) = (&row.currency, &row.estimate) {
            let total = report.estimates.entry(currency.clone()).or_default();
            total.matched += estimate.matched;
            total.estimated += estimate.estimated;
            total.missing += estimate.missing;
            if let Some(amount) = estimate.subtotal {
                *total.subtotal.get_or_insert(0.0) += amount;
            }
        }
    }
    for (currency, estimate) in &report.estimates {
        if let Some(cost) = estimate.complete() {
            report.costs.insert(currency.clone(), cost);
        }
    }
}

pub fn slice(
    card: &Card,
    band: (String, String, String),
    mut stats: Stats,
    estimate: Option<Estimate>,
) -> Slice {
    seal(&mut stats);
    let (vendor, model, tier) = band;
    let rule = named(&vendor).and_then(|v| card.pick(v, &model));
    let billing = rule.map(Rule::billing).unwrap_or_default();
    let currency = rule.and_then(|r| r.currency.clone());
    let cost = estimate.as_ref().and_then(Estimate::complete);
    Slice {
        vendor,
        model,
        tier,
        billing,
        currency,
        cost,
        estimate,
        stats,
    }
}

fn named(tag: &str) -> Option<Vendor> {
    match tag {
        "agy" => Some(Vendor::Agy),
        "codex" => Some(Vendor::Codex),
        "claude" => Some(Vendor::Claude),
        "grok" => Some(Vendor::Grok),
        "santi" => Some(Vendor::Santi),
        _ => None,
    }
}
