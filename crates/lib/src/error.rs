use serde::{Deserialize, Serialize};
use std::error::Error;
use std::fmt::{Display, Formatter, Result as Fmt};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Class {
    Input,
    Missing,
    Conflict,
    Policy,
    State,
    Timeout,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Fault {
    pub class: Class,
    pub detail: String,
}

pub type Outcome<T> = Result<T, Fault>;

impl Fault {
    pub fn new(class: Class, detail: impl Into<String>) -> Self {
        Self {
            class,
            detail: detail.into(),
        }
    }
}

impl Display for Fault {
    fn fmt(&self, f: &mut Formatter<'_>) -> Fmt {
        let tag = match self.class {
            Class::Input => "input",
            Class::Missing => "missing",
            Class::Conflict => "conflict",
            Class::Policy => "policy",
            Class::State => "state",
            Class::Timeout => "timeout",
        };
        write!(f, "{tag}: {}", self.detail)
    }
}

impl Error for Fault {}
