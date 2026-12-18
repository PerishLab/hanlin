use super::{Draft, Task};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Activity, Dispatch, Duty, Lifecycle, Post, Seat, State};
use crate::store::Store;
use std::collections::BTreeSet;

pub fn targets(mentions: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for item in mentions {
        if item == "coordinator" {
            continue;
        }
        if seen.insert(item.clone()) {
            out.push(item.clone());
        }
    }
    out
}

impl Store {
    pub(crate) fn preflight(&self, draft: &Draft) -> Outcome<()> {
        let list = targets(&draft.mentions);
        if list.is_empty() {
            return Err(Fault::new(
                Class::Input,
                "reply requires at least one seat mention",
            ));
        }
        let form = self.opened(&draft.formation)?;
        for seat in &list {
            let slot = form
                .seats
                .get(seat)
                .ok_or_else(|| Fault::new(Class::Missing, format!("unknown seat: {seat}")))?;
            eligible(slot)?;
        }
        Ok(())
    }

    pub(crate) fn quiesce(&mut self, post: &Post) {
        for seat in targets(&post.mentions) {
            if !self.busy(&post.formation, &seat)
                && let Some(form) = self.ledger.formations.get_mut(&post.formation)
                && let Some(slot) = form.seats.get_mut(&seat)
            {
                slot.delivered.insert(post.sequence);
            }
        }
    }

    pub fn deliver(&mut self, formation: &str, seat: &str, sequence: u64) -> Outcome<()> {
        if let Some(form) = self.ledger.formations.get_mut(formation)
            && let Some(slot) = form.seats.get_mut(seat)
        {
            slot.delivered.insert(sequence);
        }
        Ok(())
    }

    pub(crate) fn route(&mut self, post: &Post) -> Outcome<()> {
        for seat in targets(&post.mentions) {
            self.queue(
                Task {
                    formation: post.formation.clone(),
                    seat,
                    duty: Duty::Decide,
                    summary: summary(post),
                    post: Some(post.sequence),
                    artifact: None,
                    against: None,
                },
                None,
                post.binding
                    .map(Dispatch::Binding)
                    .or_else(|| (post.author == "coordinator").then_some(Dispatch::Coordinator)),
            )?;
        }
        Ok(())
    }

    fn busy(&self, formation: &str, seat: &str) -> bool {
        if self.pending(formation, seat) {
            return true;
        }
        self.ledger
            .formations
            .get(formation)
            .and_then(|f| f.seats.get(seat))
            .and_then(|s| {
                s.current
                    .and_then(|id| s.history.iter().find(|b| b.id == id))
            })
            .is_some_and(|b| b.lifecycle == Lifecycle::Active && b.activity == Activity::Running)
    }

    fn pending(&self, formation: &str, seat: &str) -> bool {
        self.ledger
            .obligations
            .values()
            .any(|o| o.formation == formation && o.seat == seat && o.state == State::Pending)
    }
}

fn eligible(slot: &Seat) -> Outcome<()> {
    let active = slot
        .current
        .and_then(|id| slot.history.iter().find(|b| b.id == id));
    if slot.current.is_some() && active.is_none_or(|b| b.lifecycle != Lifecycle::Active) {
        return Err(Fault::new(
            Class::Conflict,
            format!("seat {} binding is not active", slot.name),
        ));
    }
    if active.is_some() || (slot.cwd.is_some() && slot.template.is_some()) {
        return Ok(());
    }
    Err(Fault::new(
        Class::Input,
        format!("seat {} requires saved cwd and template", slot.name),
    ))
}

fn summary(post: &Post) -> String {
    format!(
        "Reply to post #{} from {}: {}",
        post.sequence, post.author, post.body
    )
}

fn leading(body: &str) -> bool {
    body.trim_start()
        .strip_prefix("@coordinator")
        .is_some_and(|tail| {
            tail.chars().next().is_none_or(|c| {
                c.is_whitespace()
                    || ",:;!?()[]{}<>，。：；！？、（）【】「」『』《》〈〉〔〕［］｛｝“”‘’—…"
                        .contains(c)
                    || period(tail)
            })
        })
}

fn period(tail: &str) -> bool {
    tail.strip_prefix('.')
        .is_some_and(|rest| rest.chars().next().is_none_or(char::is_whitespace))
}

fn identical(post: &Post, draft: &Draft) -> bool {
    let author = post.author == draft.author && post.binding == draft.binding;
    let recipients = post.mentions == draft.mentions && post.reply == draft.reply;
    author && recipients && post.body == draft.body
}

impl Store {
    pub fn existing(&self, draft: &Draft) -> Outcome<Option<Post>> {
        let requested = draft.mentions.iter().any(|m| m == "coordinator");
        if draft.binding.is_some() && !requested && leading(&draft.body) {
            return Err(Fault::new(
                Class::Input,
                "Leading @coordinator requires --mention coordinator. Append --mention coordinator to this post command and retry. For board evidence, quote the address instead.",
            ));
        }
        let Some(post) = self
            .ledger
            .posts
            .iter()
            .find(|p| p.formation == draft.formation && p.key == draft.key)
        else {
            return Ok(None);
        };
        if (requested || post.directed()) && !identical(post, draft) {
            return Err(Fault::new(
                Class::Conflict,
                "Post key already used with different content or recipients. No new callback requested. Use a new --key for a new request.",
            ));
        }
        Ok(Some(post.clone()))
    }
}
