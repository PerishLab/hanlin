use super::turns::{Side, Turn};
use crate::model::Usage;
use serde::Serialize;

type Read = fn(&Usage) -> Option<u64>;

#[derive(Serialize)]
pub(super) struct Metric {
    field: &'static str,
    unit: &'static str,
    before: Value,
    after: Value,
    change: Option<Change>,
}

#[derive(Serialize)]
struct Value {
    value: Option<u64>,
    #[serde(rename = "reported_turns")]
    reported: usize,
}

#[derive(Serialize)]
struct Change {
    direction: &'static str,
    amount: u64,
    percent: Option<f64>,
}

pub(super) fn compare(before: &Side<'_>, after: &Side<'_>) -> Vec<Metric> {
    let sides = (before, after);
    let mut metrics = vec![
        metric(("dispatch_wait_ms", "ms"), sides, true, |turn| turn.wait),
        metric(("elapsed_ms", "ms"), sides, true, |turn| {
            turn.complete.elapsed
        }),
    ];
    let same = before.snapshot.zip(after.snapshot).is_some_and(|(a, b)| {
        a.vendor == b.vendor && a.model == b.model && a.confirmed == b.confirmed
    });
    let fields: [(&str, Read); 6] = [
        ("input", |raw| raw.input),
        ("cached", |raw| raw.cached),
        ("cache_write", |raw| raw.written),
        ("output", |raw| raw.output),
        ("reasoning", |raw| raw.reasoning),
        ("total", |raw| raw.total),
    ];
    metrics.extend(fields.into_iter().map(|(key, field)| {
        metric((key, "tokens"), sides, same, |turn| {
            turn.complete.usage.as_ref().and_then(field)
        })
    }));
    metrics
}

fn metric(
    label: (&'static str, &'static str),
    sides: (&Side<'_>, &Side<'_>),
    same: bool,
    read: impl Fn(&Turn<'_>) -> Option<u64>,
) -> Metric {
    let (field, unit) = label;
    let (before, after) = sides;
    let measure = |side: &Side<'_>| value(side, &read, unit != "tokens" || side.snapshot.is_some());
    let first = measure(before);
    let second = measure(after);
    let complete = first.reported == before.turns.len() && second.reported == after.turns.len();
    let comparable = same && before.conflicts.is_empty() && after.conflicts.is_empty();
    let change = (complete && comparable)
        .then(|| first.value.zip(second.value))
        .flatten()
        .map(|(a, b)| {
            let amount = a.abs_diff(b);
            let direction = match b.cmp(&a) {
                std::cmp::Ordering::Less => "decrease",
                std::cmp::Ordering::Equal => "unchanged",
                std::cmp::Ordering::Greater => "increase",
            };
            let percent = (a > 0).then(|| {
                let sign = if b < a { -1.0 } else { 1.0 };
                sign * amount as f64 / a as f64 * 100.0
            });
            Change {
                direction,
                amount,
                percent,
            }
        });
    Metric {
        field,
        unit,
        before: first,
        after: second,
        change,
    }
}

fn value(side: &Side<'_>, read: impl Fn(&Turn<'_>) -> Option<u64>, allowed: bool) -> Value {
    let mut value = Some(0u64);
    let mut reported = 0;
    for count in side
        .turns
        .iter()
        .filter(|turn| allowed && turn.measured())
        .filter_map(read)
    {
        reported += 1;
        value = value.and_then(|value| value.checked_add(count));
    }
    Value {
        value: value.filter(|_| reported > 0),
        reported,
    }
}
