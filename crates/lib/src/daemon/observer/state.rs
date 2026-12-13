use super::now;
use crate::board::Draft;
use crate::engine::observer::business;
use crate::engine::{Profile, Request};
use crate::error::{Class, Fault, Outcome};
use crate::model::{
    Binding, Delivery, Formation, OBSERVER, Observation, Retrospective, Review, Status, Usage,
    Verdict,
};
use crate::store::Store;
use std::path::Path;

impl Store {
    pub(super) fn commence(&mut self, id: &str, deadline: u64) -> Outcome<Formation> {
        let form = self.formation(id)?;
        if form.status == Status::Closed {
            return Ok(form.clone());
        }
        self.closable(id)?;
        let form = self.opened(id)?;
        if form.observer.review.is_some() {
            return Ok(form.clone());
        }
        let elapsed = self.duration(form);
        let (outcome, detail) = if !form.observer.enabled {
            (Verdict::Disabled, "close review disabled")
        } else if elapsed.is_none() {
            (Verdict::Skipped, "business duration unavailable")
        } else if elapsed <= Some(form.observer.after.saturating_mul(1000)) {
            (
                Verdict::Skipped,
                "business duration did not exceed the threshold",
            )
        } else {
            (Verdict::Preparing, "preparing close review")
        };
        let review = Retrospective {
            id: self.allocate(),
            outcome,
            elapsed,
            deadline: outcome.pending().then_some(deadline),
            binding: None,
            post: None,
            detail: Some(detail.to_owned()),
            receipt: Some(Default::default()),
            outdated: false,
            failure: None,
            report: None,
            through: None,
            settlement: None,
        };
        self.open(id)?.observer.review = Some(review);
        Ok(self.opened(id)?.clone())
    }

    fn duration(&self, form: &Formation) -> Option<u64> {
        let end = form.settlement?;
        let mut work = self
            .ledger
            .obligations
            .values()
            .filter(|ob| business(form, ob));
        let first = work.next()?.created?;
        let start = work.try_fold(first, |first, ob| Some(first.min(ob.created?)))?;
        end.checked_sub(start)
    }

    pub(super) fn formation(&self, id: &str) -> Outcome<&Formation> {
        self.ledger
            .formations
            .get(id)
            .ok_or_else(|| crate::engine::missing("formation", id))
    }

    pub(super) fn reviewing(&mut self, id: &str) -> Outcome<&mut Retrospective> {
        self.open(id)?.observer.review.as_mut().ok_or_else(inactive)
    }

    pub(super) fn recruit(&mut self, id: &str, cwd: &Path) -> Outcome<Binding> {
        let form = self.opened(id)?;
        let review = live(form)?;
        if review.outcome != Verdict::Preparing {
            return Err(inactive());
        }
        let tier = form.observer.tier;
        let template = form
            .observer
            .template
            .as_ref()
            .map(|selected| &selected.name)
            .or_else(|| {
                form.seats
                    .values()
                    .filter(|seat| !crate::engine::observer(seat))
                    .filter_map(|seat| {
                        seat.template
                            .as_ref()
                            .or_else(|| seat.history.last().map(|b| &b.snapshot.template))
                    })
                    .find(|name| {
                        self.ledger.templates.get(*name).is_some_and(|tpl| {
                            tpl.pool(tier).iter().any(|candidate| candidate.healthy)
                        })
                    })
            })
            .cloned()
            .ok_or_else(|| {
                Fault::new(
                    Class::Policy,
                    "no business template supplies the observer tier",
                )
            })?;
        let binding = self.monitor(Request {
            formation: id.to_owned(),
            seat: OBSERVER.to_owned(),
            worker: format!("observer-{}", review.id),
            role: Some(OBSERVER.to_owned()),
            template,
            tier: Some(tier),
            pin: None,
            entry: "resident".to_owned(),
            confirmed: None,
            session: None,
            cwd: Some(cwd.to_owned()),
            distinct: false,
        })?;
        let profile = Profile {
            formation: id,
            seat: OBSERVER,
            template: &binding.snapshot.template,
            tier: Some(tier),
            cwd,
        };
        let binding = if self.screen(&profile, &binding, None)? {
            self.slot(id, OBSERVER)?
                .history
                .last()
                .cloned()
                .ok_or_else(inactive)?
        } else {
            binding
        };
        self.probe(
            (id, OBSERVER, binding.id),
            &binding.snapshot,
            crate::engine::quota::now(),
        );
        self.reviewing(id)?.binding = Some(binding.id);
        Ok(binding)
    }

