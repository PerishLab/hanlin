use super::{Caller, Outcome, Spec};

pub fn resolve(spec: &str) -> Outcome<Option<Caller>> {
    Spec(spec).resolve()
}
