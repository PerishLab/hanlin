use super::{Draft, Submit};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Change, Duty, Obligation, State};
use crate::store::Store;

impl Store {
    pub fn submit(&mut self, req: Submit) -> Outcome<Obligation> {
        self.file(req, &[])
    }

    pub fn file(&mut self, req: Submit, basis: &[String]) -> Outcome<Obligation> {
        let mut ob = self
            .ledger
            .obligations
            .get(&req.obligation)
            .cloned()
            .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
        self.opened(&ob.formation)?;
        self.collaboration(&ob.formation, &req.artifact)?;
        if ob.state != State::Pending {
            return Err(Fault::new(Class::Conflict, "obligation is not pending"));
        }
        if self.noted(&ob.formation, req.binding)
            && self
                .ledger
                .formations
                .get(&ob.formation)
                .and_then(|form| form.seats.get(&ob.seat))
                .and_then(|slot| slot.current)
                != Some(req.binding)
        {
            return Err(Fault::new(
                Class::Policy,
                "readonly scout cannot submit another seat",
            ));
        }
        let worker = self.verify(&ob.formation, &ob.seat, req.binding)?;
        let survey = self.noted(&ob.formation, req.binding);
        if !survey && self.research(&ob.formation, req.binding, Some(ob.id)) {
            return Err(Fault::new(
                Class::Policy,
                "open scout blocks parent settlement",
            ));
        }
        ob.basis = self.basis(&ob, basis, survey)?;
        ob.artifact = Some(req.artifact.clone());
        ob.author = Some(req.binding);
        ob.worker = Some(worker);
        if survey {
            if req.post.is_some() {
                return Err(Fault::new(
                    Class::Policy,
                    "scout evidence creates its own handoff post",
                ));
            }
            self.investigation(&ob, req.binding)?;
            ob.post = Some(crate::engine::assist::handoff(self, &ob, req.binding)?);
            ob.state = State::Approved;
            ob.verdict = Some("scout evidence delivered to parent".to_owned());
        } else {
            ob.post = match req.post {
                Some(post) => Some(post),
                None if ob.duty == Duty::Decide => Some(self.answer(&ob, &req)?),
                None => ob.post,
            };
            ob.state = State::Submitted;
            self.transition(ob.id, ob.author, Change::Submitted)?;
        }
        self.ledger.obligations.insert(ob.id, ob.clone());
        self.retire(&ob.formation, &ob.seat, Some(req.binding), ob.id);
        Ok(ob)
    }

    fn answer(&mut self, ob: &Obligation, req: &Submit) -> Outcome<u64> {
        let start = ob.post.unwrap_or(0);
        let binding = Some(req.binding);
        let key = format!("ob-{}-reply", ob.id);
        let question = ob.post.map(|seq| format!("reply-{seq}-{}", ob.seat));
        if let Some(post) = self
            .ledger
            .posts
            .iter()
            .rev()
            .filter(|p| p.formation == ob.formation && p.sequence > start && p.binding == binding)
            .filter(|p| !p.reply && (p.key == key || question.as_ref() == Some(&p.key)))
            .find(|p| {
                self.ledger.obligations.values().all(|other| {
                    other.formation != ob.formation
                        || other.id == ob.id
                        || other.post != Some(p.sequence)
                })
            })
        {
            return Ok(post.sequence);
        }
        let latest = self.opened(&ob.formation)?.sequence.max(start);
        let post = self.publish(Draft {
            formation: ob.formation.clone(),
            author: ob.seat.clone(),
            binding,
            key,
            body: req.artifact.clone(),
            mentions: vec!["coordinator".to_owned()],
            reply: false,
        })?;
        if post.sequence <= latest {
            return Err(Fault::new(
                Class::Conflict,
                "obligation reply key already used",
            ));
        }
        Ok(post.sequence)
    }
}
