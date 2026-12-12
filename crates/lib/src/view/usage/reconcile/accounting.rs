use super::super::rates::Rule;
use crate::model::{Usage, Vendor};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub(in crate::view::usage) struct Layout {
    #[serde(rename = "cache_read_in_input")]
    pub reads: Option<bool>,
    #[serde(rename = "cache_write_in_input")]
    pub writes: Option<bool>,
    #[serde(rename = "reasoning_in_output")]
    pub reasoning: Option<bool>,
}

impl Layout {
    pub fn new(vendor: Vendor, rule: Option<&Rule>) -> Self {
        let codex = (vendor == Vendor::Codex).then_some(true);
        Self {
            reads: rule.and_then(|r| r.absorb).or(codex),
            writes: rule.and_then(|r| r.writes).or(codex),
            reasoning: rule.and_then(|r| r.carve).or(codex),
        }
    }

    pub fn compare(self, raw: &Usage) -> Comparable {
        let read = (raw.cached, self.reads);
        let write = (raw.written, self.writes);
        let reasoning = (raw.reasoning, self.reasoning);
        let (input, uncached) = axis(raw.input, &[read, write]);
        let (output, regular) = axis(raw.output, &[reasoning]);
        Comparable {
            input,
            uncached,
            output,
            regular,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub(in crate::view::usage) struct Comparable {
    pub input: Option<u64>,
    pub uncached: Option<u64>,
    pub output: Option<u64>,
    #[serde(rename = "non_reasoning")]
    pub regular: Option<u64>,
}

fn axis(base: Option<u64>, parts: &[(Option<u64>, Option<bool>)]) -> (Option<u64>, Option<u64>) {
    let Some(base) = base else {
        return (None, None);
    };
    let valid = parts.iter().try_fold(base, |left, (count, includes)| {
        if *includes == Some(true) {
            left.checked_sub(count.unwrap_or(0))
        } else {
            Some(left)
        }
    });
    if valid.is_none() {
        return (None, None);
    }
    let total = parts
        .iter()
        .try_fold(base, |sum, &part| sum.checked_add(component(part, false)?));
    let residual = parts
        .iter()
        .try_fold(base, |left, &part| left.checked_sub(component(part, true)?));
    (total, residual)
}

fn component(part: (Option<u64>, Option<bool>), included: bool) -> Option<u64> {
    match part {
        (Some(0), _) => Some(0),
        (_, Some(layout)) if layout != included => Some(0),
        (count, Some(_)) => count,
        (_, None) => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Accounting {
    #[serde(rename = "raw_field_turns")]
    pub(super) coverage: Coverage,
    pub(super) comparable: Measures,
}

impl Accounting {
    pub(in crate::view::usage) fn observe(&mut self, raw: &Usage, comparable: Comparable) {
        self.coverage.add(raw);
        self.comparable.input.add(comparable.input);
        self.comparable.uncached.add(comparable.uncached);
        self.comparable.output.add(comparable.output);
        self.comparable.regular.add(comparable.regular);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(super) struct Coverage {
    pub input: u64,
    pub cached: u64,
    #[serde(rename = "cache_write")]
    pub written: u64,
    pub output: u64,
    pub reasoning: u64,
    pub total: u64,
}

impl Coverage {
    fn add(&mut self, raw: &Usage) {
        self.input += u64::from(raw.input.is_some());
        self.cached += u64::from(raw.cached.is_some());
        self.written += u64::from(raw.written.is_some());
        self.output += u64::from(raw.output.is_some());
        self.reasoning += u64::from(raw.reasoning.is_some());
        self.total += u64::from(raw.total.is_some());
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(super) struct Measures {
    pub input: Measure,
    pub uncached: Measure,
    pub output: Measure,
    #[serde(rename = "non_reasoning")]
    pub regular: Measure,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(super) struct Measure {
    pub turns: u64,
    pub tokens: Option<u128>,
}

impl Measure {
    fn add(&mut self, tokens: Option<u64>) {
        if let Some(tokens) = tokens {
            self.turns += 1;
            *self.tokens.get_or_insert(0) += u128::from(tokens);
        }
    }
}
