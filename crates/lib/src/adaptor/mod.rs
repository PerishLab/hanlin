mod agy;
mod callback;
pub mod caller;
mod codex;
mod grok;
pub mod meter;
mod rpc;
pub mod santi;
mod trace;

use crate::error::{Class, Fault, Outcome};
use crate::model::{Delivery, Policy, Usage, Vendor};
use agy::Agy;
use codex::Codex;
use grok::Grok;
pub use rpc::{annotate, isolated};
use santi::Santi;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
pub use trace::Evidence;

pub struct Boot {
    pub vendor: Vendor,
    pub model: String,
    pub effort: Option<String>,
    pub cwd: PathBuf,
    pub primer: String,
    pub resume: Option<String>,
    pub policy: Policy,
    pub env: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Event {
    Accepted(String),
    Started(String),
    Completed(Option<Usage>),
    Unknown(String),
    Failed(String),
    Limited(String),
    Auth(String),
    Closed,
}

pub enum Session {
    Agy(Agy),
    Codex(Box<Codex>),
    Grok(Grok),
    Santi(Santi),
}

impl Session {
    pub fn connect(boot: Boot) -> Outcome<Self> {
        match boot.vendor {
            Vendor::Agy => Ok(Self::Agy(Agy::connect(boot)?)),
            Vendor::Codex => Ok(Self::Codex(Box::new(Codex::connect(boot)?))),
            Vendor::Grok => Ok(Self::Grok(Grok::connect(boot)?)),
            Vendor::Santi => Ok(Self::Santi(Santi::connect(boot)?)),
            other => Err(Fault::new(
                Class::Policy,
                format!("adaptor not implemented for {other:?}"),
            )),
        }
    }

    pub fn identity(&self) -> (&str, Option<&str>) {
        match self {
            Self::Agy(s) => (&s.session, s.confirmed.as_deref()),
            Self::Codex(s) => (&s.thread, s.confirmed.as_deref()),
            Self::Grok(s) => (&s.session, s.confirmed.as_deref()),
            Self::Santi(s) => (&s.strand, s.confirmed.as_deref()),
        }
    }

    pub fn busy(&self) -> bool {
        match self {
            Self::Agy(s) => s.busy(),
            Self::Codex(s) => s.busy(),
            Self::Grok(s) => s.busy(),
            Self::Santi(s) => s.busy(),
        }
    }

    pub fn send(&mut self, text: &str) -> Outcome<Delivery> {
        match self {
            Self::Agy(s) => s.send(text),
            Self::Codex(s) => s.send(text),
            Self::Grok(s) => s.send(text),
            Self::Santi(s) => s.send(text),
        }
    }

    pub fn poll(&mut self) -> Option<Event> {
        match self {
            Self::Agy(s) => s.poll(),
            Self::Codex(s) => s.poll(),
            Self::Grok(s) => s.poll(),
            Self::Santi(s) => s.poll(),
        }
    }

    pub fn evidence(&mut self) -> Evidence {
        match self {
            Self::Agy(s) => s.evidence(),
            Self::Codex(s) => s.evidence(),
            Self::Grok(s) => s.evidence(),
            Self::Santi(s) => s.evidence(),
        }
    }

