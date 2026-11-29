mod read;
mod reply;

use crate::error::{Class, Fault, Outcome};
use crate::model::{Duty, Lifecycle, Obligation, Post, State};
use crate::store::Store;

pub use read::sequence;
pub use reply::targets;

pub struct Draft {
    pub formation: String,
    pub author: String,
    pub binding: Option<u64>,
    pub key: String,
    pub body: String,
    pub mentions: Vec<String>,
    pub reply: bool,
}

pub struct Task {
    pub formation: String,
    pub seat: String,
    pub duty: Duty,
    pub summary: String,
    pub post: Option<u64>,
    pub artifact: Option<String>,
    pub against: Option<u64>,
}

pub struct Submit {
    pub obligation: u64,
    pub binding: u64,
    pub artifact: String,
    pub post: Option<u64>,
}

pub struct Review {
    pub obligation: u64,
    pub binding: Option<u64>,
    pub approved: bool,
    pub detail: String,
    pub repair: Option<String>,
}

impl Store {
    pub fn publish(&mut self, draft: Draft) -> Outcome<Post> {
        if draft.key.trim().is_empty() {
            return Err(Fault::new(Class::Input, "post key and body required"));
        }
        if let Some(existing) = self
            .ledger
            .posts
            .iter()
            .find(|p| p.formation == draft.formation && p.key == draft.key)
        {
            return Ok(existing.clone());
        }
        if draft.body.trim().is_empty() {
            return Err(Fault::new(Class::Input, "post key and body required"));
        }
        self.checkopen(&draft.formation)?;
        if let Some(bid) = draft.binding {
            self.verify(&draft.formation, &draft.author, bid)?;
        }
        if draft.reply {
            self.preflight(&draft)?;
        }
        let id = self.allocate();
        let form = self.open(&draft.formation)?;
        form.sequence = form.sequence.saturating_add(1);
        let post = Post {
            id,
            formation: draft.formation,
            sequence: form.sequence,
            reference: format!("#{}", form.sequence),
            author: draft.author,
            binding: draft.binding,
            key: draft.key,
            body: draft.body,
            mentions: draft.mentions,
            reply: draft.reply,
        };
        self.ledger.posts.push(post.clone());
        if post.reply {
            self.route(&post)?;
        } else {
            self.quiesce(&post);
        }
        Ok(post)
    }

    pub fn assign(&mut self, task: Task) -> Outcome<Obligation> {
        let form = self.checkopen(&task.formation)?;
        let seat = form
            .seats
            .get(&task.seat)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown seat"))?;
        let holder = seat
            .current
            .and_then(|cur| seat.history.iter().find(|b| b.id == cur))
            .map(|b| (b.id, b.worker.clone()));
        if let Some(target) = task.against {
            let orig = self.origin(&task.formation, target)?;
            if task.duty == Duty::Verify
                && let Some((cur, worker)) = &holder
                && authored(orig, *cur, worker)
            {
                return Err(Fault::new(
                    Class::Policy,
                    "verifier matches artifact author",
                ));
            }
        }
        let id = self.allocate();
        let item = Obligation {
            id,
            formation: task.formation,
            seat: task.seat,
            duty: task.duty,
            state: State::Pending,
            summary: task.summary,
            post: task.post,
            artifact: task.artifact,
            against: task.against,
            author: None,
            worker: None,
            verdict: None,
        };
        self.ledger.obligations.insert(id, item.clone());
        Ok(item)
    }

    pub fn submit(&mut self, req: Submit) -> Outcome<Obligation> {
        let (formation, seat, state) = {
            let ob = self
                .ledger
                .obligations
                .get(&req.obligation)
                .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
            (ob.formation.clone(), ob.seat.clone(), ob.state)
        };
        self.checkopen(&formation)?;
        if state != State::Pending {
            return Err(Fault::new(Class::Conflict, "obligation is not pending"));
        }
        let worker = self.verify(&formation, &seat, req.binding)?;
        let updated = {
            let ob = self
                .ledger
                .obligations
                .get_mut(&req.obligation)
                .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
            ob.state = State::Submitted;
            ob.artifact = Some(req.artifact);
            if req.post.is_some() {
                ob.post = req.post;
            }
            ob.author = Some(req.binding);
            ob.worker = Some(worker);
            ob.clone()
        };
        self.clearflight(&formation, &seat, Some(req.binding), req.obligation);
        Ok(updated)
    }

    pub fn judge(&mut self, req: Review) -> Outcome<Obligation> {
        struct Target {
            form: String,
            seat: String,
            state: State,
            against: Option<u64>,
        }
        let item = {
            let ob = self
                .ledger
                .obligations
                .get(&req.obligation)
                .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
            Target {
                form: ob.formation.clone(),
                seat: ob.seat.clone(),
                state: ob.state,
                against: ob.against,
            }
        };
        self.checkopen(&item.form)?;
        if !matches!(item.state, State::Pending | State::Submitted) {
            return Err(Fault::new(Class::Conflict, "obligation already settled"));
        }
        if let Some(target) = item.against {
            let _ = self.origin(&item.form, target)?;
        }
        if let Some(bid) = req.binding {
            let worker = self.verify(&item.form, &item.seat, bid)?;
            if let Some(target) = item.against
                && authored(self.origin(&item.form, target)?, bid, &worker)
            {
                return Err(Fault::new(Class::Policy, "cannot review own submission"));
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
            && let Some(owner) = req.repair
        {
            self.assign(Task {
                formation: item.form,
                seat: owner,
                duty: Duty::Repair,
                summary: req.detail,
                post: updated.post,
                artifact,
                against: Some(req.obligation),
            })?;
        }
        Ok(updated)
    }

    fn origin(&self, formation: &str, target: u64) -> Outcome<&Obligation> {
        let ob = self
            .ledger
            .obligations
            .get(&target)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown target obligation"))?;
        if ob.formation != formation {
            return Err(Fault::new(
                Class::Policy,
                "target obligation belongs to another formation",
            ));
        }
        Ok(ob)
    }

    fn clearflight(&mut self, formation: &str, seat: &str, binding: Option<u64>, oid: u64) {
        let Some(form) = self.ledger.formations.get_mut(formation) else {
            return;
        };
        let Some(slot) = form.seats.get_mut(seat) else {
            return;
        };
        for item in &mut slot.history {
            if binding.is_none_or(|bid| item.id == bid) {
                item.inflight.remove(&oid);
            }
        }
    }

    pub fn verify(&self, formation: &str, seat: &str, binding: u64) -> Outcome<String> {
        let form = self
            .ledger
            .formations
            .get(formation)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown formation"))?;
        let slot = form
            .seats
            .get(seat)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown seat"))?;
        if slot.current != Some(binding) {
            return Err(Fault::new(Class::Conflict, "stale or inactive binding"));
        }
        let holder = slot
            .history
            .iter()
            .find(|b| b.id == binding)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown binding"))?;
        if holder.lifecycle != Lifecycle::Active {
            return Err(Fault::new(Class::Conflict, "binding is not active"));
        }
        Ok(holder.worker.clone())
    }
}

fn authored(origin: &Obligation, binding: u64, worker: &str) -> bool {
    origin.author == Some(binding) || origin.worker.as_deref() == Some(worker)
}
