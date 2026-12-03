use serde::{Deserialize, Serialize};

pub type Pin = (Vendor, String, Option<String>);

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    Agy,
    Codex,
    Claude,
    Grok,
}

impl Vendor {
    pub(crate) fn tag(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Grok => "grok",
        }
    }
}
