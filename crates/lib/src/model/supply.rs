use super::{Candidate, Policy, Tier};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub type Pin = (Vendor, String, Option<String>);

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    Agy,
    Codex,
    Claude,
    Grok,
}

impl Vendor {
    pub(crate) fn tag(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Grok => "grok",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Template {
    pub name: String,
    pub summary: String,
    pub supply: Vec<Candidate>,
    pub cursor: usize,
    #[serde(default)]
    pub tiers: BTreeMap<Tier, Vec<Candidate>>,
    #[serde(default)]
    pub cursors: BTreeMap<Tier, usize>,
    #[serde(default)]
    pub policy: Policy,
    #[serde(default)]
    pub charter: String,
    #[serde(default)]
    pub charters: BTreeMap<Tier, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

impl Template {
    pub fn charter(&self, tier: Tier) -> Option<String> {
        let local = self.charters.get(&tier).map_or("", |text| text.trim());
        let text = [self.charter.trim(), local]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        (!text.is_empty()).then_some(text)
    }

    pub fn pool(&self, tier: Tier) -> &[Candidate] {
        if let Some(list) = self.tiers.get(&tier) {
            return list;
        }
        if tier == Tier::Standard && !self.supply.is_empty() {
            return &self.supply;
        }
        &[]
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub template: String,
    #[serde(default)]
    pub tier: Tier,
    pub vendor: Vendor,
    pub model: String,
    #[serde(default)]
    pub effort: Option<String>,
    pub entry: String,
    pub confirmed: Option<String>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    #[serde(default)]
    pub policy: Policy,
    #[serde(default)]
    pub charter: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}
