use super::{Candidate, Policy, Tier};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub type Pin = (Vendor, String, Option<String>);

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Constraint {
    Vendor(Vendor),
    Pin(Pin),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    Agy,
    Codex,
    Claude,
    Grok,
    Santi,
}

impl Vendor {
    pub(crate) fn tag(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Grok => "grok",
            Self::Santi => "santi",
        }
    }
}

pub fn lineage(vendor: Vendor, model: &str) -> String {
    match vendor {
        Vendor::Codex => "gpt".to_owned(),
        Vendor::Claude => "claude".to_owned(),
        Vendor::Grok => "grok".to_owned(),
        Vendor::Agy => {
            let lower = model.to_ascii_lowercase();
            if lower.contains("claude") {
                "claude".to_owned()
            } else if lower.contains("gpt") {
                "gpt".to_owned()
            } else if lower.contains("gemini") {
                "gemini".to_owned()
            } else {
                "agy".to_owned()
            }
        }
        Vendor::Santi => {
            let family = model
                .split('/')
                .nth(1)
                .map(str::to_ascii_lowercase)
                .filter(|s| !s.is_empty());
            match family.as_deref() {
                Some("gpt" | "openai" | "o1" | "o3" | "o4") => "gpt".to_owned(),
                Some("gemini" | "google") => "gemini".to_owned(),
                Some("claude" | "anthropic") => "claude".to_owned(),
                Some("grok" | "xai") => "grok".to_owned(),
                Some("kimi" | "moonshot") => "kimi".to_owned(),
                Some("glm" | "zhipu") => "glm".to_owned(),
                Some(other) => other.to_owned(),
                None => "santi".to_owned(),
            }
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

impl Snapshot {
    pub(crate) const UNSTARTED: &str = "unstarted";

    pub(crate) fn selected(&self) -> Option<&Self> {
        (self.entry != Self::UNSTARTED).then_some(self)
    }

    pub fn lineage(&self) -> String {
        lineage(self.vendor, &self.model)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Quota {
    pub evidence: u64,
    #[serde(rename = "retry_at")]
    pub retry: u64,
    #[serde(rename = "provider_reset")]
    pub reset: bool,
    pub strikes: u8,
    pub trial: Option<Trial>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Trial {
    pub formation: String,
    pub seat: String,
    pub binding: u64,
    pub evidence: u64,
    #[serde(rename = "reserved_until")]
    pub until: u64,
    pub started: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    Selected,
    Skipped,
    Exhausted,
    #[serde(rename = "trial_reserved")]
    Reserved,
    #[serde(rename = "trial_started")]
    Probing,
    #[serde(rename = "trial_inconclusive")]
    Inconclusive,
    Recovered,
    Rerouted,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Audit {
    pub id: u64,
    pub formation: String,
    pub seat: String,
    pub binding: u64,
    pub at: u64,
    pub kind: Disposition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "previous_binding")]
    pub previous: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation: Option<u64>,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provenance {
    Automatic,
    Seat,
    Request,
    Binding,
    Reassignment,
    Relaxed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    Initial,
    Rebind,
    Reroute,
    Substitute,
    Reassign,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Exclusion {
    Unhealthy,
    Vendor,
    Pin,
    Failed,
    Distinct,
    Preference,
    Quota,
    Verifier,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Census {
    pub route: Method,
    pub previous: Option<u64>,
    pub source: Provenance,
    pub constraint: Option<Constraint>,
    pub relaxed: Option<Vendor>,
    pub distinct: bool,
    pub eligible: usize,
    pub excluded: BTreeMap<Exclusion, usize>,
}
