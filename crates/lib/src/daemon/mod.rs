mod notify;
pub mod prompt;
mod step;
mod work;

use crate::adaptor::Session;
use crate::error::{Fault, Outcome};
use crate::model::{Delivery, Obligation, Observation, Vendor};
use crate::store::Store;
use radicula_lock::Wait;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};
use step::{Frame, failure, promote, provision, snapshot};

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
    halted: BTreeSet<(u64, u64)>,
    staled: BTreeSet<u64>,
    failedposts: BTreeSet<(Vendor, String, u64)>,
    faileddigests: BTreeSet<(Vendor, String, String)>,
}

pub fn serve(cfg: Config) -> Outcome<bool> {
    let gate = Store::exclusive(&cfg.home, &format!("serve-{}.lock", cfg.formation))?;
    let Ok(mut held) = gate.acquire(Wait::immediate()) else {
        return Ok(false);
    };
    let mut runner = Runner {
        cfg,
        workers: BTreeMap::new(),
        halted: BTreeSet::new(),
        staled: BTreeSet::new(),
        failedposts: BTreeSet::new(),
        faileddigests: BTreeSet::new(),
    };
    loop {
        let res = runner.drive();
        drop(held);
        if res.is_err() || !runner.pending() {
            shutdown(&mut runner.workers);
            return res.map(|()| true);
        }
        let Ok(next) = gate.acquire(Wait::immediate()) else {
            shutdown(&mut runner.workers);
            return Ok(true);
        };
        held = next;
    }
}

fn shutdown(workers: &mut BTreeMap<String, Worker>) {
    for w in workers.values_mut() {
        w.session.shutdown();
    }
}

impl Runner {
    fn drive(&mut self) -> Outcome<()> {
        let mut quiet = Instant::now();
        let limit = Duration::from_secs(self.cfg.idle);
        loop {
            self.poll()?;
            let done = self.step()?;
            if self.notify() {
                quiet = Instant::now();
                continue;
            }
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

    fn pending(&self) -> bool {
        Store::query(&self.cfg.home, |s| {
            let snap = snapshot(s, &self.cfg.formation)?;
            if snap.closed {
                return Ok(false);
            }
            let active = !snap.pending.is_empty() && !self.blocked(&snap);
            if active {
                return Ok(true);
            }
            self.unnotified(s)
        })
        .unwrap_or(false)
    }

    fn poll(&mut self) -> Outcome<()> {
        let keys: Vec<String> = self.workers.keys().cloned().collect();
        for seat in keys {
            while let Some(ev) = self.workers.get_mut(&seat).and_then(|w| w.session.poll()) {
                self.settle(&seat, ev)?;
            }
        }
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
            if let Some(b) = snap.bindings.get(&ob.seat)
                && !self.halted.contains(&(ob.id, b.id))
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
        Ok(self.blocked(&snap) || (snap.total > 0 && snap.pending.is_empty()))
    }

    fn blocked(&self, snap: &Frame) -> bool {
        !snap.pending.is_empty() && snap.pending.iter().all(|o| self.frozen(snap, o))
    }

    fn frozen(&self, snap: &Frame, ob: &Obligation) -> bool {
        let Some(Some(cur)) = snap.currents.get(&ob.seat) else {
            return false;
        };
        !snap.bindings.contains_key(&ob.seat) || self.halted.contains(&(ob.id, *cur))
    }

    fn abort(&mut self, seat: &str, binding: u64, info: (Option<u64>, Fault)) -> Outcome<()> {
        let (obligation, err) = info;
        self.freeze(seat, binding, (obligation, failure(&err)))
    }

    fn freeze(
        &mut self,
        seat: &str,
        binding: u64,
        info: (Option<u64>, (Delivery, String)),
    ) -> Outcome<()> {
        let (obligation, pair) = info;
        if let Some(mut w) = self.workers.remove(seat) {
            w.session.shutdown();
        }
        if let Some(oid) = obligation {
            self.halted.insert((oid, binding));
        }
        self.staled.insert(binding);
        let item = self.note(seat, binding, obligation, pair);
        Store::mutate(&self.cfg.home, |s| {
            let _ = s.stale(&self.cfg.formation, seat, binding);
            s.observe(item)
        })?;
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
