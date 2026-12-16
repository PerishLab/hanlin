use crate::error::{Class, Fault, Outcome};
use crate::model::{Activity, Binding, Delivery, Lifecycle, Observation};
use std::collections::BTreeMap;

pub(super) fn confirmed<'a>(
    history: &[Binding],
    evidence: &[&'a Observation],
    obligation: u64,
    old: &Binding,
) -> Outcome<Option<&'a Observation>> {
    let mut latest = BTreeMap::new();
    let mut receipts = BTreeMap::new();
    for &item in evidence {
        if item.delivery == Delivery::Unknown {
            return Err(unconfirmed());
        }
        latest.insert(item.binding, item);
        if item.obligation == Some(obligation) {
            receipts.insert(item.binding, item);
        }
    }
    if receipts.values().any(|item| !terminal(item.delivery))
        || history.iter().any(|binding| {
            binding.outstanding.contains(&obligation)
                && receipts
                    .get(&binding.id)
                    .zip(binding.flights.get(&obligation))
                    .is_none_or(|(receipt, fence)| {
                        receipt.id <= *fence || receipt.delivery == Delivery::Completed
                    })
        })
    {
        return Err(unconfirmed());
    }
    let last = latest.get(&old.id).copied();
    match old.lifecycle {
        Lifecycle::Active if old.activity != Activity::Idle || !old.outstanding.is_empty() => {
            Err(Fault::new(
                Class::Conflict,
                "binding may still be executing; wait for a definitive receipt before previewing",
            ))
        }
        Lifecycle::Stale if !last.is_some_and(|item| terminal(item.delivery)) => Err(unconfirmed()),
        _ => Ok(last),
    }
}

fn terminal(delivery: Delivery) -> bool {
    matches!(
        delivery,
        Delivery::Completed
            | Delivery::Failed
            | Delivery::Policy
            | Delivery::Limited
            | Delivery::Auth
    )
}

fn unconfirmed() -> Fault {
    Fault::new(
        Class::Conflict,
        "prior delivery is unconfirmed; reconcile the backend receipt and worktree before any further dispatch",
    )
}
