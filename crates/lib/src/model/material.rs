use serde::Serialize;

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
