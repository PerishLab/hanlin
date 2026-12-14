pub mod receipt;
mod verification;
use super::{
    Audit, Binding, Caller, Delivery, Designation, Obligation, Observation, Origin, Post,
    Reassignment, Retrospective, State, Status,
};
use serde::{Deserialize, Serialize};
pub use verification::{Provision, Route, Settings, Source, Verification};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub seat: String,
    pub role: String,
    #[serde(default, with = "active")]
    pub active: Option<Binding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification: Option<Provision>,
}

mod active {
    use super::Binding;
    use super::receipt;
    use crate::model::{Snapshot, Vendor};
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de, ser};
    use serde_json::Value;

    pub(super) fn serialize<S: Serializer>(
        binding: &Option<Binding>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        if let Some(binding) = binding
            && binding.snapshot.selected().is_none()
        {
            let view = receipt::binding(binding).map_err(ser::Error::custom)?;
            return Some(view).serialize(serializer);
        }
        binding.serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Binding>, D::Error> {
        let Some(mut view) = Option::<Value>::deserialize(deserializer)? else {
            return Ok(None);
        };
        if let Some(snapshot) = view.get_mut("snapshot")
            && snapshot["entry"] == Snapshot::UNSTARTED
            && snapshot["vendor"].is_null()
        {
            snapshot["vendor"] = serde_json::to_value(Vendor::Agy).map_err(de::Error::custom)?;
            snapshot["model"] = Value::String(String::new());
        }
        serde_json::from_value(view).map_err(de::Error::custom)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub revision: u64,
    pub formation: String,
    pub goal: String,
    pub status: Status,
    pub sequence: u64,
    #[serde(default)]
    pub distinct: bool,
    #[serde(default)]
    pub verification: Option<bool>,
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
    #[serde(default, rename = "runner_active")]
    pub serving: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    pub unknowns: Vec<Observation>,
    #[serde(default)]
    pub progress: Vec<Progress>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde(rename = "supply_events")]
    pub supply: Vec<Audit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reassignments: Vec<Reassignment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "observer_template")]
    pub observer: Option<Designation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "close_review")]
    pub retrospective: Option<Retrospective>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    pub obligation: u64,
    pub seat: String,
    pub state: State,
    #[serde(rename = "created_at")]
    pub created: Option<u64>,
    #[serde(rename = "obligation_age_secs")]
    pub age: Option<u64>,
    #[serde(rename = "current_binding")]
    pub binding: Option<u64>,
    pub execution: Delivery,
    #[serde(rename = "latest_observation")]
    pub observation: Option<Receipt>,
    #[serde(rename = "observation_age_secs")]
    pub elapsed: Option<u64>,
    #[serde(rename = "current_failure")]
    pub failure: Option<Receipt>,
    #[serde(rename = "superseded_failure")]
    pub superseded: Option<Receipt>,
    #[serde(rename = "submission_binding")]
    pub submission: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    pub id: u64,
    #[serde(flatten)]
    pub source: Attribution,
    pub delivery: Delivery,
    pub at: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Attribution {
    pub binding: u64,
    pub obligation: Option<u64>,
}

impl From<&Observation> for Receipt {
    fn from(obs: &Observation) -> Self {
        Self {
            id: obs.id,
            source: Attribution {
                binding: obs.binding,
                obligation: obs.obligation,
            },
            delivery: obs.delivery,
            at: obs.at,
        }
    }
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
