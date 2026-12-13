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

impl Decision {
    pub(crate) fn follows(&self, prior: &Self) -> bool {
        (self.generation, self.revision()) > (prior.generation, prior.revision())
    }

    fn revision(&self) -> Option<u64> {
        let (_, revision) = self.reference.as_deref()?.rsplit_once('@')?;
        revision.parse().ok()
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Basis {
    pub declared: Vec<String>,
    #[serde(rename = "current_at_submission")]
    pub current: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "generation_at_submission")]
    pub generation: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "declared_matches_current")]
    pub matches: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<Comparison>,
}

impl Basis {
    pub(crate) fn changed(&self, current: &Decision) -> bool {
        self.current != current.reference
            || self
                .generation
                .is_some_and(|generation| generation != current.generation)
    }

    pub(crate) fn matches(current: &Decision, declared: &[String]) -> Option<bool> {
        current
            .reference
            .as_ref()
            .filter(|_| !declared.is_empty())
            .map(|reference| declared.contains(reference))
    }

    pub(crate) fn compare(
        submission: Option<&Self>,
        current: Decision,
        dispatch: Option<Decision>,
    ) -> Comparison {
        Comparison {
            advanced: dispatch.as_ref().map(|prior| *prior != current),
            changed: submission.map(|basis| basis.changed(&current)),
            matches: submission.and_then(|basis| Self::matches(&current, &basis.declared)),
            current,
            dispatch,
        }
    }

    pub(crate) fn review(
        submission: Option<Self>,
        current: Decision,
        dispatch: Option<Decision>,
    ) -> Review {
        Review {
            comparison: Self::compare(submission.as_ref(), current, dispatch),
            submission,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    pub current: Decision,
    #[serde(rename = "review_dispatch")]
    pub dispatch: Option<Decision>,
    #[serde(rename = "changed_since_dispatch")]
    pub advanced: Option<bool>,
    #[serde(rename = "changed_since_submission")]
    pub changed: Option<bool>,
    #[serde(rename = "declared_matches_current")]
    pub matches: Option<bool>,
}

#[derive(Serialize)]
pub struct Review {
    submission: Option<Basis>,
    #[serde(flatten)]
    comparison: Comparison,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Attempt {
    pub id: u64,
    pub binding: u64,
    pub decision: Decision,
}
