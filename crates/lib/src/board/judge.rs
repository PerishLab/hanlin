use super::{Draft, Review, Task};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Duty, Obligation, State};
use crate::store::Store;
use std::collections::BTreeSet;

struct Target {
    form: String,
    seat: String,
    state: State,
    against: Option<u64>,
}

struct Carry {
    limit: usize,
    post: Option<u64>,
    artifact: Option<String>,
}

impl Store {
    pub fn judge(&mut self, req: Review) -> Outcome<Obligation> {
        let item = self.target(req.obligation)?;
        let form = self.checkopen(&item.form)?;
        let limit = form.repairs;
        if !matches!(item.state, State::Pending | State::Submitted) {
            return Err(Fault::new(Class::Conflict, "obligation already settled"));
        }
        if !req.approved
            && let Some(owner) = req.repair.as_deref()
            && !form.seats.contains_key(owner)
        {
            return Err(Fault::new(Class::Missing, "unknown seat"));
        }
        if let Some(target) = item.against {
            let _ = self.origin(&item.form, target)?;
        }
        if let Some(bid) = req.binding {
            let worker = self.verify(&item.form, &item.seat, bid)?;
            if let Some(target) = item.against {
                self.verifyreview(&item.form, target, (bid, &worker))?;
            }
        }
        let artifact = item
            .against
            .and_then(|id| self.ledger.obligations.get(&id))
            .and_then(|o| o.artifact.clone());
        let next = if req.approved {
            State::Approved
        } else {
            State::Rejected
        };
        let updated = {
            let ob = self
                .ledger
                .obligations
                .get_mut(&req.obligation)
                .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
            ob.state = next;
            ob.verdict = Some(req.detail.clone());
            ob.clone()
        };
        if let Some(target) = item.against
            && let Some(orig) = self.ledger.obligations.get_mut(&target)
        {
            orig.state = next;
            orig.verdict = Some(req.detail.clone());
        }
        self.clearflight(&item.form, &item.seat, req.binding, req.obligation);
        if !req.approved
            && let Some(owner) = req.repair.as_deref()
        {
            let carry = Carry {
                limit,
                post: updated.post,
                artifact,
            };
            self.remediate(&item, &req, owner, carry)?;
        }
        Ok(updated)
    }

    fn target(&self, id: u64) -> Outcome<Target> {
        let ob = self
            .ledger
            .obligations
            .get(&id)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
        Ok(Target {
            form: ob.formation.clone(),
            seat: ob.seat.clone(),
            state: ob.state,
            against: ob.against,
        })
    }

    fn remediate(&mut self, item: &Target, req: &Review, owner: &str, carry: Carry) -> Outcome<()> {
        let prior = self.repairs(&item.form, req.obligation);
        if prior < carry.limit {
            self.assign(Task {
                formation: item.form.clone(),
                seat: owner.to_owned(),
                duty: Duty::Repair,
                summary: req.detail.clone(),
                post: carry.post,
                artifact: carry.artifact,
                against: Some(req.obligation),
            })?;
            return Ok(());
        }
        self.escalate(item, req, owner, carry.limit)
    }

    fn escalate(&mut self, item: &Target, req: &Review, owner: &str, limit: usize) -> Outcome<()> {
        let before = self.checkopen(&item.form)?.sequence;
        let body = format!(
            "Auto-repair limit ({limit}) reached on obligation #{} for seat `{owner}`; escalating to @coordinator: {}",
            req.obligation, req.detail
        );
        let post = self.publish(Draft {
            formation: item.form.clone(),
            author: item.seat.clone(),
            binding: req.binding,
            key: self.keyfor(&item.form, req.obligation),
            body,
            mentions: vec!["coordinator".to_owned()],
            reply: false,
        })?;
        if post.sequence <= before {
            return Err(Fault::new(
                Class::Conflict,
                "escalation post key already used",
            ));
        }
        Ok(())
    }

    fn keyfor(&self, formation: &str, id: u64) -> String {
        let base = format!("ob-{id}-escalated");
        if !self.haspost(formation, &base) {
            return base;
        }
        let mut suffix = 2usize;
        loop {
            let key = format!("{base}-{suffix}");
            if !self.haspost(formation, &key) {
                return key;
            }
            suffix += 1;
        }
    }

    fn haspost(&self, formation: &str, key: &str) -> bool {
        self.ledger
            .posts
            .iter()
            .any(|p| p.formation == formation && p.key == key)
    }

    fn repairs(&self, formation: &str, start: u64) -> usize {
        let mut count = 0;
        let mut seen = BTreeSet::new();
        let mut cur = Some(start);
        while let Some(id) = cur {
            if !seen.insert(id) {
                break;
            }
            let Some(ob) = self.ledger.obligations.get(&id) else {
                break;
            };
            if ob.formation != formation {
                break;
            }
            if ob.duty == Duty::Repair {
                count += 1;
            }
            cur = ob.against;
        }
        count
    }
}
