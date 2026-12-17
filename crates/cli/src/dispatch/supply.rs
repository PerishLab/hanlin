use super::{Dispatcher, Outcome, Store, render};
use hanlin::engine::supply::report::{Choice, Report};
use hanlin::model::{Census, Constraint, Vendor};
use std::fmt::Debug;

impl Dispatcher {
    pub(super) fn supply(&self, id: &str) -> Outcome<String> {
        let report = Store::query(&self.dir, |store| store.supply(id))?;
        if self.pretty {
            self.emit(&report)
        } else {
            text(&report)
        }
    }
}

fn text(report: &Report) -> Outcome<String> {
    let totals = &report.summary;
    let mut lines = vec![format!(
        "formation={:?} unrestricted={} known={} unknown={} unselected={} ratio={}",
        report.formation,
        totals.unrestricted,
        totals.known,
        totals.unknown,
        totals.unselected,
        totals
            .ratio
            .map_or_else(|| "unknown".to_owned(), |n| n.to_string())
    )];
    for row in &report.bindings {
        let choice = row
            .candidate
            .as_ref()
            .map_or_else(|| "unselected".to_owned(), candidate);
        let evidence = match &row.selection {
            Some(item) => selection(item)?,
            None => "selection=unknown".to_owned(),
        };
        lines.push(format!(
            "binding={} seat={:?} role={:?} template={:?} tier={} candidate={} recorded={} {}",
            row.binding,
            row.seat,
            row.role,
            row.template,
            row.tier.tag(),
            choice,
            constraint(
                row.recorded.as_ref(),
                if row.selection.is_some() {
                    "none"
                } else {
                    "unknown"
                }
            ),
            evidence,
        ));
    }
    Ok(lines.join("\n"))
}

fn selection(item: &Census) -> Outcome<String> {
    Ok(format!(
        "route={} previous={} source={} constraint={} relaxed={} distinct={} eligible={} excluded={}",
        tag(item.route),
        item.previous
            .map_or_else(|| "none".to_owned(), |id| id.to_string()),
        tag(item.source),
        constraint(item.constraint.as_ref(), "none"),
        item.relaxed.map_or_else(|| "none".to_owned(), tag),
        item.distinct,
        item.eligible,
        render(&item.excluded, false)?
    ))
}

fn candidate(item: &Choice) -> String {
    format!(
        "{} family={:?}",
        spec(item.vendor, &item.model, &item.effort),
        item.family
    )
}

fn constraint(value: Option<&Constraint>, absent: &str) -> String {
    match value {
        None => absent.to_owned(),
        Some(Constraint::Vendor(vendor)) => format!("vendor:{}", tag(vendor)),
        Some(Constraint::Pin((vendor, model, effort))) => {
            format!("pin:{}", spec(*vendor, model, effort))
        }
    }
}

fn spec(vendor: Vendor, model: &str, effort: &Option<String>) -> String {
    let mut name = format!("{}:{model}", tag(vendor));
    if let Some(level) = effort {
        name.push('@');
        name.push_str(level);
    }
    format!("{name:?}")
}

fn tag(value: impl Debug) -> String {
    format!("{value:?}").to_ascii_lowercase()
}
