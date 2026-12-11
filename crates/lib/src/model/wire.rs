use super::Ledger;
use crate::error::{Class, Fault, Outcome};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, VecDeque};

pub(crate) const VERSION: u32 = 1;

#[derive(Deserialize)]
struct Header {
    version: u64,
}

pub(crate) fn decode(raw: &str) -> Outcome<Ledger> {
    let fault = |err| Fault::new(Class::State, format!("decode ledger: {err}"));
    let Header { version } = serde_json::from_str(raw).map_err(fault)?;
    if version != u64::from(VERSION) {
        return Err(Fault::new(
            Class::State,
            format!("unsupported ledger version {version} (expected {VERSION})"),
        ));
    }
    serde_json::from_str(raw).map_err(fault)
}

pub(crate) fn encode(
    raw: Option<&str>,
    before: &Ledger,
    ledger: &Ledger,
) -> serde_json::Result<Vec<u8>> {
    if let Some(raw) = raw {
        let raw = serde_json::from_str(raw)?;
        let before = serde_json::to_value(before)?;
        let mut after = serde_json::to_value(ledger)?;
        if restore(&raw, &before, &mut after) {
            return serde_json::to_vec_pretty(&after);
        }
    }
    serde_json::to_vec_pretty(ledger)
}

fn restore(raw: &Value, before: &Value, after: &mut Value) -> bool {
    match (raw, before, after) {
        (Value::Object(raw), Value::Object(before), Value::Object(after)) => {
            object(raw, before, after)
        }
        (Value::Array(raw), Value::Array(before), Value::Array(after)) => array(raw, before, after),
        _ => false,
    }
}

fn object(
    raw: &Map<String, Value>,
    before: &Map<String, Value>,
    after: &mut Map<String, Value>,
) -> bool {
    let mut changed = false;
    for (key, raw) in raw {
        changed |= match (before.get(key), after.get_mut(key)) {
            (Some(before), Some(after)) if key != "caller" || caller(before, after) => {
                restore(raw, before, after)
            }
            (None, None) => {
                after.insert(key.clone(), raw.clone());
                true
            }
            _ => false,
        };
    }
    changed
}

fn caller(before: &Value, after: &Value) -> bool {
    ["vendor", "target", "instance"]
        .into_iter()
        .all(|key| before.get(key) == after.get(key))
}

fn array(raw: &[Value], before: &[Value], after: &mut [Value]) -> bool {
    let mut records = BTreeMap::<_, VecDeque<_>>::new();
    for (before, raw) in before.iter().zip(raw) {
        if let Some(id) = identity(before) {
            records.entry(id).or_default().push_back((raw, before));
        }
    }
    let mut changed = false;
    for item in after {
        if let Some((raw, before)) = identity(item)
            .and_then(|id| records.get_mut(&id))
            .and_then(VecDeque::pop_front)
        {
            changed |= restore(raw, before, item);
        }
    }
    changed
}

#[derive(Eq, Ord, PartialEq, PartialOrd)]
enum Identity {
    Record(u64),
    Candidate(String, String, Option<String>),
}

fn identity(item: &Value) -> Option<Identity> {
    if let Some(id) = item.get("id").and_then(Value::as_u64) {
        return Some(Identity::Record(id));
    }
    Some(Identity::Candidate(
        item.get("vendor")?.as_str()?.to_owned(),
        item.get("model")?.as_str()?.to_owned(),
        item.get("effort")
            .and_then(Value::as_str)
            .map(str::to_owned),
    ))
}