    pub fn shutdown(&mut self) {
        match self {
            Self::Agy(s) => s.shutdown(),
            Self::Codex(s) => s.shutdown(),
            Self::Grok(s) => s.shutdown(),
            Self::Santi(s) => s.shutdown(),
        }
    }
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Cause {
    Auth,
    Limited,
    Policy,
}

const PREFIX: &str = "policy refusal:";

fn prefixed(detail: &str) -> bool {
    detail
        .trim_start()
        .get(..PREFIX.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(PREFIX))
}

fn failure(error: &Value, vendor: Vendor) -> Event {
    let message = error.get("message").and_then(Value::as_str);
    let detail = error
        .as_str()
        .or(message.filter(|message| prefixed(message)))
        .map_or_else(|| error.to_string(), str::to_owned);
    report(detail, error, vendor)
}

pub(crate) fn classify(detail: String) -> Event {
    outcome(prose(&detail), detail)
}

fn report(detail: String, error: &Value, vendor: Vendor) -> Event {
    let cause = diagnose(error, vendor);
    let detail = if cause == Some(Cause::Auth) {
        rpc::enrich(vendor, detail)
    } else {
        detail
    };
    outcome(cause, detail)
}

fn outcome(cause: Option<Cause>, detail: String) -> Event {
    match cause {
        Some(Cause::Policy) if !prefixed(&detail) => Event::Failed(format!("{PREFIX} {detail}")),
        Some(Cause::Auth) => Event::Auth(detail),
        Some(Cause::Limited) => Event::Limited(detail),
        _ => Event::Failed(detail),
    }
}

fn diagnose(error: &Value, vendor: Vendor) -> Option<Cause> {
    let data = error.get("data");
    let nodes = [Some(error), data, data.and_then(|data| data.get("error"))];
    let fields = nodes.into_iter().flatten();
    let text = fields
        .clone()
        .flat_map(|node| {
            [
                node.as_str(),
                node["message"].as_str(),
                node["additionalDetails"].as_str(),
            ]
        })
        .flatten()
        .filter_map(prose)
        .max();
    if text == Some(Cause::Policy) {
        return text;
    }
    let structured = fields.filter_map(structure).max();
    let authentication =
        matches!(vendor, Vendor::Agy | Vendor::Grok) && number(&error["code"]) == Some(-32000);
    structured
        .or(authentication.then_some(Cause::Auth))
        .or(text)
}

fn structure(node: &Value) -> Option<Cause> {
    let info = &node["codexErrorInfo"];
    let upstream = info
        .as_object()
        .into_iter()
        .flat_map(|variants| variants.values())
        .filter_map(|variant| status(&variant["httpStatusCode"]))
        .max();
    let kind = ["type", "code", "reason", "codexErrorInfo"]
        .into_iter()
        .filter_map(|key| node[key].as_str())
        .filter_map(code)
        .max();
    let status = [
        "status",
        "statusCode",
        "status_code",
        "httpStatusCode",
        "code",
    ]
    .into_iter()
    .filter_map(|key| status(&node[key]))
    .max();
    kind.or(upstream).or(status)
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

fn code(value: &str) -> Option<Cause> {
    match value {
        "cyberPolicy"
        | "bioPolicy"
        | "misalignmentPolicyViolation"
        | "contentPolicyViolation"
        | "cyber_policy"
        | "bio_policy"
        | "misalignment_policy_violation"
        | "content_policy_violation"
        | "content_filter"
        | "safety_violation"
        | "moderation"
        | "moderation_blocked" => Some(Cause::Policy),
        "usageLimitExceeded"
        | "rateLimitExceeded"
        | "apiKeySpendLimitExceeded"
        | "projectSpendLimitExceeded"
        | "organizationSpendLimitExceeded"
        | "usage_limit_exceeded"
        | "rate_limit_exceeded"
        | "insufficient_quota"
        | "too_many_requests" => Some(Cause::Limited),
        "auth_required"
        | "authentication_error"
        | "invalid_api_key"
        | "unauthorized"
        | "unauthenticated" => Some(Cause::Auth),
        _ => None,
    }
}

fn prose(detail: &str) -> Option<Cause> {
    let lower = detail.to_ascii_lowercase();
    let words: Vec<_> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if policy(&words) {
        return Some(Cause::Policy);
    }
    if limited(&words) {
        return Some(Cause::Limited);
    }
    auth(&words).then_some(Cause::Auth)
}

fn policy(words: &[&str]) -> bool {
    words.contains(&"moderation")
        || words.windows(2).any(|pair| {
            matches!(
                pair,
                ["content", "policy" | "filter"]
                    | ["usage" | "cyber" | "bio", "policy"]
                    | ["cybersecurity", "risk"]
                    | ["safety", "policy" | "system"]
                    | ["policy", "refusal"]
            )
        })
        || words
            .windows(4)
            .any(|phrase| phrase == ["flagged", "for", "possible", "cybersecurity"])
}

fn limited(words: &[&str]) -> bool {
    words
        .iter()
        .any(|word| matches!(*word, "429" | "quota" | "ratelimit" | "ratelimited"))
        || words.windows(2).any(|pair| {
            matches!(
                pair,
                ["rate", "limit" | "limited" | "limiting" | "limits"]
                    | ["usage", "limit" | "cap"]
                    | ["billing" | "spend", "limit"]
            )
        })
        || words
            .windows(3)
            .any(|phrase| phrase == ["too", "many", "requests"])
}

fn auth(words: &[&str]) -> bool {
    words.iter().any(|word| {
        matches!(
            *word,
            "401"
                | "403"
                | "unauthenticated"
                | "unauthorized"
                | "login"
                | "signin"
                | "reauthenticate"
        )
    }) || words.windows(2).any(|pair| {
        matches!(
            pair,
            [
                "invalid" | "expired" | "missing",
                "token" | "credential" | "credentials" | "apikey"
            ] | ["auth" | "authentication", "failed" | "required" | "error"]
                | ["not", "authenticated"]
        )
    }) || words.windows(3).any(|phrase| {
        matches!(
            phrase,
            ["invalid" | "expired" | "missing", "api", "key"]
                | ["auth", "approval", "requested"]
                | ["not", "logged", "in"]
                | ["please" | "must", "log" | "sign", "in"]
        )
    })
}
