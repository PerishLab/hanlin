use super::{Report, Stats};
use crate::model::Usage;

impl Report {
    pub fn render(&self) -> String {
        let mut out = Vec::new();
        match &self.formation {
            Some(id) => out.push(format!("usage {id}")),
            None => out.push("usage".to_owned()),
        }
        out.push(block(&self.stats, 2));
        group(
            &mut out,
            "by_vendor",
            self.vendors.iter().map(|(k, s)| (k.as_str(), s)),
        );
        if !self.tiers.is_empty() {
            out.push("by_tier".to_owned());
            for row in &self.tiers {
                out.push(format!("  {} {} {}", row.vendor, row.model, row.tier));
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
        out.join("\n")
    }
}

fn group<'a, I>(out: &mut Vec<String>, title: &str, rows: I)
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
    format!(
        "{indent}completed={} reported={} unreported={} limited={} failed={} unknown={}\n\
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
    )
}

fn fields(usage: &Usage) -> String {
    format!(
        "input={} cached={} output={} reasoning={} total={}",
        show(usage.input),
        show(usage.cached),
        show(usage.output),
        show(usage.reasoning),
        show(usage.total)
    )
}

fn show(val: Option<u64>) -> String {
    val.map(|n| n.to_string()).unwrap_or_else(|| "-".to_owned())
}
