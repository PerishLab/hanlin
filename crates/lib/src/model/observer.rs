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
    pub review: Option<Retrospective>,
}

impl Default for Observer {
    fn default() -> Self {
        Self {
            enabled: true,
            tier: Tier::Standard,
            after: THRESHOLD,
            review: None,
        }
    }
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

pub(crate) fn epoch(time: SystemTime) -> Option<u64> {
    u64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}
