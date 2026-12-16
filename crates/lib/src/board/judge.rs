use super::{Draft, Review, Task};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Change, Dispatch, Duty, Obligation, State};
use crate::store::Store;
use std::collections::BTreeSet;

struct Target {
    id: u64,
    form: String,
    seat: String,
    state: State,
    against: Option<u64>,
}

impl Store {
    fn stalled(&self, item: &Target) -> bool {
        [Some(item.id), item.against]
            .into_iter()
            .flatten()
            .filter_map(|id| self.ledger.obligations.get(&id))
            .any(|task| self.blocking(task))
    }
}

struct Carry {
    limit: usize,
    post: Option<u64>,
    artifact: Option<String>,
    dispatcher: Option<Dispatch>,
}

impl Store {
    pub fn judge(&mut self, req: Review) -> Outcome<Obligation> {
        self.adjudicate(req, true)
    }

    pub fn adjudicate(&mut self, req: Review, coordinator: bool) -> Outcome<Obligation> {
        let item = self.target(req.obligation)?;
        self.collaboration(&item.form, &req.detail)?;
        let form = self.opened(&item.form)?;
        let limit = form.repairs;
        if item.state == State::Blocked {
            return Err(Fault::new(Class::Conflict, "obligation is blocked"));
        }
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
            if self.noted(&item.form, bid) {
                return Err(Fault::new(Class::Policy, "readonly scout cannot judge"));
            }
            let worker = self.verify(&item.form, &item.seat, bid)?;
            if let Some(target) = item.against {
                self.impartial(&item.form, target, (bid, &worker))?;
            }
        }
        if self.stalled(&item) {
            return Err(Fault::new(
                Class::Policy,
                "open scout blocks parent settlement",
            ));
        }
        let artifact = item
            .against
            .and_then(|id| self.ledger.obligations.get(&id))
            .and_then(|o| o.artifact.clone());
        let target = item.against;
        let (next, change) = if req.approved {
            (State::Approved, Change::Approved { target })
        } else {
            (State::Rejected, Change::Rejected { target })
        };
        let basis = if req.approved {
            self.approval(self.origin(&item.form, item.id)?, req.binding)?
        } else {
            None
        };
        self.transition(item.id, req.binding, change)?;
        let updated = {
            let ob = self
                .ledger
                .obligations
                .get_mut(&req.obligation)
                .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
            ob.state = next;
            ob.verdict = Some(req.detail.clone());
            if ob.duty == Duty::Verify {
                ob.judged = req.binding;
                ob.basis = basis;
            }
            if !req.approved && ob.duty == Duty::Verify {
                ob.rejection = Some(req.detail.clone());
            }
            ob.clone()
        };
        if let Some(target) = item.against
            && let Some(orig) = self.ledger.obligations.get_mut(&target)
        {
            orig.state = next;
            orig.verdict = Some(req.detail.clone());
        }
        self.retire(&item.form, &item.seat, req.binding, req.obligation);
        if !req.approved
            && let Some(owner) = req.repair.as_deref()
        {
            let carry = Carry {
                limit,
                post: updated.post,
                artifact,
                dispatcher: req
                    .binding
                    .map(Dispatch::Binding)
                    .or_else(|| coordinator.then_some(Dispatch::Coordinator)),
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
            id,
            form: ob.formation.clone(),
            seat: ob.seat.clone(),
            state: ob.state,
            against: ob.against,
        })
    }

    fn remediate(&mut self, item: &Target, req: &Review, owner: &str, carry: Carry) -> Outcome<()> {
        let prior = self.repairs(&item.form, req.obligation);
        if prior < carry.limit {
            self.queue(
                Task {
                    formation: item.form.clone(),
                    seat: owner.to_owned(),
                    duty: Duty::Repair,
                    summary: req.detail.clone(),
                    post: carry.post,
                    artifact: carry.artifact,
                    against: Some(req.obligation),
                },
                None,
                carry.dispatcher,
            )?;
            return Ok(());
        }
        self.escalate(item, req, owner, carry.limit)
    }

    fn escalate(&mut self, item: &Target, req: &Review, owner: &str, limit: usize) -> Outcome<()> {
        let before = self.opened(&item.form)?.sequence;
        let body = format!(
            "Auto-repair limit ({limit}) reached on obligation #{} for seat `{owner}`; escalating to @coordinator: {}",
            req.obligation, req.detail
        );
        let post = self.append(Draft {
            formation: item.form.clone(),
            author: item.seat.clone(),
            binding: req.binding,
            key: self.deduplicate(&item.form, format!("ob-{}-escalated", req.obligation)),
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
