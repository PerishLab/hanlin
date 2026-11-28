use super::prompt::{Context, Origin, brief, nudge, primer, reminder};
use super::step::{Frame, fresh};
use super::{Runner, Worker};
use crate::adaptor::{Boot, Event, Session};
use crate::engine::Link;
use crate::error::Outcome;
use crate::model::{Activity, Binding, Delivery, Duty, Obligation, Observation, Post, State};
use crate::store::Store;
use std::collections::BTreeSet;
use std::path::PathBuf;

impl Runner {
    pub(super) fn settle(&mut self, seat: &str, event: Event) -> Outcome<()> {
        let Some((binding, current)) = self.workers.get(seat).map(|w| (w.binding, w.current))
        else {
            return Ok(());
        };
        match event {
            Event::Accepted(d) => self.accept(seat, (binding, current), d),
            Event::Completed => self.finish(seat, binding, current),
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

    fn accept(&mut self, seat: &str, pair: (u64, Option<u64>), detail: String) -> Outcome<()> {
        let item = self.note(seat, pair.0, pair.1, (Delivery::Accepted, detail));
        self.ackdispatch(seat, None, item)
    }

    fn finish(&mut self, seat: &str, binding: u64, current: Option<u64>) -> Outcome<()> {
        let pending = Store::query(&self.cfg.home, |s| {
            Ok(current.and_then(|id| s.ledger.obligations.get(&id).cloned()))
        })?;
        if let Some(ob) = pending
            && ob.state == State::Pending
        {
            return self.remind(seat, binding, &ob);
        }
        if let Some(w) = self.workers.get_mut(seat) {
            w.current = None;
        }
        let item = self.note(
            seat,
            binding,
            current,
            (Delivery::Completed, "turn completed".to_owned()),
        );
        self.ackdispatch(seat, None, item)
    }

    fn remind(&mut self, seat: &str, binding: u64, ob: &Obligation) -> Outcome<()> {
        let first = self
            .workers
            .get_mut(seat)
            .is_some_and(|w| w.reminded.insert(ob.id));
        if first && let Some(w) = self.workers.get_mut(seat) {
            let ctx = Context {
                exe: &self.cfg.exe,
                home: &self.cfg.home,
                formation: &self.cfg.formation,
                seat,
                binding,
            };
            if let Err(err) = w.session.send(&reminder(&ctx, ob)) {
                return self.abort(seat, binding, (Some(ob.id), err));
            }
            return Ok(());
        }
        self.halt(
            seat,
            (
                Delivery::Failed,
                "turn ended without settling obligation".to_owned(),
            ),
        )
    }

    fn halt(&mut self, seat: &str, pair: (Delivery, String)) -> Outcome<()> {
        let Some((binding, current)) = self.workers.get(seat).map(|w| (w.binding, w.current))
        else {
            return Ok(());
        };
        self.freeze(seat, binding, (current, pair))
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
        if !self.workers.contains_key(seat)
            && let Err(err) = self.connect(snap, b, seat)
        {
            return self.abort(seat, b.id, (Some(ob.id), err));
        }
        let origin = match (ob.duty, ob.against) {
            (Duty::Verify, Some(id)) => Store::query(&self.cfg.home, |s| {
                Ok(origintarget(s, &self.cfg.formation, id))
            })?,
            _ => None,
        };
        let Some(w) = self.workers.get_mut(seat) else {
            return Ok(());
        };
        if w.session.busy() || w.current == Some(ob.id) {
            return Ok(());
        }
        let ctx = Context {
            exe: &self.cfg.exe,
            home: &self.cfg.home,
            formation: &self.cfg.formation,
            seat,
            binding: b.id,
        };
        let pass = origin.as_ref().map(|(s, c)| Origin {
            seat: s,
            cwd: c.as_deref(),
        });
        match w.session.send(&brief(&ctx, ob, pass)) {
            Ok(delivery) => {
                w.current = Some(ob.id);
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
        Store::mutate(&self.cfg.home, |s| {
            if let Some(seq) = post {
                s.deliver(&self.cfg.formation, seat, seq)?;
            }
            s.observe(item)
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
            cwd,
            primer: primer(&self.cfg.exe, &self.cfg.home, &self.cfg.formation, seat),
            resume: b.session.clone(),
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
                current: None,
                reminded: BTreeSet::new(),
                steered,
                watermark: snap.latest,
            },
        );
        Ok(())
    }

    pub(super) fn push(&mut self, seat: &str, post: &Post) -> Outcome<()> {
        let Some((bid, cur, busy)) = self
            .workers
            .get(seat)
            .filter(|w| fresh(post, &w.seat, w.watermark, &w.steered))
            .map(|w| (w.binding, w.current, w.session.busy()))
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
        let ctx = Context {
            exe: &self.cfg.exe,
            home: &self.cfg.home,
            formation: &self.cfg.formation,
            seat,
            binding: bid,
        };
        let text = nudge(&ctx, post);
        let Some(w) = self.workers.get_mut(seat) else {
            return Ok(());
        };
        match w.session.send(&text) {
            Ok(delivery) => {
                w.steered.insert(post.sequence);
                let item = self.note(seat, bid, cur, (delivery, "busy_append".to_owned()));
                self.ackdispatch(seat, Some(post.sequence), item)
            }
            Err(err) => self.abort(seat, bid, (cur, err)),
        }
    }

    pub(super) fn rescue(&mut self, snap: &Frame) -> Outcome<bool> {
        let mut created = false;
        let seats: Vec<String> = snap.bindings.keys().cloned().collect();
        for seat in seats {
            if self.eligible(snap, &seat) && self.enqueue(snap, &seat)? {
                created = true;
            }
        }
        Ok(created)
    }

    fn eligible(&self, snap: &Frame, seat: &str) -> bool {
        let active = snap
            .bindings
            .get(seat)
            .is_some_and(|b| !self.staled.contains(&b.id) && b.activity == Activity::Idle);
        let free = self
            .workers
            .get(seat)
            .is_none_or(|w| !w.session.busy() && w.current.is_none());
        let pending = snap.pending.iter().any(|o| o.seat == seat);
        active && free && !pending
    }

    fn enqueue(&self, snap: &Frame, seat: &str) -> Outcome<bool> {
        let fb = || snap.delivered.get(seat).cloned().unwrap_or_default();
        let steered = self
            .workers
            .get(seat)
            .map_or_else(fb, |w| w.steered.clone());
        let mut added = false;
        for post in &snap.posts {
            if post.reply && fresh(post, seat, 0, &steered) {
                let hit = Store::mutate(&self.cfg.home, |s| {
                    s.followup(&self.cfg.formation, seat, post)
                })?;
                added = added || hit;
            }
        }
        Ok(added)
    }
}

fn origintarget(store: &Store, formation: &str, id: u64) -> Option<(String, Option<PathBuf>)> {
    let ob = store.ledger.obligations.get(&id)?;
    let seat = store
        .ledger
        .formations
        .get(formation)?
        .seats
        .get(&ob.seat)?;
    let hist = ob
        .author
        .and_then(|bid| seat.history.iter().find(|b| b.id == bid));
    Some((
        ob.seat.clone(),
        hist.and_then(|b| b.snapshot.cwd.clone())
            .or_else(|| seat.cwd.clone()),
    ))
}
