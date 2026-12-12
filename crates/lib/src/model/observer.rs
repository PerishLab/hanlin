use super::Tier;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

pub const OBSERVER: &str = "observer";
pub const SCOPE: &str = "HANLIN_OBSERVER";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Observer {
    pub enabled: bool,
    pub tier: Tier,
    #[serde(rename = "after_secs")]
    pub after: u64,
    #[serde(rename = "cooldown_secs")]
    pub interval: u64,
    pub(crate) watermark: Watermark,
    pub(crate) wake: Option<u64>,
    pub(crate) flight: Option<u64>,
}

impl Default for Observer {
    fn default() -> Self {
        Self {
            enabled: true,
            tier: Tier::Standard,
            after: 720,
            interval: 180,
            watermark: Watermark::default(),
            wake: None,
            flight: None,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Watermark {
    pub observation: u64,
    pub bindings: BTreeSet<u64>,
    pub reviews: BTreeSet<u64>,
    pub blocks: BTreeSet<u64>,
    pub post: u64,
    #[serde(rename = "progress_timeouts")]
    pub timers: BTreeMap<u64, Timeout>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Timeout {
    pub binding: Option<u64>,
    pub observation: Option<u64>,
    pub bucket: u64,
}

pub(crate) fn epoch(time: SystemTime) -> Option<u64> {
    u64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}
