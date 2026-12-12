use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dispatch {
    Coordinator,
    Promotion,
    Binding(u64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Evaluator {
    Coordinator,
    Binding(u64),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Classification {
    Defect,
    Praise,
    #[serde(rename = "runtime_failure")]
    Runtime,
    Exploration,
    Unattributed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Proof {
    Observation(u64),
    Submission,
    Judgment,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Assessment {
    pub id: u64,
    pub original: u64,
    pub obligation: u64,
    pub subject: u64,
    pub evaluator: Evaluator,
    pub at: u64,
    pub key: String,
    pub classification: Classification,
    #[serde(
        default,
        rename = "defect_type",
        skip_serializing_if = "Option::is_none"
    )]
    pub defect: Option<String>,
    pub detail: String,
    pub proof: Proof,
    pub supersedes: Option<u64>,
}
