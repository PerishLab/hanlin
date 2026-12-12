use serde::{Deserialize, Serialize};

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Revision {
    pub name: String,
    pub revision: u64,
    pub reference: String,
    pub bytes: usize,
}

impl Revision {
    pub(crate) fn new(name: &str, revision: u64, body: &str) -> Self {
        Self {
            name: name.to_owned(),
            revision,
            reference: format!("{name}@{revision}"),
            bytes: body.len(),
        }
    }
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Material {
    #[serde(flatten)]
    pub info: Revision,
    pub body: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Selection {
    pub generation: u64,
    pub name: Option<String>,
}

impl Selection {
    pub(crate) fn initial(&self) -> bool {
        self.generation == 0
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Decision {
    pub generation: u64,
    pub reference: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Basis {
    pub declared: Vec<String>,
    #[serde(rename = "current_at_submission")]
    pub current: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Attempt {
    pub id: u64,
    pub binding: u64,
    pub decision: Decision,
}
