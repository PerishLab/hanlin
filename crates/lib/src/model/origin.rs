use crate::error::{Class, Fault, Outcome};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Origin {
    runtime: String,
    namespace: String,
    session: String,
}

impl Origin {
    pub fn new(runtime: &str, namespace: &str, session: &str) -> Outcome<Self> {
        if [runtime, namespace, session]
            .iter()
            .any(|part| part.trim().is_empty())
        {
            return Err(Fault::new(
                Class::Input,
                "origin requires a runtime, namespace and session",
            ));
        }
        Ok(Self {
            runtime: runtime.to_owned(),
            namespace: namespace.to_owned(),
            session: session.to_owned(),
        })
    }

    pub fn runtime(&self) -> &str {
        &self.runtime
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    pub fn session(&self) -> &str {
        &self.session
    }

    pub fn valid(&self) -> Outcome<()> {
        Self::new(&self.runtime, &self.namespace, &self.session).map(|_| ())
    }
}
