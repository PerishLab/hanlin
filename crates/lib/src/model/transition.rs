pub(super) mod escalation;
pub(super) mod mention;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    pub id: u64,
    pub obligation: u64,
    pub binding: Option<u64>,
    pub at: u64,
    #[serde(flatten)]
    pub change: Change,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    Submitted,
    Blocked,
    Resumed {
        block: Option<u64>,
        post: Option<u64>,
    },
    Approved {
        target: Option<u64>,
    },
    Rejected {
        target: Option<u64>,
    },
}
