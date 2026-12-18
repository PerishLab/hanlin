use super::{Notice, Runner, current};
use crate::error::Outcome;
use crate::model::{Callback, Caller, Post, Vendor};
use crate::store::Store;

impl Runner {
    fn prepare(&self) -> Outcome<Option<(Caller, Post)>> {
        let id = &self.cfg.formation;
        Store::mutate(&self.cfg.home, |s| {
            let Some(caller) = current(s, id) else {
                return Ok(None);
            };
            let Some(post) = self.mention(s, &caller) else {
                return Ok(None);
            };
            if let Some(request) = s.ledger.requests.get_mut(&post.id) {
                request.callback = Callback::Unknown;
            }
            if caller.vendor == Vendor::Codex {
                s.quarantine(
                    id,
                    &caller,
                    post.sequence,
                    "pending: callback acknowledgement outstanding",
                )?;
            }
            Ok(Some((caller, post)))
        })
    }

    pub(super) fn mentions(&mut self) -> bool {
        let mut sent = false;
        loop {
            let Ok(Some((caller, post))) = self.prepare() else {
                return sent;
            };
            let title = format!("Hanlin · {}", self.cfg.formation);
            let body = format!(
                "Formation `{}` post {} from `{}`: {}",
                self.cfg.formation, post.reference, post.author, post.body
            );
            match self.callback(&caller, Notice::Mention(&post), &title, &body) {
                Ok(true) => sent = true,
                Ok(false) => return sent,
                Err(err) => {
                    eprintln!("caller notify post #{}: {err}", post.sequence);
                    self.failures
                        .mentions
                        .insert((caller.vendor, caller.target, post.sequence));
                    return sent;
                }
            }
            if let Err(err) = self.update(|s, id| {
                if let Some(request) = s.ledger.requests.get_mut(&post.id) {
                    request.callback = Callback::Delivered;
                }
                s.advance(id, &caller, post.sequence)
            }) {
                eprintln!("caller advance cursor: {err}");
                return sent;
            }
        }
    }

    pub(super) fn mention(&self, store: &Store, caller: &Caller) -> Option<Post> {
        if caller.held.is_some() {
            return None;
        }
        let floor = caller.cursor;
        let post = store.ledger.posts.iter().find(|p| {
            if !relevant(p, &self.cfg.formation, floor) {
                return false;
            }
            if p.binding.is_none() {
                return !store.reminded(&p.formation, p.sequence);
            }
            store.ledger.requests.get(&p.id).is_some_and(|r| {
                r.outcome(&store.ledger.formations[&p.formation]) == Callback::Pending
            })
        })?;
        if self
            .failures
            .mentions
            .contains(&(caller.vendor, caller.target.clone(), post.sequence))
        {
            return None;
        }
        Some(post.clone())
    }
}

fn relevant(post: &Post, formation: &str, cursor: u64) -> bool {
    post.formation == formation && post.sequence > cursor && post.directed()
}
