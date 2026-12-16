use crate::adaptor::{Event, classify, fault};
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
const AUTH: &[&str] = &["auth", "unauthor", "credential", "forbidden"];
const LIMIT: &[&str] = &["rate", "quota", "limit"];

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Kind {
    Auth,
    Policy,
    Limited,
}

#[derive(Default)]
struct Report {
    kind: Option<Kind>,
    tag: Option<String>,
    server: bool,
    notes: Vec<String>,
}

impl Report {
    fn turns(&mut self, snap: &Value, ids: &BTreeSet<String>) {
        for turn in list(snap.get("turns")) {
            if turn
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| ids.contains(id))
            {
                self.detail(turn.get("error"));
            }
        }
    }

    fn thinking(&mut self, snap: &Value, ids: &BTreeSet<String>) {
        let Some(spans) = snap.get("thinking").and_then(Value::as_array) else {
            return;
        };
        for span in spans {
            if !relevant(span, ids, true) {
                continue;
            }
            for round in rounds(span) {
                self.code(round.get("code"));
                self.detail(round.get("error"));
            }
            self.detail(span.get("error"));
        }
    }

    fn errors(&mut self, snap: &Value, ids: &BTreeSet<String>) {
        let Some(list) = snap.get("errors").and_then(Value::as_array) else {
            return;
        };
        for item in list {
            if let Some(turn) = item.get("turn").and_then(Value::as_str)
                && !ids.is_empty()
                && !ids.contains(turn)
            {
                continue;
            }
            self.code(item.get("code").or_else(|| item.get("status")));
            self.detail(Some(item));
        }
    }

    fn receipt(&mut self, receipt: &Value) {
        let node = receipt.get("receipt").unwrap_or(receipt);
        let (server, limited) = fault::guard(node);
        self.server |= server;
        if limited {
            self.promote(Kind::Limited);
        }
        self.code(node.get("code").or_else(|| node.get("status")));
        for key in ["error", "reason", "detail", "message"] {
            self.detail(node.get(key));
        }
    }

    fn code(&mut self, val: Option<&Value>) {
        let Some(val) = val else {
            return;
        };
        if let Some(num) = val
            .as_u64()
            .or_else(|| val.as_str().and_then(|s| s.parse().ok()))
        {
            match num {
                401 | 403 => self.promote(Kind::Auth),
                429 => self.promote(Kind::Limited),
                500..=599 => self.server = true,
                _ => {}
            }
            self.push(format!("code {num}"));
            return;
        }
        if let Some(text) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            if fault::label(text) {
                self.promote(Kind::Policy);
                self.tag.get_or_insert_with(|| text.to_owned());
            } else if matches!(text, "invalid_prompt" | "invalidPrompt") {
                self.tag.get_or_insert_with(|| text.to_owned());
            } else if let Some(found) = tag(text) {
                self.promote(found);
            }
            self.push(text.to_owned());
        }
    }

    fn detail(&mut self, val: Option<&Value>) {
        let Some(val) = val else {
            return;
        };
        if let Some(text) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            self.push(text.to_owned());
            return;
        }
        if let Some(obj) = val.as_object() {
            let (server, limited) = fault::guard(val);
            self.server |= server;
            if limited {
                self.promote(Kind::Limited);
            }
            self.code(obj.get("code").or_else(|| obj.get("status")));
            if !self.server
                && self.kind != Some(Kind::Limited)
                && let Some(found) = fault::inspect(val)
            {
                self.promote(Kind::Policy);
                if let Some(code) = found {
                    self.tag = Some(code);
                }
            }
            for key in ["message", "detail", "error", "reason"] {
                if let Some(text) = obj.get(key).and_then(Value::as_str).map(str::trim)
                    && !text.is_empty()
                {
                    self.push(text.to_owned());
                } else if key == "error"
                    && let Some(nested) = obj.get(key)
                    && nested.is_object()
                {
                    self.detail(Some(nested));
                }
            }
        }
    }

    fn promote(&mut self, next: Kind) {
        self.kind = self.kind.max(Some(next));
    }

    fn push(&mut self, text: String) {
        if !self.notes.contains(&text) {
            self.notes.push(text);
        }
    }

    fn finish(self) -> Event {
        let summary = if self.notes.is_empty() {
            "santi turn failed".to_owned()
        } else {
            format!("santi turn failed: {}", self.notes.join("; "))
        };
        if self.kind == Some(Kind::Limited) {
            return Event::Limited(summary);
        }
        if self.server {
            return Event::Failed(summary);
        }
        if self.kind == Some(Kind::Policy) {
            return fault::refusal(summary, Some("turn"), self.tag.as_deref());
        }
        let classified = classify(summary.clone());
        if matches!(classified, Event::Limited(_)) {
            return classified;
        }
        if fault::flagged(&summary) {
            return fault::refusal(summary, Some("turn"), self.tag.as_deref());
        }
        match self.kind {
            Some(Kind::Auth) => Event::Auth(summary),
            Some(Kind::Limited) => Event::Limited(summary),
            Some(Kind::Policy) => fault::refusal(summary, Some("turn"), self.tag.as_deref()),
            None => classified,
        }
    }
}

