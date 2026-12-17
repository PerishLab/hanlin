use super::quality::Quality;
use super::rates::Billing;
use super::{Estimate, Report, Slice, Stats};
use crate::model::Usage;

impl Report {
    pub fn render(&self) -> String {
        let mut out = Vec::new();
        match &self.formation {
            Some(id) => out.push(format!("usage {id}")),
            None => out.push("usage".to_owned()),
        }
        out.push(block(&self.stats, 2));
        out.push(crop(&self.quality, 2));
        groups(&mut out, &self.quality);
        self.delays.render(&mut out);
        out.push(format!(
            "  priced_turns={} subscription_turns={} unpriced_turns={}",
            self.priced, self.subscribed, self.open
        ));
        out.push(format!("  rate_source={}", self.source));
        for (currency, estimate) in &self.estimates {
            out.push(format!("  estimate {currency} {}", coverage(estimate)));
        }
        if !self.costs.is_empty() {
            let parts: Vec<String> = self
                .costs
                .iter()
                .map(|(k, v)| format!("{k}={}", amount(*v)))
                .collect();
            out.push(format!("  estimated costs {}", parts.join(" ")));
        }
        group(
            &mut out,
            "by_vendor",
            self.vendors.iter().map(|(k, s)| (k.as_str(), s)),
        );
        if !self.tiers.is_empty() {
            out.push("by_tier".to_owned());
            for row in &self.tiers {
                out.push(format!("  {} {} {}", row.vendor, row.model, row.tier));
                out.push(band(row));
                out.push(block(&row.stats, 4));
            }
        }
        group(
            &mut out,
            "by_duty",
            self.roles.iter().map(|(k, s)| (k.as_str(), s)),
        );
        if let Some(map) = &self.formations {
            group(
                &mut out,
                "by_formation",
                map.iter().map(|(k, s)| (k.as_str(), s)),
            );
        }
        if let Some(map) = &self.seats {
            group(
                &mut out,
                "by_seat",
                map.iter().map(|(k, s)| (k.as_str(), s)),
            );
        }
        if let Some(map) = &self.bindings
            && !map.is_empty()
        {
            out.push("by_binding".to_owned());
            for (id, stats) in map {
                out.push(format!("  #{id}"));
                out.push(block(stats, 4));
            }
        }
        if let Some(responsibility) = &self.responsibility {
            responsibility.render(&mut out);
        }
        if let Some(reconciliation) = &self.reconciliation {
            reconciliation.render(&mut out);
        }
        out.join("\n")
    }
}

pub(super) fn group<'a, I>(out: &mut Vec<String>, title: &str, rows: I)
where
    I: Iterator<Item = (&'a str, &'a Stats)>,
{
    let rows: Vec<_> = rows.collect();
    if rows.is_empty() {
        return;
    }
    out.push(title.to_owned());
    for (name, stats) in rows {
        out.push(format!("  {name}"));
        out.push(block(stats, 4));
    }
}

fn block(stats: &Stats, pad: usize) -> String {
    let indent = " ".repeat(pad);
    let tokens = match &stats.tokens {
        Some(u) => fields(u),
        None => "unreported".to_owned(),
    };
    let d = &stats.duties;
    let cover = stats.coverage.map(showf).unwrap_or_else(|| "-".to_owned());
    let policy = if stats.policy > 0 {
        format!(" policy={}", stats.policy)
    } else {
        String::new()
    };
    let mut out = format!(
        "{indent}completed={} reported={} unreported={} limited={} failed={}{policy} unknown={}\n\
         {indent}coverage={cover}\n\
         {indent}duties implement={} verify={} repair={} decide={}\n\
         {indent}elapsed_ms={}\n\
         {indent}tokens {tokens}",
        stats.completed,
        stats.reported,
        stats.unreported,
        stats.limited,
        stats.failed,
        stats.unknown,
        d.implement,
        d.verify,
        d.repair,
        d.decide,
        stats.elapsed
    );
    if let Some(accounting) = &stats.accounting {
        out.push('\n');
        out.push_str(&super::reconcile::text::accounting(accounting, &indent));
    }
    out
}

fn crop(quality: &Quality, pad: usize) -> String {
    let indent = " ".repeat(pad);
    format!(
        "{indent}deliveries settled={} approved={} rejected={} first_pass={} repairs={} first_pass_rate={} avg_repairs={} unattributed={} independent={}",
        quality.settled,
        quality.approved,
        quality.rejected,
        quality.clean,
        quality.repairs,
        quality.rate.map(showf).unwrap_or_else(|| "-".to_owned()),
        quality.mean.map(showf).unwrap_or_else(|| "-".to_owned()),
        quality.unattributed,
        quality.independent
    )
}

fn groups(out: &mut Vec<String>, quality: &Quality) {
    for (name, rows) in [
        ("by_configuration", &quality.configurations),
        ("by_path", &quality.paths),
    ] {
        for (label, row) in rows {
            out.push(format!(
                "    {name} {label} settled={} approved={} rejected={} first_pass={} repairs={} independent={}",
                row.settled, row.approved, row.rejected, row.clean, row.repairs, row.independent
            ));
        }
    }
}

fn coverage(estimate: &Estimate) -> String {
    let subtotal = estimate
        .subtotal
        .map(amount)
        .unwrap_or_else(|| "unknown".into());
    format!(
        "estimated={}/{} missing={} known_subtotal={subtotal}",
        estimate.estimated, estimate.matched, estimate.missing
    )
}

fn band(row: &Slice) -> String {
    let mut parts = vec![format!("    billing={}", label(row.billing))];
    if let Some(cur) = &row.currency {
        parts.push(format!("currency={cur}"));
    }
    if let Some(estimate) = &row.estimate {
        parts.push(coverage(estimate));
    }
    if let Some(cost) = row.cost {
        parts.push(format!("estimated_cost={}", amount(cost)));
    }
    parts.join(" ")
}

pub(super) fn fields(usage: &Usage) -> String {
    format!(
        "input={} cached={} cache_write={} output={} reasoning={} total={}",
        show(usage.input),
        show(usage.cached),
        show(usage.written),
        show(usage.output),
        show(usage.reasoning),
        show(usage.total)
    )
}

pub(super) fn label(billing: Billing) -> &'static str {
    match billing {
        Billing::Priced => "priced",
        Billing::Subscription => "subscription",
        Billing::Unpriced => "unpriced",
    }
}

fn show(val: Option<u64>) -> String {
    val.map(|n| n.to_string()).unwrap_or_else(|| "-".to_owned())
}

fn amount(val: f64) -> String {
    if val.abs() < 1e-8 {
        return val.to_string();
    }
    showf(val)
}

fn showf(val: f64) -> String {
    let text = format!("{val:.8}");
    let text = text.trim_end_matches('0');
    text.trim_end_matches('.').to_owned()
}
