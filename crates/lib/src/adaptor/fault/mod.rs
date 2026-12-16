mod detail;
mod prose;

use super::{Event, rpc};
use crate::model::Vendor;
use detail::{Detail, token};
use prose::{Cause, code, cue, limited, policy, prose as scan, tokens, words};
use serde_json::Value;
use std::ops::RangeInclusive;

struct Error<'a>(&'a Value);

impl<'a> Error<'a> {
    fn nodes(&self) -> Vec<&'a Value> {
        let mut out = vec![self.0];
        if let Some(inner) = self.0.get("error") {
            out.push(inner);
        }
        if let Some(data) = self.0.get("data") {
            out.push(data);
            if let Some(inner) = data.get("error") {
                out.push(inner);
            }
        }
        out
    }

    fn range(&self, bounds: RangeInclusive<i64>) -> bool {
        self.nodes().into_iter().any(|node| {
            let direct = [
                "status",
                "statusCode",
                "status_code",
                "httpStatusCode",
                "code",
            ]
            .into_iter()
            .filter_map(|key| number(&node[key]))
            .any(|num| bounds.contains(&num));
            let nested = node["codexErrorInfo"]
                .as_object()
                .into_iter()
                .flat_map(|variants| variants.values())
                .filter_map(|variant| number(&variant["httpStatusCode"]))
                .any(|num| bounds.contains(&num));
            direct || nested
        })
    }

    fn server(&self) -> bool {
        self.range(500..=599)
    }

    fn throttled(&self) -> bool {
        self.range(429..=429)
    }

    fn diagnose(&self, vendor: Vendor) -> Option<Cause> {
        if self.throttled() {
            return Some(Cause::Limited);
        }
        let items = self.nodes();
        let blocked = self.server();
        let coded = items
            .iter()
            .filter_map(|node| coded(node))
            .filter(|cause| !blocked || *cause != Cause::Policy)
            .max();
        if coded.is_some() {
            return coded;
        }
        let text = items
            .iter()
            .flat_map(fields)
            .filter_map(scan)
            .filter(|cause| !blocked || *cause != Cause::Policy)
            .max();
        if !blocked && (text == Some(Cause::Policy) || prompted(&items)) {
            return Some(Cause::Policy);
        }
        let structured = items
            .iter()
            .filter_map(|node| structure(node))
            .filter(|cause| !blocked || *cause != Cause::Policy)
            .max();
        let authentication =
            matches!(vendor, Vendor::Agy | Vendor::Grok) && number(&self.0["code"]) == Some(-32000);
        structured
            .or(authentication.then_some(Cause::Auth))
            .or(text)
    }

    fn inspect(&self) -> Option<Option<String>> {
        if self.server() || self.throttled() {
            return None;
        }
        let items = self.nodes();
        let coded = items.iter().filter_map(|node| coded(node)).max();
        if coded == Some(Cause::Limited) || limited(&gather(&items, words)) {
            return None;
        }
        let clean = gather(&items, tokens);
        let hit = coded == Some(Cause::Policy) || prompted(&items) || policy(&clean);
        hit.then(|| self.reason())
    }

    fn reason(&self) -> Option<String> {
        let items = self.nodes();
        for node in &items {
            for key in ["code", "codexErrorInfo", "reason", "type"] {
                if let Some(raw) = node[key].as_str().and_then(token)
                    && recognized(raw)
                {
                    return Some(raw.to_owned());
                }
            }
        }
        for node in &items {
            for key in ["code", "codexErrorInfo", "reason"] {
                if let Some(raw) = node[key].as_str().and_then(token) {
                    return Some(raw.to_owned());
                }
            }
        }
        for node in &items {
            for key in [
                "httpStatusCode",
                "statusCode",
                "status_code",
                "status",
                "code",
            ] {
                if let Some(num) = number(&node[key])
                    && (400..=499).contains(&num)
                {
                    return Some(format!("http_{num}"));
                }
            }
        }
        None
    }
}

pub(super) fn prefixed(text: &str) -> bool {
    Detail(text).prefixed()
}

pub(super) fn failure(raw: &Value, vendor: Vendor, stage: &str) -> Event {
    let message = raw.get("message").and_then(Value::as_str);
    let text = raw
        .as_str()
        .or(message.filter(|message| prefixed(message)))
        .map_or_else(|| raw.to_string(), str::to_owned);
    report(text, raw, vendor, stage)
}

pub(crate) fn classify(text: String) -> Event {
    let cause = scan(&text);
    let tag = (cause == Some(Cause::Policy))
        .then(|| text.to_ascii_lowercase().contains("invalid_prompt"))
        .and_then(|matched| matched.then(|| "invalid_prompt".to_owned()));
    outcome(cause, text, None, tag.as_deref())
}

