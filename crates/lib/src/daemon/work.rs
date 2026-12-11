use super::prompt::{Envelope, Origin, brief, nudge, primer};
use super::step::{Frame, fresh};
use super::{Runner, Worker, git};
use crate::adaptor::{Boot, Event, Session};
use crate::engine::Link;
use crate::error::Outcome;
use crate::model::{Binding, Delivery, Duty, OBSERVER, Obligation, Observation, Post, SCOPE};
use crate::store::Store;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Instant, SystemTime};

impl Runner {
    pub(super) fn ctx<'a>(&'a self, seat: &'a str, binding: u64) -> Envelope<'a> {
        Envelope {
            exe: &self.cfg.exe,
            home: &self.cfg.home,
            formation: &self.cfg.formation,
            seat,
            binding,
        }
    }

    pub(super) fn settle(&mut self, seat: &str, event: Event) -> Outcome<()> {
        let Some(binding) = self.workers.get(seat).map(|w| w.binding) else {
            return Ok(());
        };
        if seat == OBSERVER {
            return self.event(binding, event);
        }
        match event {
            Event::Accepted(d) => self.accept(seat, binding, (Delivery::Accepted, d)),
            Event::Started(d) => self.accept(seat, binding, (Delivery::Started, d)),
            Event::Completed(usage) => self.finish(seat, binding, usage),
            Event::Unknown(d) => self.halt(seat, (Delivery::Unknown, d)),
            Event::Limited(d) => self.halt(seat, (Delivery::Limited, d)),
            Event::Auth(d) => self.halt(seat, (Delivery::Auth, d)),
            Event::Failed(d) => self.halt(seat, (Delivery::Failed, d)),
            Event::Closed => {
                self.workers.remove(seat);
                Ok(())
            }
        }
    }

    fn accept(&mut self, seat: &str, binding: u64, pair: (Delivery, String)) -> Outcome<()> {
        let ob = self
            .workers
            .get(seat)
            .and_then(|w| w.outstanding.keys().next().copied());
        let item = self.note(seat, binding, ob, pair);
        self.ackdispatch(seat, None, item)
    }

    fn halt(&mut self, seat: &str, pair: (Delivery, String)) -> Outcome<()> {
        let Some((binding, ids)) = self
            .workers
            .get(seat)
            .map(|w| (w.binding, w.outstanding.keys().copied().collect::<Vec<_>>()))
        else {
            return Ok(());
        };
        let ob = Store::query(&self.cfg.home, |s| {
            Ok(s.earliest(&self.cfg.formation, seat, &ids).map(|o| o.id))
        })
        .ok()
        .flatten()
        .or_else(|| ids.first().copied());
        self.freeze(seat, binding, (ob, pair), true)
    }

    pub(super) fn dispatch(&mut self, snap: &Frame, ob: &Obligation) -> Outcome<()> {
        let Some(b) = snap.bindings.get(&ob.seat) else {
            return Ok(());
        };
        if self.halted.contains(&(ob.id, b.id)) || self.staled.contains(&b.id) {
            return Ok(());
        }
        let seat = ob.seat.as_str();
        if self.workers.get(seat).is_some_and(|w| w.binding != b.id)
            && let Some(mut old) = self.workers.remove(seat)
        {
            old.session.shutdown();
        }
        let idle = self
            .workers
            .get(seat)
            .is_none_or(|w| !w.session.busy() && !w.outstanding.contains_key(&ob.id));
        if !idle {
            return Ok(());
        }
        self.authorize(ob, b)
            .or_else(|err| self.refuse(ob, b.id, err))?;
        if !self.workers.contains_key(seat)
            && let Err(err) = self.connect(Some(snap), b, seat)
        {
            return self.abort(seat, b.id, (Some(ob.id), err));
        }
        let origin = match (ob.duty, ob.against) {
            (Duty::Verify, Some(id)) => {
                Store::query(
                    &self.cfg.home,
                    |s| Ok(s.provenance(&self.cfg.formation, id)),
                )?
            }
            _ => None,
        };
        let pass = origin.as_ref().map(|(s, c)| Origin {
            seat: s,
            cwd: c.as_deref(),
        });
        let ctx = self.ctx(seat, b.id);
        let mut text = brief(&ctx, ob, pass);
        if let Some(post) = snap.posts.iter().find(|p| ob.resume == Some(p.sequence)) {
            text.push_str(&format!(
                "\n\nResume this obligation following board post #{} from `{}`:\n{}",
                post.sequence, post.author, post.body
            ));
        }
        match self.update(|s, form| s.flight(form, seat, (b.id, ob.id))) {
            Ok(true) => {}
            Ok(false) => return Ok(()),
            Err(err) => return self.refuse(ob, b.id, err),
        }
        let Some(w) = self.workers.get_mut(seat) else {
            return Ok(());
        };
        w.baseline
            .entry(ob.id)
            .or_insert_with(|| git::snapshot(&w.cwd));
        match w.session.send(&text) {
            Ok(delivery) => {
                w.outstanding.insert(ob.id, snap.latest);
                w.watermark = w.watermark.max(snap.latest);
                let reference = ob.resume.or(ob.post);
                w.steered.extend(reference);
                let item = self.note(seat, b.id, Some(ob.id), (delivery, "dispatched".to_owned()));
                self.ackdispatch(seat, reference, item)
            }
            Err(err) => self.abort(seat, b.id, (Some(ob.id), err)),
        }
    }

