use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    Agy,
    Codex,
    Claude,
    Grok,
}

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
}

impl Tier {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Standard => "standard",
            Self::Heavy => "heavy",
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
}

impl Template {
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
    #[serde(default)]
    pub inflight: BTreeSet<u64>,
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
pub struct Caller {
    pub vendor: Vendor,
    pub target: String,
    pub cursor: u64,
    pub digest: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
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
    #[serde(default)]
    pub distinct: bool,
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
    pub seats: Vec<Slot>,
    pub waiting: Vec<Obligation>,
    pub reviews: Vec<Obligation>,
    pub awaiting: Vec<u64>,
    pub closable: bool,
    pub unknowns: Vec<Observation>,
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
