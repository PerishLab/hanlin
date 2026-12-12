use super::super::text::{fields, group, label};
use super::accounting::{Accounting, Measure};
use super::{Reconciliation, Turn};
use crate::view::text::Text;

impl Reconciliation {
    pub(in crate::view::usage) fn render(&self, out: &mut Vec<String>) {
        let ids: Vec<_> = self.selected.iter().map(|id| Text(id).inline()).collect();
        out.push(format!("selected_formations {}", ids.join(" ")));
        let skipped = &self.excluded;
        out.push(format!(
            "  completed_without_time={} completed_without_binding={} duplicate_observations={} auth_observations={}",
            skipped.undated, skipped.unbound,
            skipped.duplicates, self.authentication
        ));
        out.push(
            "comparable usage (sum over known turns; input/output include their subsets)".into(),
        );
        for meter in &self.meters {
            let layout = &meter.layout;
            out.push(format!(
                "  {} {} {} {} cache_read={} cache_write={} reasoning={}",
                meter.vendor,
                Text(&meter.model).inline(),
                meter.tier,
                label(meter.billing),
                inclusion(layout.reads),
                inclusion(layout.writes),
                inclusion(layout.reasoning)
            ));
        }
        group(
            out,
            "by_delivery_state",
            self.states.iter().map(|(k, s)| (k.as_str(), s)),
        );
        group(
            out,
            "by_activity",
            self.activities.iter().map(|(k, s)| (k.as_str(), s)),
        );
        for (id, seats) in &self.seats {
            let names: Vec<_> = seats
                .iter()
                .map(|(name, stats)| (Text(name).inline(), stats))
                .collect();
            group(
                out,
                &format!("by_seat {}", Text(id).inline()),
                names.iter().map(|(name, s)| (name.as_str(), *s)),
            );
        }
        if !self.turns.is_empty() {
            out.push("completed_turns".into());
            out.extend(self.turns.iter().map(turn));
        }
    }
}

pub(in crate::view::usage) fn accounting(usage: &Accounting, indent: &str) -> String {
    let raw = &usage.coverage;
    let known = &usage.comparable;
    format!(
        "{indent}coverage input={} cached={} written={} output={} reasoning={} total={}\n\
         {indent}comparable input={} uncached={} output={} regular={} (tokens / turns)",
        raw.input,
        raw.cached,
        raw.written,
        raw.output,
        raw.reasoning,
        raw.total,
        measure(&known.input),
        measure(&known.uncached),
        measure(&known.output),
        measure(&known.regular)
    )
}

fn measure(m: &Measure) -> String {
    format!("{}/{}", count(m.tokens), m.turns)
}

fn count<T: ToString>(value: Option<T>) -> String {
    value
        .map(|n| n.to_string())
        .unwrap_or_else(|| "unknown".into())
}

fn inclusion(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "included",
        Some(false) => "separate",
        None => "unknown",
    }
}

fn turn(row: &Turn) -> String {
    let tokens = row
        .usage
        .as_ref()
        .map(fields)
        .unwrap_or_else(|| "unreported".into());
    let attribution = &row.attribution;
    let missing = row
        .missing
        .as_ref()
        .map(|fact| format!(" {} upstream_reason={}", fact.observation, fact.reason))
        .unwrap_or_default();
    format!(
        "  #{} {}/{} binding={} at={} vendor={} model={} tier={} {} obligation={} duty={} state={} {} trigger={} prior={} busy_appends={:?} {}{} comparable_input={} comparable_output={}",
        row.observation,
        Text(&row.formation).inline(),
        Text(&row.seat).inline(),
        row.binding,
        count(row.at),
        row.vendor.as_deref().unwrap_or("unknown"),
        row.model
            .as_deref()
            .map(|m| Text(m).inline())
            .unwrap_or_else(|| "unknown".into()),
        row.tier.as_deref().unwrap_or("unknown"),
        label(row.billing),
        count(row.obligation),
        row.duty.unwrap_or("unknown"),
        row.state.unwrap_or("unknown"),
        attribution.kind.name(),
        count(attribution.trigger),
        count(attribution.prior),
        attribution.appends,
        tokens,
        missing,
        count(row.comparable.input),
        count(row.comparable.output)
    )
}
