mod block;
mod continuity;
pub(crate) mod evaluation;
mod judge;
mod read;
mod relief;
mod reply;
mod submit;
mod window;

use crate::error::{Class, Fault, Outcome};
use crate::model::{Dispatch, Duty, Lifecycle, Obligation, Post, State, Timing, Window};
use crate::store::Store;

pub use block::Block;
pub(crate) use continuity::deliveries;
pub use evaluation::Evaluation;
pub use read::sequence;
pub use relief::Order;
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
        if draft
            .binding
            .is_some_and(|id| self.noted(&draft.formation, id))
        {
            return Err(Fault::new(
                Class::Policy,
                "scout must return evidence through its obligation",
            ));
        }
        self.business(&draft.formation, &draft.author)?;
        self.collaboration(&draft.formation, &draft.body)?;
        self.append(draft)
    }

    pub(crate) fn append(&mut self, draft: Draft) -> Outcome<Post> {
        self.address(draft, None)
    }

    pub(crate) fn address(&mut self, draft: Draft, recipient: Option<u64>) -> Outcome<Post> {
        self.addressed(draft, recipient, None)
    }

    pub(crate) fn forward(
        &mut self,
        mut draft: Draft,
        review: crate::model::Review,
    ) -> Outcome<Post> {
        draft.key = self.deduplicate(&draft.formation, draft.key);
        self.addressed(draft, None, Some(review))
    }

    fn addressed(
        &mut self,
        draft: Draft,
        recipient: Option<u64>,
        review: Option<crate::model::Review>,
    ) -> Outcome<Post> {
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
        self.opened(&draft.formation)?;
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
            review,
        };
        self.ledger.posts.push(post.clone());
        self.resume(&post, recipient);
        if post.reply {
            self.route(&post)?;
        } else {
            self.quiesce(&post);
        }
        Ok(post)
    }

    pub fn assign(&mut self, task: Task) -> Outcome<Obligation> {
        self.schedule(task, None)
    }

    pub fn schedule(&mut self, task: Task, window: Option<Window>) -> Outcome<Obligation> {
        self.place(task, window, true)
    }

    pub fn place(
        &mut self,
        task: Task,
        window: Option<Window>,
        coordinator: bool,
    ) -> Outcome<Obligation> {
        self.collaboration(&task.formation, &task.summary)?;
        if let Some(artifact) = &task.artifact {
            self.collaboration(&task.formation, artifact)?;
        }
        self.queue(task, window, coordinator.then_some(Dispatch::Coordinator))
    }

    pub(crate) fn enqueue(&mut self, task: Task, window: Option<Window>) -> Outcome<Obligation> {
        self.queue(task, window, Some(Dispatch::Promotion))
    }

    pub(crate) fn queue(
        &mut self,
        task: Task,
        window: Option<Window>,
        dispatcher: Option<Dispatch>,
    ) -> Outcome<Obligation> {
        self.business(&task.formation, &task.seat)?;
        let form = self.opened(&task.formation)?;
        let seat = form
            .seats
            .get(&task.seat)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown seat"))?;
        let holder = seat
            .current
            .and_then(|cur| seat.history.iter().find(|b| b.id == cur))
            .map(|b| (b.id, b.worker.clone()));
        if let Some(target) = task.against {
            self.writable(&task.formation, target)?;
            if task.duty == Duty::Verify
                && let Some((cur, worker)) = &holder
            {
                self.impartial(&task.formation, target, (*cur, worker))?;
            } else {
                let _ = self.origin(&task.formation, target)?;
            }
        }
        let inherited = task
            .against
            .and_then(|id| self.ledger.obligations.get(&id))
            .and_then(|ob| ob.timing)
            .map(|timing| timing.window);
        let verification = self.pairing(&task.formation, &task.seat, task.duty)?;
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
            verification,
            investigation: None,
            continuation: None,
            author: None,
            worker: None,
            verdict: None,
            rejection: None,
            prior: None,
            resume: None,
            timing: window.or(inherited).map(Timing::new),
            created: crate::model::epoch(std::time::SystemTime::now()),
            dispatcher,
            judged: None,
            blocks: Default::default(),
            relief: None,
            basis: None,
            attempts: Vec::new(),
        };
        self.ledger.obligations.insert(id, item.clone());
        Ok(item)
    }

    pub(crate) fn origin(&self, formation: &str, target: u64) -> Outcome<&Obligation> {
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

    fn retire(&mut self, formation: &str, seat: &str, binding: Option<u64>, oid: u64) {
        let Some(form) = self.ledger.formations.get_mut(formation) else {
            return;
        };
        let Some(slot) = form.seats.get_mut(seat) else {
            return;
        };
        for item in &mut slot.history {
            if binding.is_none_or(|bid| item.id == bid) {
                item.outstanding.remove(&oid);
                item.flights.remove(&oid);
            }
        }
    }

    fn deduplicate(&self, formation: &str, base: String) -> String {
        if !self.published(formation, &base) {
            return base;
        }
        let mut suffix = 2usize;
        loop {
            let key = format!("{base}-{suffix}");
            if !self.published(formation, &key) {
                return key;
            }
            suffix += 1;
        }
    }

    pub(crate) fn published(&self, formation: &str, key: &str) -> bool {
        self.ledger
            .posts
            .iter()
            .any(|p| p.formation == formation && p.key == key)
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
