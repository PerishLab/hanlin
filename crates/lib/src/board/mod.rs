mod reply;

use crate::error::{Class, Fault, Outcome};
use crate::model::{Duty, Inbox, Lifecycle, Obligation, Post, State};
use crate::store::Store;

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
        if let Some(bid) = draft.binding {
            self.verify(&draft.formation, &draft.author, bid)?;
        }
        if draft.reply {
            self.preflight(&draft)?;
        }
        let id = self.allocate();
        let form = self
            .ledger
            .formations
            .get_mut(&draft.formation)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown formation"))?;
        form.sequence = form.sequence.saturating_add(1);
        let post = Post {
            id,
            formation: draft.formation,
            sequence: form.sequence,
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

    pub fn inbox(&mut self, formation: &str, reader: &str, ack: bool) -> Outcome<Inbox> {
        let form = self
            .ledger
            .formations
            .get(formation)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown formation"))?;
        let sequence = form.sequence;
        let tag = format!("{formation}:{reader}");
        let cursor = self.ledger.cursors.get(&tag).copied().unwrap_or(0);
        let posts = self
            .ledger
            .posts
            .iter()
            .filter(|p| p.formation == formation && p.sequence > cursor)
            .cloned()
            .collect();
        let obligations = self
            .ledger
            .obligations
            .values()
            .filter(|ob| due(ob, formation, reader))
            .cloned()
            .collect();
        let updated = if ack {
            self.ledger.cursors.insert(tag, sequence);
            sequence
        } else {
            cursor
        };
        Ok(Inbox {
            revision: self.ledger.revision,
            formation: formation.to_owned(),
            reader: reader.to_owned(),
            cursor: updated,
            sequence,
            posts,
            obligations,
        })
    }

    pub fn assign(&mut self, task: Task) -> Outcome<Obligation> {
        let form = self
            .ledger
            .formations
            .get(&task.formation)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown formation"))?;
        let seat = form
            .seats
            .get(&task.seat)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown seat"))?;
        if task.duty == Duty::Verify
            && let Some(target) = task.against
        {
            let origin = self
                .ledger
                .obligations
                .get(&target)
                .ok_or_else(|| Fault::new(Class::Missing, "unknown target obligation"))?;
            if let Some(cur) = seat.current
                && let Some(holder) = seat.history.iter().find(|b| b.id == cur)
                && authored(origin, cur, &holder.worker)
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
        let (formation, seat) = {
            let ob = self
                .ledger
                .obligations
                .get(&req.obligation)
                .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
            if ob.state != State::Pending {
                return Err(Fault::new(Class::Conflict, "obligation is not pending"));
            }
            (ob.formation.clone(), ob.seat.clone())
        };
        let worker = self.verify(&formation, &seat, req.binding)?;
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
        Ok(ob.clone())
    }

    pub fn judge(&mut self, req: Review) -> Outcome<Obligation> {
        let (formation, seat, against) = {
            let ob = self
                .ledger
                .obligations
                .get(&req.obligation)
                .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
            if !matches!(ob.state, State::Pending | State::Submitted) {
                return Err(Fault::new(Class::Conflict, "obligation already settled"));
            }
            (ob.formation.clone(), ob.seat.clone(), ob.against)
        };
        if let Some(bid) = req.binding {
            let worker = self.verify(&formation, &seat, bid)?;
            if let Some(target) = against
                && let Some(origin) = self.ledger.obligations.get(&target)
                && authored(origin, bid, &worker)
            {
                return Err(Fault::new(Class::Policy, "cannot review own submission"));
            }
        }
        let artifact = against
            .and_then(|id| self.ledger.obligations.get(&id))
            .and_then(|o| o.artifact.clone());
        let state = if req.approved {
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
            ob.state = state;
            ob.verdict = Some(req.detail.clone());
            ob.clone()
        };
        if let Some(target) = against
            && let Some(origin) = self.ledger.obligations.get_mut(&target)
        {
            origin.state = state;
            origin.verdict = Some(req.detail.clone());
        }
        if !req.approved
            && let Some(owner) = req.repair
        {
            self.assign(Task {
                formation,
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

fn due(ob: &Obligation, formation: &str, reader: &str) -> bool {
    ob.formation == formation && ob.seat == reader && ob.state == State::Pending
}

fn authored(origin: &Obligation, binding: u64, worker: &str) -> bool {
    origin.author == Some(binding) || origin.worker.as_deref() == Some(worker)
}
