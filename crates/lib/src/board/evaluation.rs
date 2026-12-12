use crate::engine;
use crate::error::{Class, Fault, Outcome};
use crate::model::{
    Assessment, Binding, Classification, Dispatch, Evaluator, Formation, Ledger, Obligation, Proof,
    epoch,
};
use crate::store::Store;
use crate::view::evaluation::Evidence;
use std::time::SystemTime;

pub struct Evaluation {
    pub obligation: u64,
    pub actor: Option<u64>,
    pub subject: u64,
    pub key: String,
    pub classification: Classification,
    pub defect: Option<String>,
    pub detail: String,
    pub proof: Proof,
    pub supersedes: Option<u64>,
}

impl Store {
    pub fn evaluate(&mut self, req: Evaluation) -> Outcome<Assessment> {
        let ob = self
            .ledger
            .obligations
            .get(&req.obligation)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
        let form = self.opened(&ob.formation)?;
        self.business(&ob.formation, &ob.seat)?;
        let subject = subject(form, ob, req.subject).ok_or_else(|| {
            Fault::new(Class::Missing, "subject binding is not in the seat history")
        })?;
        let evaluator = self.evaluator(form, ob, subject, req.actor)?;
        let evidence = Evidence::new(ob, subject, self.ledger.observations.iter());
        evidence.check(&req)?;
        self.collaboration(&ob.formation, &req.detail)?;
        validate(&req)?;
        let at = epoch(SystemTime::now())
            .ok_or_else(|| Fault::new(Class::State, "evaluation time unavailable"))?;
        let mut assessment = Assessment {
            id: 0,
            original: original(&self.ledger, ob).id,
            obligation: ob.id,
            subject: subject.id,
            evaluator,
            at,
            key: req.key,
            classification: req.classification,
            defect: req.defect,
            detail: req.detail,
            proof: req.proof,
            supersedes: req.supersedes,
        };
        if let Some(previous) = replay(&self.ledger, &assessment)? {
            return Ok(previous);
        }
        category(assessment.classification, assessment.defect.as_deref())?;
        assessment.id = self.allocate();
        self.ledger.assessments.push(assessment.clone());
        Ok(assessment)
    }

    fn evaluator(
        &self,
        form: &Formation,
        ob: &Obligation,
        subject: &Binding,
        actor: Option<u64>,
    ) -> Outcome<Evaluator> {
        let dispatcher = ob.dispatcher.ok_or_else(|| {
            Fault::new(Class::Policy, "direct dispatcher has no recorded evidence")
        })?;
        match (dispatcher, actor) {
            (Dispatch::Coordinator | Dispatch::Promotion, None) => Ok(Evaluator::Coordinator),
            (Dispatch::Binding(id), Some(actor)) if id == actor => {
                let slot = form
                    .seats
                    .values()
                    .find(|slot| slot.current == Some(id) && !engine::observer(slot))
                    .ok_or_else(denied)?;
                let worker = self.verify(&form.id, &slot.name, id)?;
                if slot.name == ob.seat || worker == subject.worker {
                    return Err(denied());
                }
                Ok(Evaluator::Binding(id))
            }
            _ => Err(denied()),
        }
    }
}

fn denied() -> Fault {
    Fault::new(
        Class::Policy,
        "evaluation requires the direct dispatcher and forbids self-evaluation",
    )
}

fn validate(req: &Evaluation) -> Outcome<()> {
    if req.key.trim().is_empty()
        || req.key.len() > crate::material::LIMIT
        || req.detail.trim().is_empty()
    {
        return Err(Fault::new(
            Class::Input,
            "evaluation requires a stable key and specific detail",
        ));
    }
    for (index, token) in req.detail.match_indices("[[material:") {
        let reference = &req.detail[index + token.len()..];
        if reference
            .split_once("]]")
            .is_some_and(|(name, _)| !name.contains('@'))
        {
            return Err(Fault::new(
                Class::Input,
                "evaluation material references require NAME@REV",
            ));
        }
    }
    Ok(())
}

fn category(classification: Classification, defect: Option<&str>) -> Outcome<()> {
    match (classification, defect) {
        (Classification::Defect, Some(kind)) if kind.len() <= 64 && kind.split('-').all(label) => {
            Ok(())
        }
        (Classification::Defect, _) => Err(Fault::new(
            Class::Input,
            "defect requires --defect-type with up to 64 lowercase letters, digits and hyphens",
        )),
        (_, Some(_)) => Err(Fault::new(
            Class::Input,
            "--defect-type applies only to defects",
        )),
        (_, None) => Ok(()),
    }
}

fn label(word: &str) -> bool {
    !word.is_empty()
        && word
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

fn replay(book: &Ledger, next: &Assessment) -> Outcome<Option<Assessment>> {
    let events = book.assessments.iter().filter(|event| {
        (event.obligation, event.subject, &event.key) == (next.obligation, next.subject, &next.key)
    });
    if let Some(previous) = events
        .clone()
        .find(|event| event.supersedes == next.supersedes)
    {
        let mut expected = next.clone();
        expected.id = previous.id;
        expected.at = previous.at;
        if *previous == expected {
            return Ok(Some(previous.clone()));
        }
        return Err(Fault::new(
            Class::Conflict,
            "evaluation key or correction base already used",
        ));
    }
    if let Some(base) = next.supersedes
        && !events.clone().any(|event| event.id == base)
    {
        return Err(Fault::new(
            Class::Conflict,
            "correction base does not match this evaluation",
        ));
    }
    Ok(None)
}

pub(crate) fn subject<'a>(form: &'a Formation, ob: &Obligation, id: u64) -> Option<&'a Binding> {
    let slot = form
        .seats
        .get(&ob.seat)
        .filter(|slot| !engine::observer(slot))?;
    slot.history.iter().find(|binding| binding.id == id)
}

pub(crate) fn original<'a>(book: &'a Ledger, mut ob: &'a Obligation) -> &'a Obligation {
    while let Some(parent) = ob.parent().and_then(|id| book.obligations.get(&id)) {
        if parent.formation != ob.formation || parent.id >= ob.id {
            break;
        }
        ob = parent;
    }
    ob
}