pub fn turns(receipt: &Value, fallback: Option<&str>) -> BTreeSet<String> {
    let mut ids: BTreeSet<_> = transitions(receipt).map(str::to_owned).collect();
    if ids.is_empty()
        && let Some(turn) = fallback
        && !turn.trim().is_empty()
    {
        ids.insert(turn.to_owned());
    }
    ids
}

pub(super) fn transitions(receipt: &Value) -> impl DoubleEndedIterator<Item = &str> {
    list(
        receipt
            .get("transitions")
            .or_else(|| receipt.pointer("/receipt/transitions")),
    )
    .filter_map(|item| item.get("turn").and_then(Value::as_str))
    .filter(|turn| !turn.trim().is_empty())
}

fn list(value: Option<&Value>) -> impl DoubleEndedIterator<Item = &Value> {
    value.and_then(Value::as_array).into_iter().flatten()
}

pub fn usage(runtime: &Value, ids: &BTreeSet<String>) -> Option<Usage> {
    let spans = runtime.get("thinking").and_then(Value::as_array)?;
    let mut input = None;
    let mut cached = None;
    let mut written = None;
    let mut output = None;
    let mut reasoning = None;
    let mut total = None;
    for span in spans {
        if !relevant(span, ids, false) {
            continue;
        }
        for round in rounds(span) {
            let Some(raw) = round.get("usage") else {
                continue;
            };
            input = sum(input, number(raw, INPUT));
            cached = sum(cached, number(raw, CACHED));
            written = sum(written, number(raw, WRITE));
            output = sum(output, number(raw, OUTPUT));
            reasoning = sum(reasoning, number(raw, REASONING));
            total = sum(total, number(raw, TOTAL));
        }
    }
    let total = total.or(match (input, output) {
        (Some(i), Some(o)) => Some(i.saturating_add(o)),
        _ => None,
    });
    Usage {
        input,
        cached,
        written,
        output,
        reasoning,
        total,
    }
    .present()
}

pub fn diagnose(runtime: Option<&Value>, receipt: &Value, ids: &BTreeSet<String>) -> Event {
    let mut report = Report::default();
    if let Some(snap) = runtime {
        report.thinking(snap, ids);
        report.errors(snap, ids);
        report.turns(snap, ids);
    }
    report.receipt(receipt);
    report.finish()
}

fn tag(raw: &str) -> Option<Kind> {
    let lower = raw.to_ascii_lowercase();
    if AUTH.iter().any(|word| lower.contains(word)) {
        return Some(Kind::Auth);
    }
    if LIMIT.iter().any(|word| lower.contains(word)) {
        return Some(Kind::Limited);
    }
    None
}

fn rounds(span: &Value) -> Vec<&Value> {
    let mut out = Vec::new();
    if let Some(single) = span.get("round") {
        out.push(single);
    }
    if let Some(list) = span.get("rounds").and_then(Value::as_array) {
        out.extend(list.iter());
    }
    out
}

fn relevant(span: &Value, ids: &BTreeSet<String>, open: bool) -> bool {
    if ids.is_empty() {
        return open;
    }
    span.get("turn")
        .and_then(Value::as_str)
        .is_some_and(|turn| ids.contains(turn))
}

fn number(raw: &Value, keys: &[&str]) -> Option<u64> {
    keys.iter().find_map(|key| {
        let val = raw.get(*key)?;
        val.as_u64()
            .or_else(|| val.as_i64().and_then(|n| u64::try_from(n).ok()))
    })
}

fn sum(left: Option<u64>, right: Option<u64>) -> Option<u64> {
    match (left, right) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(0).saturating_add(b.unwrap_or(0))),
    }
}
