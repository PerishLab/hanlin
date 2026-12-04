use super::prompt::{Envelope, Origin, brief, nudge, primer, reminder};
use super::step::{Frame, fresh};
use super::{Runner, Worker};
use crate::adaptor::{Boot, Event, Session};
use crate::engine::Link;
use crate::error::Outcome;
use crate::model::{Binding, Delivery, Duty, Obligation, Observation, Post};
use crate::store::Store;
use std::collections::BTreeSet;
use std::time::SystemTime;

impl Runner {
    fn ctx<'a>(&'a self, seat: &'a str, binding: u64) -> Envelope<'a> {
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
        match event {
            Event::Accepted(d) => self.accept(seat, binding, d),
            Event::Completed => self.finish(seat, binding),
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

    fn accept(&mut self, seat: &str, binding: u64, detail: String) -> Outcome<()> {
        let ob = self
            .workers
            .get(seat)
            .and_then(|w| w.outstanding.iter().next().copied());
        let item = self.note(seat, binding, ob, (Delivery::Accepted, detail));
        self.ackdispatch(seat, None, item)
    }

    fn finish(&mut self, seat: &str, binding: u64) -> Outcome<()> {
        let ids: Vec<u64> = self
            .workers
            .get(seat)
            .map(|w| w.outstanding.iter().copied().collect())
            .unwrap_or_default();
        let pending = Store::query(&self.cfg.home, |s| {
            Ok(s.earliest(&self.cfg.formation, seat, &ids))
        })?;
        if let Some(ob) = pending {
            return self.remind(seat, binding, &ob);
        }
        if let Some(w) = self.workers.get_mut(seat) {
            w.outstanding.clear();
        }
        let item = self.note(
            seat,
            binding,
            ids.first().copied(),
            (Delivery::Completed, "turn completed".to_owned()),
        );
        self.ackdispatch(seat, None, item)
    }

    fn remind(&mut self, seat: &str, binding: u64, ob: &Obligation) -> Outcome<()> {
        let first = self
            .workers
            .get_mut(seat)
            .is_some_and(|w| w.reminded.insert(ob.id));
        let text = reminder(&self.ctx(seat, binding), ob);
        if first && let Some(w) = self.workers.get_mut(seat) {
            if let Err(err) = w.session.send(&text) {
                return self.abort(seat, binding, (Some(ob.id), err));
            }
            return Ok(());
        }
        self.freeze(
            seat,
            binding,
            (
                Some(ob.id),
                (
                    Delivery::Failed,
                    "turn ended without settling obligation".to_owned(),
                ),
            ),
        )
    }

    fn halt(&mut self, seat: &str, pair: (Delivery, String)) -> Outcome<()> {
        let Some((binding, ids)) = self
            .workers
            .get(seat)
            .map(|w| (w.binding, w.outstanding.iter().copied().collect::<Vec<_>>()))
        else {
            return Ok(());
        };
        let ob = Store::query(&self.cfg.home, |s| {
            Ok(s.earliest(&self.cfg.formation, seat, &ids).map(|o| o.id))
        })
        .ok()
        .flatten()
        .or_else(|| ids.first().copied());
        self.freeze(seat, binding, (ob, pair))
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
            .is_none_or(|w| !w.session.busy() && !w.outstanding.contains(&ob.id));
        if !idle {
            return Ok(());
        }
        self.authorize(ob, b)
            .or_else(|err| self.refuse(ob, b.id, err))?;
        if !self.workers.contains_key(seat)
            && let Err(err) = self.connect(snap, b, seat)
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
        let text = brief(&self.ctx(seat, b.id), ob, pass);
        Store::mutate(&self.cfg.home, |s| {
            s.flight(&self.cfg.formation, seat, (b.id, ob.id))
        })
        .or_else(|err| self.refuse(ob, b.id, err))?;
        let Some(w) = self.workers.get_mut(seat) else {
            return Ok(());
        };
        match w.session.send(&text) {
            Ok(delivery) => {
                w.outstanding.insert(ob.id);
                w.watermark = w.watermark.max(snap.latest);
                if let Some(seq) = ob.post {
                    w.steered.insert(seq);
                }
                let item = self.note(seat, b.id, Some(ob.id), (delivery, "dispatched".to_owned()));
                self.ackdispatch(seat, ob.post, item)
            }
            Err(err) => self.abort(seat, b.id, (Some(ob.id), err)),
        }
    }

    fn ackdispatch(&self, seat: &str, post: Option<u64>, item: Observation) -> Outcome<()> {
        let observed = SystemTime::now();
        Store::mutate(&self.cfg.home, |s| {
            if let Some(seq) = post {
                s.deliver(&self.cfg.formation, seat, seq)?;
            }
            s.timestamp(item, observed)
        })?;
        Ok(())
    }

    fn connect(&mut self, snap: &Frame, b: &Binding, seat: &str) -> Outcome<()> {
        let cwd = b
            .snapshot
            .cwd
            .clone()
            .unwrap_or_else(|| self.cfg.cwd.clone());
        let mut session = Session::connect(Boot {
            vendor: b.snapshot.vendor,
            model: b.snapshot.model.clone(),
            effort: b.snapshot.effort.clone(),
            cwd,
            primer: primer(
                (&self.cfg.exe, &self.cfg.home),
                &self.cfg.formation,
                seat,
                b.snapshot.charter.as_deref(),
            ),
            resume: b.session.clone(),
            policy: b.snapshot.policy,
        })?;
        let (sid, conf) = session.identity();
        let info = Link {
            formation: self.cfg.formation.clone(),
            seat: seat.to_owned(),
            binding: b.id,
            session: sid.to_owned(),
            confirmed: conf.map(str::to_owned),
        };
        if let Err(err) = Store::mutate(&self.cfg.home, |s| s.link(info)) {
            session.shutdown();
            return Err(err);
        }
        let steered = snap.delivered.get(seat).cloned().unwrap_or_default();
        self.workers.insert(
            seat.to_owned(),
            Worker {
                seat: seat.to_owned(),
                binding: b.id,
                session,
                outstanding: BTreeSet::new(),
                reminded: BTreeSet::new(),
                steered,
                watermark: snap.latest,
            },
        );
        Ok(())
    }

    pub(super) fn push(&mut self, seat: &str, post: &Post, pending: &[Obligation]) -> Outcome<()> {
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
                Store::mutate(&self.cfg.home, |s| {
                    s.deliver(&self.cfg.formation, seat, post.sequence)
                })?;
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
            return Store::mutate(&self.cfg.home, |s| {
                s.deliver(&self.cfg.formation, seat, post.sequence)
            });
        }
        let text = nudge(&self.ctx(seat, bid), post, decide);
        if let Some(oid) = decide {
            Store::mutate(&self.cfg.home, |s| {
                s.flight(&self.cfg.formation, seat, (bid, oid))
            })?;
        }
        let Some(w) = self.workers.get_mut(seat) else {
            return Ok(());
        };
        let fallback = decide.or_else(|| w.outstanding.iter().next().copied());
        match w.session.send(&text) {
            Ok(delivery) => {
                w.steered.insert(post.sequence);
                if let Some(oid) = decide {
                    w.outstanding.insert(oid);
                }
                let item = self.note(seat, bid, decide, (delivery, "busy_append".to_owned()));
                self.ackdispatch(seat, Some(post.sequence), item)
            }
            Err(err) => self.abort(seat, bid, (fallback, err)),
        }
    }
}
