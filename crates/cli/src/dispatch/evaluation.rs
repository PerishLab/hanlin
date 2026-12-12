use super::Dispatcher;
use crate::action::Judgment;
use hanlin::adaptor::caller::standalone;
use hanlin::board::{Evaluation, Review};
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::Proof;
use hanlin::view::evaluation::Scope;
use hanlin::view::instant;

impl Dispatcher {
    pub(super) fn judgment(&self, req: Judgment) -> Outcome<String> {
        if let Some(approved) = req.approved {
            let Judgment {
                obligation,
                binding,
                detail,
                repair,
                ..
            } = req;
            return self.mutate(|s| {
                s.adjudicate(
                    Review {
                        obligation,
                        binding,
                        approved,
                        detail,
                        repair,
                    },
                    standalone().is_ok(),
                )
            });
        }
        self.assess(req).map_err(|err| {
            Fault::new(
                err.class,
                format!("evaluation write failed: {}", err.detail),
            )
        })
    }

    fn assess(&self, req: Judgment) -> Outcome<String> {
        if req.binding.is_none() {
            standalone()?;
        }
        let classification = req.classification.ok_or_else(incomplete)?;
        let subject = req.subject.ok_or_else(incomplete)?;
        let key = req.key.ok_or_else(incomplete)?;
        let proof = req.proof.ok_or_else(incomplete)?;
        let proof = match proof.as_str() {
            "submission" => Proof::Submission,
            "judgment" => Proof::Judgment,
            id => Proof::Observation(id.parse().map_err(|_| {
                Fault::new(
                    Class::Input,
                    "expected submission, judgment or observation ID",
                )
            })?),
        };
        self.mutate(|s| {
            s.evaluate(Evaluation {
                obligation: req.obligation,
                actor: req.binding,
                subject,
                key,
                classification,
                defect: req.defect,
                detail: req.detail,
                proof,
                supersedes: req.supersedes,
            })
        })
    }

    pub(super) fn evaluations(
        &self,
        formation: Option<String>,
        original: Option<u64>,
        since: Option<String>,
        until: Option<String>,
    ) -> Outcome<String> {
        let scope = Scope {
            formation,
            original,
            since: since.as_deref().map(instant).transpose()?,
            until: until.as_deref().map(instant).transpose()?,
        };
        self.query(|s| s.evaluations(scope))
    }
}

fn incomplete() -> Fault {
    Fault::new(
        Class::Input,
        "evaluation requires classification, subject, key and proof",
    )
}
