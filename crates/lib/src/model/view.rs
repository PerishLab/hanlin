use super::{Audit, Binding, Caller, Obligation, Observation, Origin, Post, Status};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub seat: String,
    pub role: String,
    pub active: Option<Binding>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub revision: u64,
    pub formation: String,
    pub goal: String,
    pub status: Status,
    pub sequence: u64,
    pub caller: Option<Caller>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    pub seats: Vec<Slot>,
    pub waiting: Vec<Obligation>,
    #[serde(default)]
    pub blocked: Vec<Obligation>,
    pub reviews: Vec<Obligation>,
    pub awaiting: Vec<u64>,
    pub closable: bool,
    pub unknowns: Vec<Observation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde(rename = "supply_events")]
    pub supply: Vec<Audit>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Inbox {
    pub revision: u64,
    pub formation: String,
    pub reader: String,
    pub cursor: u64,
    pub sequence: u64,
    pub posts: Vec<Post>,
    pub obligations: Vec<Obligation>,
}
