use super::Tier;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub const OBSERVER: &str = "observer";
pub const SCOPE: &str = "HANLIN_OBSERVER";
pub const THRESHOLD: u64 = 600;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Observer {
    pub enabled: bool,
    pub tier: Tier,
    #[serde(rename = "after_secs")]
    pub after: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<Designation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<Retrospective>,
}

impl Default for Observer {
    fn default() -> Self {
        Self {
            enabled: true,
            tier: Tier::Standard,
            after: THRESHOLD,
            template: None,
            review: None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Designation {
    pub name: String,
    pub source: Provenance,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provenance {
    Deployment,
    Formation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Disabled,
    Skipped,
    Preparing,
    Sending,
    #[serde(rename = "completed_with_findings")]
    Findings,
    #[serde(rename = "completed_without_findings")]
    Silent,
    Failed,
    #[serde(rename = "timed_out")]
    Timeout,
    Unknown,
}

impl Verdict {
    pub(crate) fn pending(self) -> bool {
        matches!(self, Self::Preparing | Self::Sending)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Retrospective {
    pub id: u64,
    pub outcome: Verdict,
    #[serde(rename = "business_elapsed_ms")]
    pub elapsed: Option<u64>,
    pub deadline: Option<u64>,
    pub binding: Option<u64>,
    pub post: Option<u64>,
    pub detail: Option<String>,
    #[serde(default)]
    pub receipt: Option<Times>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[serde(rename = "scope_changed")]
    pub outdated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "last_startup_failure")]
    pub(crate) failure: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) report: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) through: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "settled_at")]
    pub(crate) settlement: Option<u64>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Times {
    #[serde(rename = "started_at")]
    pub start: Option<u64>,
    #[serde(rename = "evidence_at")]
    pub evidence: Option<u64>,
    #[serde(rename = "received_at")]
    pub received: Option<u64>,
    #[serde(rename = "turn_ended_at")]
    pub end: Option<u64>,
    #[serde(rename = "disposed_at")]
    pub disposed: Option<u64>,
    #[serde(rename = "report_wait_ms")]
    pub wait: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Review {
    pub id: u64,
    pub outcome: Verdict,
}

pub(crate) fn epoch(time: SystemTime) -> Option<u64> {
    u64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}
