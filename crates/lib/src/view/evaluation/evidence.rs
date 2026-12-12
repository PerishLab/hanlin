use crate::board::Evaluation;
use crate::error::{Class, Fault, Outcome};
use crate::model::{Binding, Classification, Delivery, Obligation, Observation, Proof};
use crate::view::responsibility::Receipt;
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Evidence {
    pub submission: bool,
    pub judgment: bool,
    pub receipts: Vec<Receipt>,
}

impl Evidence {
    pub(crate) fn new<'a>(
        ob: &Obligation,
        binding: &Binding,
        observations: impl IntoIterator<Item = &'a Observation>,
    ) -> Self {
        let mut seen = BTreeSet::new();
        Self {
            submission: ob.author == Some(binding.id)
                && ob.worker.as_ref() == Some(&binding.worker)
                && ob.artifact.is_some(),
            judgment: ob.judged == Some(binding.id),
            receipts: observations
                .into_iter()
                .filter(|obs| linked(ob, obs) && obs.binding == binding.id && seen.insert(obs.id))
                .map(Receipt::from)
                .collect(),
        }
    }

    pub(super) fn finished(&self) -> bool {
        self.submission || self.judgment || self.completed()
    }

    pub(super) fn started(&self) -> bool {
        self.finished()
            || self
                .receipts
                .iter()
                .any(|item| item.delivery == Delivery::Started)
    }

    fn completed(&self) -> bool {
        self.receipts
            .iter()
            .rev()
            .find(|item| !matches!(item.delivery, Delivery::Queued | Delivery::Accepted))
            .is_some_and(|item| item.delivery == Delivery::Completed)
    }

    pub(crate) fn check(&self, req: &Evaluation) -> Outcome<()> {
        let valid = match req.proof {
            Proof::Submission => self.submission,
            Proof::Judgment => self.judgment,
            Proof::Observation(id) => self.receipts.iter().any(|obs| {
                obs.id == id && !matches!(obs.delivery, Delivery::Queued | Delivery::Accepted)
            }),
        };
        let conduct = matches!(
            req.classification,
            Classification::Defect | Classification::Praise | Classification::Exploration
        );
        if !valid || (conduct && !self.started()) {
            return Err(Fault::new(
                Class::Input,
                "evidence must substantiate the evaluation on this obligation and binding",
            ));
        }
        Ok(())
    }
}

pub(super) fn linked(ob: &Obligation, obs: &Observation) -> bool {
    (obs.obligation, obs.formation.as_str(), obs.seat.as_str())
        == (Some(ob.id), ob.formation.as_str(), ob.seat.as_str())
        && obs.id > ob.id.max(obs.binding)
}