pub(super) fn report(text: String, raw: &Value, vendor: Vendor, stage: &str) -> Event {
    let err = Error(raw);
    let cause = err.diagnose(vendor);
    let text = if cause == Some(Cause::Auth) {
        rpc::enrich(vendor, text)
    } else {
        text
    };
    let tag = (cause == Some(Cause::Policy))
        .then(|| err.reason())
        .flatten();
    outcome(cause, text, Some(stage), tag.as_deref())
}

pub(super) fn http(code: u16, text: String, body: &str, stage: &str) -> Event {
    if let Ok(parsed) = serde_json::from_str::<Value>(body) {
        let err = Error(&parsed);
        if err.throttled() {
            return Event::Limited(text);
        }
        if err.server() {
            return Event::Failed(text);
        }
        if let Some(found) = err.inspect() {
            let label = found.or_else(|| Some(format!("http_{code}")));
            return refusal(text, Some(stage), label.as_deref());
        }
    } else if flagged(body) {
        let found = body
            .to_ascii_lowercase()
            .contains("invalid_prompt")
            .then(|| "invalid_prompt".to_owned())
            .or_else(|| Some(format!("http_{code}")));
        return refusal(text, Some(stage), found.as_deref());
    }
    if matches!(code, 401 | 403) {
        Event::Auth(text)
    } else {
        Event::Failed(text)
    }
}

pub(super) fn refusal(text: String, stage: Option<&str>, tag: Option<&str>) -> Event {
    Detail(&text).refusal(stage, tag)
}

pub(crate) fn metadata(text: &str) -> (Option<String>, Option<String>) {
    Detail(text).metadata()
}

pub(super) fn inspect(raw: &Value) -> Option<Option<String>> {
    Error(raw).inspect()
}

pub(super) fn guard(raw: &Value) -> (bool, bool) {
    let err = Error(raw);
    (err.server(), err.throttled())
}

pub(super) fn flagged(text: &str) -> bool {
    Detail(text).flagged()
}

pub(super) fn label(raw: &str) -> bool {
    code(raw) == Some(Cause::Policy)
}

fn outcome(cause: Option<Cause>, text: String, stage: Option<&str>, tag: Option<&str>) -> Event {
    match cause {
        Some(Cause::Policy) => refusal(text, stage, tag),
        Some(Cause::Auth) => Event::Auth(text),
        Some(Cause::Limited) => Event::Limited(text),
        None => Event::Failed(text),
    }
}

fn recognized(raw: &str) -> bool {
    code(raw) == Some(Cause::Policy) || matches!(raw, "invalid_prompt" | "invalidPrompt")
}

fn fields<'a>(node: &&'a Value) -> impl Iterator<Item = &'a str> {
    [
        node.as_str(),
        node["message"].as_str(),
        node["additionalDetails"].as_str(),
        node["detail"].as_str(),
    ]
    .into_iter()
    .flatten()
}

fn coded(node: &Value) -> Option<Cause> {
    ["type", "code", "reason", "codexErrorInfo"]
        .into_iter()
        .filter_map(|key| node[key].as_str())
        .filter_map(code)
        .max()
}

fn prompted(items: &[&Value]) -> bool {
    let list = gather(items, tokens);
    if !cue(&list) {
        return false;
    }
    let marked = items.iter().any(|node| {
        ["type", "code", "reason", "codexErrorInfo"]
            .into_iter()
            .filter_map(|key| node[key].as_str())
            .any(|raw| matches!(raw, "invalid_prompt" | "invalidPrompt"))
    });
    marked
        || list
            .windows(2)
            .any(|pair| pair[0] == "invalid" && pair[1] == "prompt")
        || list
            .iter()
            .any(|word| matches!(word.as_str(), "invalid_prompt" | "invalidprompt"))
}

fn gather(items: &[&Value], split: fn(&str) -> Vec<&str>) -> Vec<String> {
    let mut out = Vec::new();
    for node in items {
        for raw in fields(node).chain(node["reason"].as_str()) {
            let lower = raw.to_ascii_lowercase();
            out.extend(split(&lower).into_iter().map(str::to_owned));
        }
    }
    out
}

fn structure(node: &Value) -> Option<Cause> {
    let info = &node["codexErrorInfo"];
    let upstream = info
        .as_object()
        .into_iter()
        .flat_map(|variants| variants.values())
        .filter_map(|variant| status(&variant["httpStatusCode"]))
        .max();
    let kind = coded(node);
    let http = [
        "status",
        "statusCode",
        "status_code",
        "httpStatusCode",
        "code",
    ]
    .into_iter()
    .filter_map(|key| status(&node[key]))
    .max();
    kind.or(upstream).or(http)
}

fn number(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| value.as_str()?.parse().ok())
}

fn status(value: &Value) -> Option<Cause> {
    match number(value)? {
        401 | 403 => Some(Cause::Auth),
        429 => Some(Cause::Limited),
        _ => None,
    }
}
