use super::Runner;
use super::prompt::nudge;
use super::step::{Frame, fresh};
use crate::adaptor::Session;
use crate::error::Outcome;
use crate::model::{Duty, Post};
use crate::store::Store;

impl Runner {
    pub(super) fn advise(&mut self, seat: &str, snap: &Frame) -> Outcome<()> {
        let Some(worker) = self.workers.get(seat).filter(|worker| {
            !worker.scout && worker.session.busy() && !matches!(worker.session, Session::Santi(_))
        }) else {
            return Ok(());
        };
        if worker.decision == snap.decision {
            return Ok(());
        }
        let bid = worker.binding;
        let formation = &self.cfg.formation;
        let pending = snap.pending.iter().filter(|ob| {
            ob.seat == seat
                && matches!(ob.duty, Duty::Implement | Duty::Repair | Duty::Verify)
                && worker.outstanding.contains_key(&ob.id)
        });
        let Some((obligation, previous, current)) = Store::query(&self.cfg.home, |s| {
            if s.closed(formation) {
                return Ok(None);
            }
            let current = s.decision(formation)?;
            let mut active = pending
                .filter(|ob| s.dispatchable(formation, seat, (bid, ob.id)))
                .map(|ob| &s.ledger.obligations[&ob.id])
                .peekable();
            let Some(obligation) = active.peek().map(|ob| ob.id) else {
                return Ok(None);
            };
            let previous = active
                .flat_map(|ob| &ob.attempts)
                .filter(|attempt| attempt.binding == bid)
                .max_by_key(|attempt| attempt.id)
                .map(|attempt| &attempt.decision)
                .filter(|decision| decision.follows(&worker.decision))
                .unwrap_or(&worker.decision);
            Ok(Some((obligation, previous.clone(), current)))
        })?
        else {
            return Ok(());
        };
        let text = (current != previous).then(|| self.ctx(seat, bid).notice(&previous, &current));
        let worker = self
            .workers
            .get_mut(seat)
            .expect("worker is still connected");
        worker.decision = current;
        let Some(text) = text else {
            return Ok(());
        };
        match worker.session.send(&text) {
            Ok(delivery) => {
                let item = self.note(
                    seat,
                    bid,
                    Some(obligation),
                    (delivery, "decision_update".to_owned()),
                );
                self.ackdispatch(seat, None, item)
            }
            Err(err) => self.uncertain(seat, bid, Some(obligation), err),
        }
    }

    pub(super) fn push(&mut self, seat: &str, post: &Post, snap: &Frame) -> Outcome<()> {
        let Some(worker) = self
            .workers
            .get(seat)
            .filter(|w| fresh(post, &w.seat, w.watermark, &w.steered))
        else {
            return Ok(());
        };
        let (bid, busy) = (worker.binding, worker.session.busy());
        let recipient = snap.recipients.get(&post.sequence);
        if recipient.is_some_and(|parent| parent.binding != bid) {
            return Ok(());
        }
        if recipient
            .and_then(|parent| parent.obligation)
            .is_some_and(|id| !worker.outstanding.contains_key(&id))
        {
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
        let mut text = nudge(&self.ctx(seat, bid), post, decide);
        let obligation = decide.or_else(|| resume.map(|ob| ob.id));
        let decision = if let Some(oid) = obligation {
            let Some(context) = self.claim(seat, (bid, oid))? else {
                return Ok(());
            };
            context.append(&mut text);
            Some(context.current)
        } else if self.closed()? {
            return Ok(());
        } else {
            None
        };
        let Some(w) = self.workers.get_mut(seat) else {
            return Ok(());
        };
        let fallback = obligation.or_else(|| w.outstanding.keys().next().copied());
        match w.session.send(&text) {
            Ok(delivery) => {
                w.steered.insert(post.sequence);
                if let Some(oid) = obligation {
                    w.outstanding.insert(oid, post.sequence);
                }
                if let Some(decision) = decision {
                    w.decision = decision;
                }
                let item = self.note(seat, bid, decide, (delivery, "busy_append".to_owned()));
                self.ackdispatch(seat, Some(post.sequence), item)
            }
            Err(err) => self.uncertain(seat, bid, fallback, err),
        }
    }
}