    pub(super) fn dispatch(&mut self, id: &str, binding: u64) -> Outcome<bool> {
        self.closable(id)?;
        let form = self.opened(id)?;
        let review = live(form)?;
        if review.outcome != Verdict::Preparing || review.binding != Some(binding) {
            return Ok(false);
        }
        let elapsed = self.duration(form);
        let settlement = form.settlement;
        let after = form.observer.after;
        let through = self.ledger.counter;
        let review = self.reviewing(id)?;
        review.elapsed = elapsed;
        if elapsed <= Some(after.saturating_mul(1000)) {
            review.outcome = Verdict::Skipped;
            review.detail =
                Some("business duration did not exceed the threshold or is unavailable".into());
            return Ok(false);
        }
        review.outcome = Verdict::Sending;
        review.detail = Some("dispatch claimed; consumption unconfirmed".into());
        review.through = Some(through);
        review.settlement = settlement;
        Ok(true)
    }

    pub(super) fn reviewed(
        &mut self,
        id: &str,
        binding: u64,
        event: (Delivery, String, Option<Usage>),
    ) -> Outcome<Observation> {
        let (delivery, detail, usage) = event;
        self.observe(Observation {
            id: 0,
            formation: id.to_owned(),
            seat: OBSERVER.to_owned(),
            binding,
            obligation: None,
            delivery,
            detail,
            usage: usage.and_then(Usage::present),
            elapsed: None,
            at: None,
        })
    }

    pub(super) fn finalize(&mut self, id: &str, expired: bool) -> Outcome<Formation> {
        let form = self.formation(id)?;
        if form.status == Status::Closed {
            return Ok(form.clone());
        }
        self.closable(id)?;
        let form = self.opened(id)?;
        let mut review = form.observer.review.clone().ok_or_else(inactive)?;
        if expired && review.outcome.pending() {
            let started = self.ledger.observations.iter().any(|obs| {
                obs.formation == id
                    && Some(obs.binding) == review.binding
                    && obs.delivery == Delivery::Started
            });
            let (outcome, delivery, detail) = match review.outcome {
                Verdict::Sending if !started && review.report.is_none() => (
                    Verdict::Unknown,
                    Delivery::Unknown,
                    "deadline elapsed with delivery unconfirmed",
                ),
                Verdict::Preparing if review.failure.is_some() => (
                    Verdict::Failed,
                    Delivery::Failed,
                    "deadline elapsed after a definite pre-send failure",
                ),
                _ => (
                    Verdict::Timeout,
                    Delivery::Failed,
                    "close review exceeded its deadline",
                ),
            };
            if let Some(binding) = review.binding {
                self.reviewed(id, binding, (delivery, detail.into(), None))?;
            }
            review.outcome = outcome;
            review.detail = Some(detail.into());
        }
        if review.outcome.pending() {
            return Err(inactive());
        }
        let form = self.opened(id)?;
        review.outdated = review.through.is_some_and(|through| {
            review.settlement != form.settlement
                || self
                    .ledger
                    .obligations
                    .values()
                    .any(|ob| ob.id > through && business(form, ob))
        });
        if !review.outdated
            && let Some(body) = review.report.take()
        {
            let binding = review
                .binding
                .filter(|_| review.through.is_some())
                .ok_or_else(inactive)?;
            let post = self.forward(
                Draft {
                    formation: id.to_owned(),
                    author: OBSERVER.to_owned(),
                    binding: Some(binding),
                    key: format!("close-review-{}", review.id),
                    body,
                    mentions: vec!["coordinator".into()],
                    reply: false,
                },
                Review {
                    id: review.id,
                    outcome: review.outcome,
                },
            )?;
            review.post = Some(post.sequence);
        }
        if let Some(receipt) = &mut review.receipt {
            receipt.disposed = Some(now());
            let end = if review.outcome == Verdict::Timeout {
                review.deadline
            } else {
                receipt.end
            };
            receipt.wait = end
                .zip(receipt.received)
                .and_then(|(end, received)| end.checked_sub(received));
        }
        if self.opened(id)?.seats.contains_key(OBSERVER) {
            self.revoke(id, OBSERVER)?;
        }
        self.open(id)?.observer.review = Some(review);
        self.close(id)
    }
}

pub(super) fn live(form: &Formation) -> Outcome<&Retrospective> {
    valid(form, now())
}

pub(super) fn valid(form: &Formation, at: u64) -> Outcome<&Retrospective> {
    form.observer
        .review
        .as_ref()
        .filter(|r| r.outcome.pending() && r.deadline.is_some_and(|deadline| at < deadline))
        .ok_or_else(inactive)
}

pub(super) fn inactive() -> Fault {
    Fault::new(Class::Conflict, "close review is no longer active")
}
