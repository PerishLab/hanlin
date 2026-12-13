use super::{Constraint, Delivery, Duty, Pin, Tier};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub confirmation: String,
    pub obligation: u64,
    pub formation: String,
    pub seat: String,
    pub duty: Duty,
    pub role: String,
    pub template: String,
    pub tier: Tier,
    pub cwd: PathBuf,
    pub distinct: bool,
    #[serde(rename = "previous_binding")]
    pub previous: u64,
    #[serde(rename = "previous_constraint")]
    pub deployment: Option<Constraint>,
    #[serde(rename = "previous_candidate")]
    pub prior: Option<Pin>,
    #[serde(rename = "last_delivery")]
    pub delivery: Option<Delivery>,
    pub observation: Option<u64>,
    pub requested: Constraint,
    pub candidate: Pin,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Reassignment {
    #[serde(flatten)]
    pub plan: Plan,
    pub binding: u64,
}
