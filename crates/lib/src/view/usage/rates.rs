use crate::error::{Class, Fault, Outcome};
use crate::model::{Usage, Vendor};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Billing {
    #[default]
    Unpriced,
    Priced,
    Subscription,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Metered,
    Subscription,
}

#[derive(Clone, Debug, Default)]
pub struct Card {
    rules: Vec<Rule>,
}

#[derive(Clone, Debug)]
pub struct Rule {
    needle: String,
    kind: Kind,
    pub currency: Option<String>,
    input: Option<f64>,
    cached: Option<f64>,
    written: Option<f64>,
    output: Option<f64>,
    reasoning: Option<f64>,
    pub(super) absorb: Option<bool>,
    pub(super) writes: Option<bool>,
    pub(super) carve: Option<bool>,
}

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    rates: Form,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Form {
    List(Vec<Row>),
    Map(BTreeMap<String, Row>),
}

impl Default for Form {
    fn default() -> Self {
        Self::List(Vec::new())
    }
}

#[derive(Deserialize)]
struct Row {
    #[serde(rename = "match")]
    needle: Option<String>,
    billing: Option<String>,
    currency: Option<String>,
    input: Option<f64>,
    cached: Option<f64>,
    #[serde(rename = "cache_write")]
    written: Option<f64>,
    output: Option<f64>,
    reasoning: Option<f64>,
    #[serde(rename = "input_includes_cached")]
    absorb: Option<bool>,
    #[serde(rename = "input_includes_cache_write")]
    writes: Option<bool>,
    #[serde(rename = "output_includes_reasoning")]
    carve: Option<bool>,
}

impl Card {
    pub fn open(home: &Path, extra: Option<&Path>) -> Outcome<Self> {
        match extra {
            Some(path) => load(path, true),
            None => load(&home.join("rates.toml"), false),
        }
    }

    pub fn pick(&self, vendor: Vendor, model: &str) -> Option<&Rule> {
        let key = format!("{}:{model}", vendor.tag());
        let mut best: Option<(&Rule, usize)> = None;
        for rule in &self.rules {
            let Some(score) = score(&rule.needle, &key) else {
                continue;
            };
            if best.is_none_or(|(_, prior)| score > prior) {
                best = Some((rule, score));
            }
        }
        best.map(|(rule, _)| rule)
    }
}

impl Rule {
    pub fn billing(&self) -> Billing {
        match self.kind {
            Kind::Subscription => Billing::Subscription,
            Kind::Metered => Billing::Priced,
        }
    }

    pub fn cost(&self, usage: &Usage) -> Option<f64> {
        if self.kind == Kind::Subscription {
            return None;
        }
        Some(price(self, usage))
    }
}

fn load(path: &Path, required: bool) -> Outcome<Card> {
    match fs::read_to_string(path) {
        Ok(raw) => parse(&raw),
        Err(err) if err.kind() == ErrorKind::NotFound && !required => Ok(Card::default()),
        Err(_) if required && !path.exists() => Err(Fault::new(
            Class::Missing,
            format!("missing rate card: {}", path.display()),
        )),
        Err(err) => Err(Fault::new(
            Class::Input,
            format!("read rate card {}: {err}", path.display()),
        )),
    }
}

fn parse(raw: &str) -> Outcome<Card> {
    let file: File = toml::from_str(raw)
        .map_err(|err| Fault::new(Class::Input, format!("parse rate card: {err}")))?;
    Ok(Card { rules: file.into() })
}

impl From<File> for Vec<Rule> {
    fn from(file: File) -> Self {
        match file.rates {
            Form::List(rows) => rows.into_iter().filter_map(Row::listed).collect(),
            Form::Map(map) => map
                .into_iter()
                .filter_map(|(key, row)| row.named(key))
                .collect(),
        }
    }
}

impl Row {
    fn listed(self) -> Option<Rule> {
        let needle = self.needle.as_deref()?.trim().to_owned();
        if needle.is_empty() {
            return None;
        }
        Some(self.build(needle))
    }

    fn named(self, key: String) -> Option<Rule> {
        let needle = key.trim();
        if needle.is_empty() {
            return None;
        }
        Some(self.build(needle.to_owned()))
    }

    fn build(self, needle: String) -> Rule {
        let kind = match self.billing.as_deref().map(str::trim) {
            Some("subscription") => Kind::Subscription,
            _ => Kind::Metered,
        };
        Rule {
            needle,
            kind,
            currency: self.currency.filter(|c| !c.trim().is_empty()),
            input: self.input,
            cached: self.cached,
            written: self.written,
            output: self.output,
            reasoning: self.reasoning,
            absorb: self.absorb,
            writes: self.writes,
            carve: self.carve,
        }
    }
}

fn score(pattern: &str, key: &str) -> Option<usize> {
    if pattern == key {
        return Some(usize::MAX);
    }
    let prefix = pattern.strip_suffix('*')?;
    key.starts_with(prefix).then_some(prefix.len())
}

fn price(rule: &Rule, usage: &Usage) -> f64 {
    let input = usage.input.unwrap_or(0);
    let cached = usage.cached.unwrap_or(0);
    let written = usage.written.unwrap_or(0);
    let output = usage.output.unwrap_or(0);
    let reasoning = usage.reasoning.unwrap_or(0);
    let uncached = if rule.absorb.unwrap_or(true) {
        input.saturating_sub(cached)
    } else {
        input
    };
    let regular = if rule.carve.unwrap_or(false) {
        output.saturating_sub(reasoning)
    } else {
        output
    };
    let base = rule.input.unwrap_or(0.0);
    let read = rule.cached.unwrap_or(base);
    let store = rule.written.unwrap_or(base);
    let emit = rule.output.unwrap_or(0.0);
    let think = rule.reasoning.unwrap_or(emit);
    let sum = uncached as f64 * base
        + cached as f64 * read
        + written as f64 * store
        + regular as f64 * emit
        + reasoning as f64 * think;
    sum / 1_000_000.0
}
