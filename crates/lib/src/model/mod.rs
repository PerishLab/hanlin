mod origin;
mod supply;
mod usage;
mod view;
mod window;

pub use usage::Usage;
pub use window::{Timing, Window};

pub use origin::Origin;
pub use view::{Inbox, Slot, View};

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
pub use supply::{Pin, Vendor};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    #[default]
    Autonomous,
    Inherit,
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Light,
    #[default]
    Standard,
    Heavy,
    Leader,
}

impl Tier {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Standard => "standard",
            Self::Heavy => "heavy",
            Self::Leader => "leader",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub vendor: Vendor,
    pub model: String,
    #[serde(default)]
    pub effort: Option<String>,
    pub healthy: bool,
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
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lifecycle {
    Active,
    Released,
    Stale,
    Revoked,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Activity {
    Idle,
    Running,
    Waiting,
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub id: u64,
    pub worker: String,
    pub role: String,
    pub session: Option<String>,
    pub lifecycle: Lifecycle,
    pub activity: Activity,
    #[serde(default, rename = "inflight")]
    pub outstanding: BTreeSet<u64>,
    pub snapshot: Snapshot,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Seat {
    pub name: String,
    pub role: String,
    #[serde(default)]
    pub template: Option<String>,
    #[serde(default)]
    pub tier: Option<Tier>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Tier>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor: Option<Vendor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<Pin>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    #[serde(default)]
    pub delivered: BTreeSet<u64>,
    pub current: Option<u64>,
    pub history: Vec<Binding>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Open,
    Closed,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Held<T> {
    pub event: T,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Caller {
    pub vendor: Vendor,
    pub target: String,
    pub cursor: u64,
    pub digest: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<Held<u64>>,
    #[serde(
        default,
        rename = "helddigest",
        skip_serializing_if = "Option::is_none"
    )]
    pub withheld: Option<Held<String>>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Formation {
    pub id: String,
    pub goal: String,
    pub status: Status,
    pub sequence: u64,
    pub seats: BTreeMap<String, Seat>,
    #[serde(default)]
    pub caller: Option<Caller>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    #[serde(default)]
    pub distinct: bool,
    #[serde(default = "allowance")]
    pub repairs: usize,
}

pub fn allowance() -> usize {
    1
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Post {
    pub id: u64,
    pub formation: String,
    pub sequence: u64,
    #[serde(default)]
    pub reference: String,
    pub author: String,
    pub binding: Option<u64>,
    pub key: String,
    pub body: String,
    pub mentions: Vec<String>,
    #[serde(default)]
    pub reply: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Duty {
    Implement,
    Repair,
    Verify,
    Decide,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Pending,
    Blocked,
    Submitted,
    Approved,
    Rejected,
    Canceled,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Obligation {
    pub id: u64,
    pub formation: String,
    pub seat: String,
    pub duty: Duty,
    pub state: State,
    pub summary: String,
    pub post: Option<u64>,
    pub artifact: Option<String>,
    pub against: Option<u64>,
    pub author: Option<u64>,
    pub worker: Option<String>,
    pub verdict: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<Timing>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Delivery {
    Queued,
    Accepted,
    Started,
    Completed,
    Unknown,
    Failed,
    Limited,
    Auth,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    pub id: u64,
    pub formation: String,
    pub seat: String,
    pub binding: u64,
    pub obligation: Option<u64>,
    pub delivery: Delivery,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    #[serde(
        default,
        rename = "elapsed_ms",
        skip_serializing_if = "Option::is_none"
    )]
    pub elapsed: Option<u64>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Ledger {
    pub version: u32,
    pub revision: u64,
    pub counter: u64,
    pub templates: BTreeMap<String, Template>,
    pub formations: BTreeMap<String, Formation>,
    pub posts: Vec<Post>,
    pub cursors: BTreeMap<String, u64>,
    pub obligations: BTreeMap<u64, Obligation>,
    pub observations: Vec<Observation>,
}
