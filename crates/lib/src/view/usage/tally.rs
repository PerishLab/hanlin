use super::rates::{Billing, Card, Rule};
use super::reconcile::accounting::Comparable;
use super::{Counts, Report, Slice, Stats};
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

pub fn slice(card: &Card, band: (String, String, String), stats: &mut Stats, value: bool) -> Slice {
    seal(stats);
    let (vendor, model, tier) = band;
    let rule = named(&vendor).and_then(|v| card.pick(v, &model));
    let billing = rule.map(Rule::billing).unwrap_or_default();
    let currency = rule.and_then(|r| r.currency.clone());
    let cost = match (billing, value) {
        (Billing::Priced, true) => Some(
            rule.and_then(|r| r.cost(&stats.tokens.clone().unwrap_or_default()))
                .unwrap_or(0.0),
        ),
        _ => None,
    };
    Slice {
        vendor,
        model,
        tier,
        billing,
        currency,
        cost,
        stats: stats.clone(),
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
