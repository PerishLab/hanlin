use super::{list, relevant, rounds};
use crate::model::Usage;
use serde_json::Value;
use std::collections::BTreeSet;

const INPUT: &[&str] = &["input", "input_tokens", "inputTokens"];
const CACHED: &[&str] = &["cached", "cached_tokens", "cachedInputTokens"];
const WRITE: &[&str] = &[
    "cache_write",
    "cache_write_tokens",
    "cacheWriteTokens",
    "cache_creation_input_tokens",
];
const OUTPUT: &[&str] = &["output", "output_tokens", "outputTokens"];
const REASONING: &[&str] = &["reasoning", "reasoning_tokens", "reasoningOutputTokens"];
const TOTAL: &[&str] = &["total", "total_tokens", "totalTokens"];

pub fn usage(runtime: &Value, ids: &BTreeSet<String>) -> Option<Usage> {
    list(runtime.get("thinking"))
        .filter(|span| relevant(span, ids, false))
        .flat_map(rounds)
        .map(measure)
        .reduce(combine)?
        .present()
}

fn measure(round: &Value) -> Usage {
    let raw = &round["usage"];
    let input = number(raw, INPUT);
    let output = number(raw, OUTPUT);
    let total = if TOTAL.iter().any(|key| raw.get(*key).is_some()) {
        number(raw, TOTAL)
    } else {
        sum(input, output)
    };
    Usage {
        input,
        cached: number(raw, CACHED),
        written: number(raw, WRITE),
        output,
        reasoning: number(raw, REASONING),
        total,
    }
}

fn number(raw: &Value, keys: &[&str]) -> Option<u64> {
    let mut values = keys.iter().filter_map(|key| raw.get(*key));
    let count = values.next()?.as_u64()?;
    values.all(|v| v.as_u64() == Some(count)).then_some(count)
}

fn combine(left: Usage, right: Usage) -> Usage {
    Usage {
        input: sum(left.input, right.input),
        cached: sum(left.cached, right.cached),
        written: sum(left.written, right.written),
        output: sum(left.output, right.output),
        reasoning: sum(left.reasoning, right.reasoning),
        total: sum(left.total, right.total),
    }
}

fn sum(left: Option<u64>, right: Option<u64>) -> Option<u64> {
    left?.checked_add(right?)
}
