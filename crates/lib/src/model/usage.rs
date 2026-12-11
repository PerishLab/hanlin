use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<u64>,
    #[serde(
        default,
        rename = "cache_write",
        skip_serializing_if = "Option::is_none"
    )]
    pub written: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
}

impl Usage {
    pub fn vacant(&self) -> bool {
        blank(self.input, self.cached, self.output)
            && blank(self.reasoning, self.written, self.total)
    }

    pub fn present(self) -> Option<Self> {
        (!self.vacant()).then_some(self)
    }

    pub fn delta(&self, base: &Self) -> Self {
        Self {
            input: sub(self.input, base.input),
            cached: sub(self.cached, base.cached),
            output: sub(self.output, base.output),
            reasoning: sub(self.reasoning, base.reasoning),
            written: sub(self.written, base.written),
            total: sub(self.total, base.total),
        }
    }

    pub fn merge(&mut self, other: &Self) {
        self.input = add(self.input, other.input);
        self.cached = add(self.cached, other.cached);
        self.output = add(self.output, other.output);
        self.reasoning = add(self.reasoning, other.reasoning);
        self.written = add(self.written, other.written);
        self.total = add(self.total, other.total);
    }
}

fn blank(a: Option<u64>, b: Option<u64>, c: Option<u64>) -> bool {
    a.is_none() && b.is_none() && c.is_none()
}

fn sub(cur: Option<u64>, base: Option<u64>) -> Option<u64> {
    match (cur, base) {
        (None, None) => None,
        (c, b) => Some(c.unwrap_or(0).saturating_sub(b.unwrap_or(0))),
    }
}

fn add(left: Option<u64>, right: Option<u64>) -> Option<u64> {
    match (left, right) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(0).saturating_add(b.unwrap_or(0))),
    }
}
