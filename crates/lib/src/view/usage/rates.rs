use super::reconcile::accounting::Layout;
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
    pub(super) source: Option<&'static str>,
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
        self.estimate(
            usage,
            Layout {
                reads: self.absorb,
                writes: self.writes,
                reasoning: self.carve,
            },
        )
    }

    pub(super) fn quote(&self, vendor: Vendor, usage: &Usage, strict: bool) -> Option<f64> {
        let layout = Layout::new(vendor, Some(self));
        if strict {
            self.calculate(usage, layout)
        } else {
            self.estimate(usage, layout)
        }
    }

    fn estimate(&self, usage: &Usage, mut layout: Layout) -> Option<f64> {
        layout.reads.get_or_insert(true);
        layout
            .writes
            .get_or_insert(self.written.is_none() && usage.written.is_none());
        layout
            .reasoning
            .get_or_insert(self.reasoning.is_none() && usage.reasoning.is_none());
        self.calculate(usage, layout)
    }

    fn calculate(&self, usage: &Usage, layout: Layout) -> Option<f64> {
        if self.kind != Kind::Metered || self.currency.is_none() || usage.vacant() {
            return None;
        }
        let inbound = subtotal(
            (usage.input, self.input),
            &[
                (usage.cached, self.cached, layout.reads),
                (usage.written, self.written, layout.writes),
            ],
        )?;
        let outbound = subtotal(
            (usage.output, self.output),
            &[(usage.reasoning, self.reasoning, layout.reasoning)],
        )?;
        let amount = (inbound + outbound) / 1_000_000.0;
        amount.is_finite().then_some(amount)
    }
}

type Part = (Option<u64>, Option<f64>, Option<bool>);

fn subtotal((mut remaining, base): (Option<u64>, Option<f64>), parts: &[Part]) -> Option<f64> {
    let mut sum = 0.0;
    for &(count, rate, included) in parts {
        let rate = rate.or(base);
        match (included, count, remaining) {
            (_, Some(0), _) => continue,
            (Some(true), None, _) if rate == base => continue,
            (None, _, _) if base != Some(0.0) => return None,
            (Some(true), _, Some(total)) => remaining = Some(total.checked_sub(count?)?),
            _ => {}
        }
        sum += price(count, rate)?;
    }
    Some(sum + price(remaining, base)?)
}

fn price(count: Option<u64>, rate: Option<f64>) -> Option<f64> {
    if count == Some(0) || rate == Some(0.0) {
        return Some(0.0);
    }
    Some(count? as f64 * rate?)
}

fn load(path: &Path, required: bool) -> Outcome<Card> {
    match fs::read_to_string(path) {
        Ok(raw) => {
            let file: File = toml::from_str(&raw)
                .map_err(|_| Fault::new(Class::Input, "cannot parse rate card"))?;
            Ok(Card {
                rules: file.into(),
                source: Some(if required {
                    "explicit_loaded"
                } else {
                    "default_loaded"
                }),
            })
        }
        Err(err) if err.kind() == ErrorKind::NotFound && !required => Ok(Card {
            source: Some("default_missing"),
            ..Card::default()
        }),
        Err(err) if err.kind() == ErrorKind::NotFound => {
            Err(Fault::new(Class::Missing, "missing rate card"))
        }
        Err(err) => Err(Fault::new(
            Class::Input,
            format!("read rate card: {}", err.kind()),
        )),
    }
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
