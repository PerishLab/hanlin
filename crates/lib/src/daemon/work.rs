use super::prompt::{Context, Origin, brief, nudge, primer, reminder};
use super::step::fresh;
use super::{Runner, Worker};
use crate::adaptor::{Boot, Event, Session};
use crate::engine::Link;
use crate::error::Outcome;
use crate::model::{Binding, Delivery, Duty, Obligation, Post, Seat, State};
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
        Store::mutate(&self.cfg.home, |s| s.observe(item))?;
        Ok(())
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
        Store::mutate(&self.cfg.home, |s| s.observe(item))?;
        Ok(())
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

    pub(super) fn dispatch(&mut self, b: &Binding, ob: &Obligation, latest: u64) -> Outcome<()> {
        if self.staled.contains(&b.id) {
            return Ok(());
        }
        let seat = ob.seat.as_str();
        if self.workers.get(seat).is_some_and(|w| w.binding != b.id)
            && let Some(mut old) = self.workers.remove(seat)
        {
            old.session.shutdown();
        }
        if !self.workers.contains_key(seat)
            && let Err(err) = self.connect(b, seat, latest)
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
                w.steered = latest;
                let item = self.note(seat, b.id, Some(ob.id), (delivery, "dispatched".to_owned()));
                Store::mutate(&self.cfg.home, |s| s.observe(item))?;
                Ok(())
            }
            Err(err) => self.abort(seat, b.id, (Some(ob.id), err)),
        }
    }

    fn connect(&mut self, b: &Binding, seat: &str, latest: u64) -> Outcome<()> {
        let mut session = Session::connect(Boot {
            vendor: b.snapshot.vendor,
            model: b.snapshot.model.clone(),
            cwd: b
                .snapshot
                .cwd
                .clone()
                .unwrap_or_else(|| self.cfg.cwd.clone()),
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
        self.workers.insert(
            seat.to_owned(),
            Worker {
                seat: seat.to_owned(),
                binding: b.id,
                session,
                current: None,
                reminded: BTreeSet::new(),
                steered: latest,
            },
        );
        Ok(())
    }

    pub(super) fn push(&mut self, seat: &str, post: &Post) -> Outcome<()> {
        let target = self
            .workers
            .get(seat)
            .filter(|w| w.session.busy() && fresh(post, &w.seat, w.steered))
            .map(|w| (w.binding, w.current));
        if let Some((bid, cur)) = target
            && let Some(w) = self.workers.get_mut(seat)
        {
            match w.session.send(&nudge(post)) {
                Ok(delivery) => {
                    w.steered = post.sequence;
                    let item = self.note(seat, bid, cur, (delivery, "busy_append".to_owned()));
                    Store::mutate(&self.cfg.home, |s| s.observe(item))?;
                }
                Err(err) => return self.abort(seat, bid, (cur, err)),
            }
        }
        Ok(())
    }
}

fn origintarget(store: &Store, formation: &str, id: u64) -> Option<(String, Option<PathBuf>)> {
    let ob = store.ledger.obligations.get(&id)?;
    let seat = store
        .ledger
        .formations
        .get(formation)
        .and_then(|f| f.seats.get(&ob.seat));
    let cwd = seat.and_then(|s| origincwd(s, ob.author));
    Some((ob.seat.clone(), cwd))
}

fn origincwd(seat: &Seat, author: Option<u64>) -> Option<PathBuf> {
    if let Some(bid) = author
        && let Some(dir) = seat
            .history
            .iter()
            .find(|b| b.id == bid)
            .and_then(|b| b.snapshot.cwd.clone())
    {
        return Some(dir);
    }
    seat.cwd.clone()
}
