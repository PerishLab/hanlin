use crate::model::Usage;
use serde_json::Value;

const INPUT: &[&str] = &["inputTokens", "input_tokens", "promptTokens"];
const CACHED: &[&str] = &[
    "cachedReadTokens",
    "cachedInputTokens",
    "cached_tokens",
    "cache_read_input_tokens",
    "cacheReadInputTokens",
];
const WRITE: &[&str] = &[
    "cacheWriteTokens",
    "cache_write_tokens",
    "cacheCreationInputTokens",
    "cache_creation_input_tokens",
    "cachedWriteTokens",
];
const OUTPUT: &[&str] = &["outputTokens", "output_tokens", "completionTokens"];
const REASONING: &[&str] = &["thoughtTokens", "reasoningOutputTokens", "reasoning_tokens"];
const TOTAL: &[&str] = &["totalTokens", "total_tokens"];

#[derive(Default)]
pub struct Meter {
    latest: Option<Usage>,
    baseline: Usage,
    fallback: Option<Usage>,
}

impl Meter {
    pub fn notice(&mut self, msg: &Value, thread: &str) {
        if let Some(usage) = snapshot(msg, thread) {
            self.latest = Some(usage);
        }
    }

    pub fn fallback(&mut self, raw: &Value) {
        if self.latest.is_some() {
            return;
        }
        self.fallback = parse(raw);
    }

    pub fn settle(&mut self) -> Option<Usage> {
        let notice = self.latest.take();
        let fallback = self.fallback.take();
        if let Some(latest) = notice {
            let delta = latest.delta(&self.baseline);
            self.baseline = latest;
            return delta.present();
        }
        let usage = fallback.and_then(Usage::present);
        if let Some(used) = &usage {
            self.baseline.merge(used);
        }
        usage
    }
}

pub fn prompt(msg: &Value) -> Option<Usage> {
    let result = msg.get("result")?;
    let raw = result
        .get("usage")
        .or_else(|| result.pointer("/_meta/usage"))?;
    parse(raw)
}

pub fn parse(raw: &Value) -> Option<Usage> {
    Usage {
        input: number(raw, INPUT),
        cached: number(raw, CACHED),
        written: number(raw, WRITE),
        output: number(raw, OUTPUT),
        reasoning: number(raw, REASONING),
        total: number(raw, TOTAL),
    }
    .present()
}

fn snapshot(msg: &Value, thread: &str) -> Option<Usage> {
    if msg.get("method").and_then(Value::as_str) != Some("thread/tokenUsage/updated") {
        return None;
    }
    if msg.pointer("/params/threadId").and_then(Value::as_str) != Some(thread) {
        return None;
    }
    parse(msg.pointer("/params/tokenUsage/total")?)
}

fn number(raw: &Value, keys: &[&str]) -> Option<u64> {
    keys.iter().find_map(|key| {
        let val = raw.get(*key)?;
        val.as_u64()
            .or_else(|| val.as_i64().and_then(|n| u64::try_from(n).ok()))
    })
}