    pub(super) fn ackdispatch(
        &mut self,
        seat: &str,
        post: Option<u64>,
        mut item: Observation,
    ) -> Outcome<()> {
        let observed = SystemTime::now();
        if item.delivery == Delivery::Started
            && let Some(w) = self.workers.get_mut(seat)
            && w.binding == item.binding
        {
            w.clock = Some(Instant::now());
        }
        let continuing = item.delivery == Delivery::Completed
            && self
                .workers
                .get(seat)
                .is_some_and(|w| w.binding == item.binding && w.session.busy());
        self.update(|s, form| {
            if let Some(seq) = post {
                s.deliver(form, seat, seq)?;
            }
            if matches!(item.delivery, Delivery::Started | Delivery::Completed) {
                let turn = s
                    .ledger()
                    .observations
                    .iter()
                    .rev()
                    .filter(|prior| prior.binding == item.binding)
                    .take_while(|prior| prior.delivery != Delivery::Completed)
                    .find(|prior| {
                        prior.delivery == Delivery::Started
                            || (prior.delivery == Delivery::Queued
                                && matches!(prior.detail.as_str(), "dispatched" | "reminder"))
                    });
                if let Some(prior) = turn {
                    item.obligation = prior.obligation;
                }
            }
            s.record(item, observed, continuing)?;
            Ok(())
        })?;
        Ok(())
    }

    pub(super) fn connect(&mut self, snap: Option<&Frame>, b: &Binding, seat: &str) -> Outcome<()> {
        let cwd = b
            .snapshot
            .cwd
            .clone()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| self.cfg.cwd.clone());
        let mut env = b.snapshot.env.clone();
        let guide = if seat == OBSERVER {
            env.insert(SCOPE.to_owned(), b.id.to_string());
            super::observer::charter().to_owned()
        } else {
            primer(
                (&self.cfg.exe, &self.cfg.home),
                &self.cfg.formation,
                seat,
                b.snapshot.charter.as_deref(),
            )
        };
        let mut session = Session::connect(Boot {
            vendor: b.snapshot.vendor,
            model: b.snapshot.model.clone(),
            effort: b.snapshot.effort.clone(),
            cwd: cwd.clone(),
            primer: guide,
            resume: b.session.clone(),
            policy: b.snapshot.policy,
            env,
        })?;
        let (sid, conf) = session.identity();
        let info = Link {
            formation: self.cfg.formation.clone(),
            seat: seat.to_owned(),
            binding: b.id,
            session: sid.to_owned(),
            confirmed: conf.map(str::to_owned),
        };
        let linked = self.update(|s, _| s.link(info).map(|_| ()));
        if !matches!(linked, Ok(true)) {
            session.shutdown();
            return linked.map(|_| ());
        }
        let steered = snap
            .and_then(|s| s.delivered.get(seat))
            .cloned()
            .unwrap_or_default();
        self.workers.insert(
            seat.to_owned(),
            Worker {
                seat: seat.to_owned(),
                binding: b.id,
                session,
                cwd,
                outstanding: BTreeMap::new(),
                baseline: BTreeMap::new(),
                reminded: BTreeSet::new(),
                steered,
                watermark: snap.map_or(0, |s| s.latest),
                clock: None,
            },
        );
        Ok(())
    }

    pub(super) fn push(&mut self, seat: &str, post: &Post, pending: &[Obligation]) -> Outcome<()> {
        if pending
            .iter()
            .any(|ob| ob.seat == seat && ob.resume == Some(post.sequence))
        {
            return Ok(());
        }
        let Some((bid, busy)) = self
            .workers
            .get(seat)
            .filter(|w| fresh(post, &w.seat, w.watermark, &w.steered))
            .map(|w| (w.binding, w.session.busy()))
        else {
            return Ok(());
        };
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
            pending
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
                if let Some(oid) = decide {
                    w.outstanding.insert(oid, post.sequence);
                }
                let item = self.note(seat, bid, decide, (delivery, "busy_append".to_owned()));
                self.ackdispatch(seat, Some(post.sequence), item)
            }
            Err(err) => self.abort(seat, bid, (fallback, err)),
        }
    }
}
