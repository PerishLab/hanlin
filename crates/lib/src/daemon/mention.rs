use super::Runner;
use super::prompt::nudge;
use super::step::{Frame, fresh};
use crate::error::Outcome;
use crate::model::{Duty, Post};

impl Runner {
    pub(super) fn push(&mut self, seat: &str, post: &Post, snap: &Frame) -> Outcome<()> {
        let Some((bid, busy)) = self
            .workers
            .get(seat)
            .filter(|w| fresh(post, &w.seat, w.watermark, &w.steered))
            .map(|w| (w.binding, w.session.busy()))
        else {
            return Ok(());
        };
        let recipient = snap.recipients.get(&post.sequence);
        if recipient.is_some_and(|parent| *parent != bid) {
            return Ok(());
        }
        let resume = snap
            .pending
            .iter()
            .find(|ob| ob.seat == seat && ob.resume == Some(post.sequence));
        if resume.is_some() && (!busy || recipient.is_none()) {
            return Ok(());
        }
        if !busy {
            if !post.reply {
                if let Some(w) = self.workers.get_mut(seat) {
                    w.watermark = w.watermark.max(post.sequence);
                    w.steered.insert(post.sequence);
                }
                self.update(|s, form| s.deliver(form, seat, post.sequence))?;
            }
            return Ok(());
        }
        let decide = post.reply.then(|| {
            snap.pending
                .iter()
                .find(|o| o.seat == seat && o.duty == Duty::Decide && o.post == Some(post.sequence))
                .map(|o| o.id)
        });
        let decide = decide.flatten();
        if post.reply && decide.is_none() {
            if let Some(w) = self.workers.get_mut(seat) {
                w.steered.insert(post.sequence);
            }
            return self
                .update(|s, form| s.deliver(form, seat, post.sequence))
                .map(|_| ());
        }
        let text = nudge(&self.ctx(seat, bid), post, decide);
        if let Some(oid) = decide {
            self.update(|s, form| s.flight(form, seat, (bid, oid)))?;
        } else if self.closed()? {
            return Ok(());
        }
        let Some(w) = self.workers.get_mut(seat) else {
            return Ok(());
        };
        let fallback = decide.or_else(|| w.outstanding.keys().next().copied());
        match w.session.send(&text) {
            Ok(delivery) => {
                w.steered.insert(post.sequence);
                if let Some(oid) = decide.or_else(|| resume.map(|ob| ob.id)) {
                    w.outstanding.insert(oid, post.sequence);
                }
                let item = self.note(seat, bid, decide, (delivery, "busy_append".to_owned()));
                self.ackdispatch(seat, Some(post.sequence), item)
            }
            Err(err) => self.abort(seat, bid, (fallback, err)),
        }
    }
}
