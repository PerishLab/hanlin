use crate::error::{Class, Fault, Outcome};
use crate::model::{Obligation, Post, State};
use crate::store::Store;

pub struct Block {
    pub obligation: u64,
    pub binding: u64,
    pub reason: String,
    pub post: Option<u64>,
}

impl Store {
    pub fn block(&mut self, req: Block) -> Outcome<Obligation> {
        let mut ob = self
            .ledger
            .obligations
            .get(&req.obligation)
            .cloned()
            .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
        self.business(&ob.formation, &ob.seat)?;
        self.collaboration(&ob.formation, &req.reason)?;
        self.verify(&ob.formation, &ob.seat, req.binding)?;
        if ob.state != State::Pending {
            return Err(Fault::new(Class::Conflict, "obligation is not pending"));
        }
        let reason = req.reason.trim();
        if reason.is_empty() {
            return Err(Fault::new(Class::Input, "block reason required"));
        }
        if let Some(sequence) = req.post
            && !self
                .ledger
                .posts
                .iter()
                .any(|p| p.formation == ob.formation && p.sequence == sequence)
        {
            return Err(Fault::new(Class::Missing, "unknown post in formation"));
        }
        ob.blocks.insert(self.allocate(), reason.to_owned());
        ob.state = State::Blocked;
        ob.verdict = Some(reason.to_owned());
        ob.prior = ob.post;
        ob.post = req.post.or(ob.post);
        self.ledger.obligations.insert(ob.id, ob.clone());
        Ok(ob)
    }

    pub(super) fn resume(&mut self, post: &Post) {
        for ob in self
            .ledger
            .obligations
            .values_mut()
            .filter(|ob| ob.state == State::Blocked && ob.formation == post.formation)
        {
            if ob.seat == post.author || !post.mentions.contains(&ob.seat) {
                continue;
            }
            ob.state = State::Pending;
            ob.verdict = None;
            ob.post = ob.prior.take();
            ob.resume = Some(post.sequence);
        }
    }
}
