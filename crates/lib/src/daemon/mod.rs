pub mod prompt;
mod step;

use crate::adaptor::{Boot, Event, Session};
use crate::engine::Link;
use crate::error::Outcome;
use crate::model::{Binding, Delivery, Obligation, Observation, Post, State};
use crate::store::Store;
use prompt::{Context, brief, nudge, primer, reminder};
use radicula_lock::Wait;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};
use step::{fresh, promote, provision, snapshot};

pub struct Config {
    pub home: PathBuf,
    pub formation: String,
    pub cwd: PathBuf,
    pub template: String,
    pub exe: PathBuf,
    pub idle: u64,
}

struct Worker {
    seat: String,
    binding: u64,
    session: Session,
    current: Option<u64>,
    reminded: BTreeSet<u64>,
    steered: u64,
}

struct Runner {
    cfg: Config,
    workers: BTreeMap<String, Worker>,
    halted: BTreeSet<u64>,
}

pub fn serve(cfg: Config) -> Outcome<bool> {
    let gate = Store::exclusive(&cfg.home, &format!("serve-{}.lock", cfg.formation))?;
    let Ok(held) = gate.acquire(Wait::immediate()) else {
        return Ok(false);
    };
    let mut runner = Runner {
        cfg,
        workers: BTreeMap::new(),
        halted: BTreeSet::new(),
    };
    let res = runner.drive();
    for w in runner.workers.values_mut() {
        w.session.shutdown();
    }
    drop(held);
    res.map(|()| true)
}

impl Runner {
    fn drive(&mut self) -> Outcome<()> {
        let mut quiet = Instant::now();
        let limit = Duration::from_secs(self.cfg.idle);
        loop {
            self.poll()?;
            let done = self.step()?;
            let busy = self.workers.values().any(|w| w.session.busy());
            if done && !busy {
                return Ok(());
            }
            if busy {
                quiet = Instant::now();
            } else if quiet.elapsed() >= limit {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(80));
        }
    }

    fn poll(&mut self) -> Outcome<()> {
        let keys: Vec<String> = self.workers.keys().cloned().collect();
        for seat in keys {
            if let Some(ev) = self.workers.get_mut(&seat).and_then(|w| w.session.poll()) {
                self.settle(&seat, ev)?;
            }
        }
        Ok(())
    }

    fn settle(&mut self, seat: &str, event: Event) -> Outcome<()> {
        let Some((binding, current)) = self.workers.get(seat).map(|w| (w.binding, w.current))
        else {
            return Ok(());
        };
        match event {
            Event::Completed => self.finish(seat, binding, current),
            Event::Unknown(detail) => {
                if let Some(oid) = current {
                    self.halted.insert(oid);
                }
                self.workers.remove(seat);
                let item = self.note(seat, binding, current, (Delivery::Unknown, detail));
                Store::mutate(&self.cfg.home, |s| {
                    let _ = s.stale(&self.cfg.formation, seat, binding);
                    s.observe(item)
                })?;
                Ok(())
            }
            Event::Limited(d) => self.halt(seat, (Delivery::Limited, d)),
            Event::Auth(d) => self.halt(seat, (Delivery::Auth, d)),
            Event::Failed(d) => self.halt(seat, (Delivery::Failed, d)),
            Event::Closed => {
                self.workers.remove(seat);
                Ok(())
            }
        }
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
            w.session.send(&reminder(&ctx, ob))?;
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
        let Some((binding, current)) = self
            .workers
            .get_mut(seat)
            .map(|w| (w.binding, w.current.take()))
        else {
            return Ok(());
        };
        if let Some(oid) = current {
            self.halted.insert(oid);
        }
        let item = self.note(seat, binding, current, pair);
        Store::mutate(&self.cfg.home, |s| s.observe(item))?;
        Ok(())
    }

    fn step(&mut self) -> Outcome<bool> {
        let snap = Store::mutate(&self.cfg.home, |s| {
            promote(s, &self.cfg.formation)?;
            provision(s, &self.cfg.formation, &self.cfg.template)?;
            snapshot(s, &self.cfg.formation)
        })?;
        if snap.closed {
            return Ok(true);
        }
        for ob in &snap.pending {
            if !self.halted.contains(&ob.id)
                && let Some(b) = snap.bindings.get(&ob.seat)
            {
                self.dispatch(b, ob, snap.latest)?;
            }
        }
        let seats: Vec<String> = self.workers.keys().cloned().collect();
        for seat in seats {
            for post in &snap.posts {
                self.push(&seat, post)?;
            }
        }
        let blocked =
            !snap.pending.is_empty() && snap.pending.iter().all(|o| self.halted.contains(&o.id));
        Ok(blocked || (snap.total > 0 && snap.pending.is_empty()))
    }

    fn dispatch(&mut self, b: &Binding, ob: &Obligation, latest: u64) -> Outcome<()> {
        let seat = ob.seat.as_str();
        if !self.workers.contains_key(seat) {
            self.connect(b, seat, latest)?;
        }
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
        let delivery = w.session.send(&brief(&ctx, ob))?;
        w.current = Some(ob.id);
        w.steered = latest;
        let item = self.note(seat, b.id, Some(ob.id), (delivery, "dispatched".to_owned()));
        Store::mutate(&self.cfg.home, |s| s.observe(item))?;
        Ok(())
    }

    fn connect(&mut self, b: &Binding, seat: &str, latest: u64) -> Outcome<()> {
        let session = Session::connect(Boot {
            vendor: b.snapshot.vendor,
            model: b.snapshot.model.clone(),
            cwd: self.cfg.cwd.clone(),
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
        Store::mutate(&self.cfg.home, |s| s.link(info))?;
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

    fn push(&mut self, seat: &str, post: &Post) -> Outcome<()> {
        let target = self
            .workers
            .get(seat)
            .filter(|w| w.session.busy() && fresh(post, &w.seat, w.steered))
            .map(|w| (w.binding, w.current));
        if let Some((bid, cur)) = target
            && let Some(w) = self.workers.get_mut(seat)
        {
            let delivery = w.session.send(&nudge(post))?;
            w.steered = post.sequence;
            let item = self.note(seat, bid, cur, (delivery, "busy_append".to_owned()));
            Store::mutate(&self.cfg.home, |s| s.observe(item))?;
        }
        Ok(())
    }

    fn note(
        &self,
        seat: &str,
        binding: u64,
        obligation: Option<u64>,
        pair: (Delivery, String),
    ) -> Observation {
        Observation {
            id: 0,
            formation: self.cfg.formation.clone(),
            seat: seat.to_owned(),
            binding,
            obligation,
            delivery: pair.0,
            detail: pair.1,
        }
    }
}
