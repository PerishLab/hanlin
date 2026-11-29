use super::{Draft, Submit};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Duty, Obligation, State};
use crate::store::Store;

impl Store {
    pub fn submit(&mut self, req: Submit) -> Outcome<Obligation> {
        let mut ob = self
            .ledger
            .obligations
            .get(&req.obligation)
            .cloned()
            .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
        self.checkopen(&ob.formation)?;
        if ob.state != State::Pending {
            return Err(Fault::new(Class::Conflict, "obligation is not pending"));
        }
        let worker = self.verify(&ob.formation, &ob.seat, req.binding)?;
        ob.post = match req.post {
            Some(post) => Some(post),
            None if ob.duty == Duty::Decide => Some(self.answer(&ob, &req)?),
            None => ob.post,
        };
        ob.state = State::Submitted;
        ob.artifact = Some(req.artifact);
        ob.author = Some(req.binding);
        ob.worker = Some(worker);
        self.ledger.obligations.insert(ob.id, ob.clone());
        self.clearflight(&ob.formation, &ob.seat, Some(req.binding), ob.id);
        Ok(ob)
    }

    fn answer(&mut self, ob: &Obligation, req: &Submit) -> Outcome<u64> {
        let start = ob.post.unwrap_or(0);
        let binding = Some(req.binding);
        if let Some(post) = self
            .ledger
            .posts
            .iter()
            .rev()
            .find(|p| p.formation == ob.formation && p.sequence > start && p.binding == binding)
        {
            return Ok(post.sequence);
        }
        let post = self.publish(Draft {
            formation: ob.formation.clone(),
            author: ob.seat.clone(),
            binding,
            key: format!("ob-{}-reply", ob.id),
            body: req.artifact.clone(),
            mentions: vec!["coordinator".to_owned()],
            reply: false,
        })?;
        if post.binding != binding || post.sequence <= start {
            return Err(Fault::new(
                Class::Conflict,
                "obligation reply key already used",
            ));
        }
        Ok(post.sequence)
    }
}
