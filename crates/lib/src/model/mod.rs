mod evaluation;
mod material;
mod origin;
mod reassignment;
mod supply;
mod transition;
mod usage;
mod view;
mod window;
pub(crate) mod wire;

pub use evaluation::{Assessment, Classification, Dispatch, Evaluator, Proof};
pub(crate) use material::Selection;
pub use material::{Attempt, Basis, Decision, Material, Revision};
pub use transition::escalation::{Callback, Escalation, Reminder, Watch};
pub use transition::mention::{Request, Signal};
pub use transition::{Change, Transition};
pub use usage::Usage;
pub use window::{Timing, Window};

pub const SCOUT: &str = "HANLIN_SCOUT";
pub use origin::Origin;
pub use reassignment::{Plan, Reassignment};
pub use view::receipt;
pub use view::{Attribution, Inbox, Progress, Receipt, Slot, View};
pub use view::{Provision, Route, Settings, Source, Verification};

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
pub use supply::{Audit, Constraint, Disposition, Pin, Snapshot, Template, Vendor, lineage};
pub use supply::{Census, Exclusion, Method, Provenance, Quota, Trial};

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

impl Candidate {
    pub fn lineage(&self) -> String {
        lineage(self.vendor, &self.model)
    }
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
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) flights: BTreeMap<u64, u64>,
    pub snapshot: Snapshot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub constraint: Option<Constraint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<Census>,
    #[serde(default = "layer", skip_serializing_if = "layered")]
    pub depth: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sponsor: Option<u64>,
    #[serde(default, skip_serializing_if = "idle")]
    pub survey: bool,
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
    pub(crate) verification: Option<Verification>,
    #[serde(default, skip_serializing_if = "idle")]
    pub(crate) managed: bool,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification: Option<bool>,
    #[serde(default = "allowance")]
    pub repairs: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "business_settled_at")]
    pub settlement: Option<u64>,
    #[serde(default, skip_serializing_if = "idle")]
    pub assist: bool,
    #[serde(default, skip_serializing_if = "Selection::initial")]
    pub(crate) decision: Selection,
}

fn layer() -> u8 {
    1
}

fn layered(depth: &u8) -> bool {
    *depth == 1
}

fn idle(flag: &bool) -> bool {
    !*flag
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

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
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
    Relieved,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Continuation {
    pub predecessor: u64,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blockage {
    #[serde(rename = "policy_refusal")]
    Policy,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Refusal {
    pub classification: Blockage,
    pub binding: u64,
    pub observation: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor: Option<Vendor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    pub detail: String,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification: Option<Route>,
    #[serde(
        default,
        rename = "investigation_of",
        skip_serializing_if = "Option::is_none"
    )]
    pub investigation: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuation: Option<Continuation>,
    pub author: Option<u64>,
    pub worker: Option<String>,
    pub verdict: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) rejection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<Timing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) dispatcher: Option<Dispatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) judged: Option<u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) blocks: BTreeMap<u64, String>,
    #[serde(
        default,
        rename = "policy_refusal",
        skip_serializing_if = "Option::is_none"
    )]
    pub refusal: Option<Refusal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relief: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "decision_basis")]
    pub basis: Option<Basis>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde(rename = "decision_dispatches")]
    pub attempts: Vec<Attempt>,
}

impl Obligation {
    pub(crate) fn parent(&self) -> Option<u64> {
        self.investigation
            .or(self.continuation.as_ref().map(|link| link.predecessor))
            .or(self.against)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Relief {
    pub id: u64,
    pub formation: String,
    pub obligation: u64,
    pub substitute: u64,
    #[serde(
        default,
        rename = "substitute_formation",
        skip_serializing_if = "String::is_empty"
    )]
    pub other: String,
    pub reason: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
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
    Policy,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Ledger {
    pub version: u32,
    pub revision: u64,
    pub counter: u64,
    pub templates: BTreeMap<String, Template>,
    pub formations: BTreeMap<String, Formation>,
    pub posts: Vec<Post>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub requests: BTreeMap<u64, Request>,
    pub cursors: BTreeMap<String, u64>,
    pub obligations: BTreeMap<u64, Obligation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<Transition>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub watches: BTreeMap<u64, Watch>,
    pub observations: Vec<Observation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assessments: Vec<Assessment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reliefs: Vec<Relief>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub materials: BTreeMap<String, BTreeMap<String, BTreeMap<u64, String>>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub quotas: BTreeMap<String, Quota>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde(rename = "supply_events")]
    pub supply: Vec<Audit>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reassignments: BTreeMap<String, Reassignment>,
}

pub(crate) fn epoch(time: SystemTime) -> Option<u64> {
    u64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}
