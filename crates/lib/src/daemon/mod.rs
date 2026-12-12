mod finish;
mod git;
mod mention;
mod notify;
mod observer;
pub mod prompt;
mod provision;
mod reroute;
mod step;
mod work;

use crate::adaptor::{Evidence, Session};
use crate::error::Outcome;
use crate::model::{
    Activity, Binding, Delivery, Duty, OBSERVER, Obligation, Observation, Tier, Vendor, epoch,
};
use crate::store::Store;
pub use provision::{preflight, provision};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use step::{Frame, snapshot};
pub use step::{fresh, lift, promote};

pub struct Config {
    pub home: PathBuf,
    pub formation: String,
    pub cwd: PathBuf,
    pub template: String,
    pub tier: Tier,
    pub exe: PathBuf,
    pub idle: u64,
}

struct Worker {
    seat: String,
    binding: u64,
    session: Session,
    cwd: PathBuf,
    outstanding: BTreeMap<u64, u64>,
    baseline: BTreeMap<u64, Option<git::Snapshot>>,
    reminded: BTreeSet<u64>,
    steered: BTreeSet<u64>,
    watermark: u64,
    clock: Option<Instant>,
    scout: bool,
}

struct Runner {
    cfg: Config,
    workers: BTreeMap<String, Worker>,
    halted: BTreeSet<(u64, u64)>,
    staled: BTreeSet<u64>,
    failures: Failures,
    began: u64,
    observing: Option<Instant>,
}

#[derive(Default)]
struct Failures {
    mentions: BTreeSet<(Vendor, String, u64)>,
    settlements: BTreeSet<(Vendor, String, String)>,
}

enum Stop {
    Closed,
    Settled,
    Idle,
    Missing,
}

pub fn serve(cfg: Config) -> Outcome<bool> {
    let Some((mut gate, mut held)) = Store::seize(&cfg.home, &cfg.formation)? else {
        return Ok(false);
    };
    let mut runner = Runner {
        cfg,
        workers: BTreeMap::new(),
        halted: BTreeSet::new(),
        staled: BTreeSet::new(),
        failures: Failures::default(),
        began: epoch(SystemTime::now()).unwrap_or(0),
        observing: None,
    };
    loop {
        let res = runner.drive();
        runner.shutdown();
        drop((gate, held));
        if matches!(res, Ok(Stop::Settled)) && runner.pending() {
            let Some(pair) = Store::seize(&runner.cfg.home, &runner.cfg.formation)? else {
                return Ok(true);
            };
            (gate, held) = pair;
            continue;
        }
        return cease(&runner.cfg.home, &runner.cfg.formation, res);
    }
}

fn cease(home: &Path, form: &str, stop: Outcome<Stop>) -> Outcome<bool> {
    if !matches!(stop, Ok(Stop::Missing)) {
        Store::reclaim(home, form);
    }
    stop.map(|_| true)
}

impl Runner {
    fn drive(&mut self) -> Outcome<Stop> {
        let mut quiet = Instant::now();
        let limit = Duration::from_secs(self.cfg.idle);
        let mut fault = None;
        loop {
            if !self.cfg.home.exists() {
                return Ok(Stop::Missing);
            }
            if self.closed()? {
                return Ok(Stop::Closed);
            }
            let polled = self.poll()?;
            let (done, held) = if fault.is_some() {
                (true, false)
            } else {
                match self.step() {
                    Ok(state) => state,
                    Err(err) => {
                        fault = Some(err);
                        (true, false)
                    }
                }
            };
            let attempted = self.observe()?;
            let notified = self.notify();
            if self.closed()? {
                return Ok(Stop::Closed);
            }
            let busy = self.observing.is_some() || self.workers.values().any(|w| w.session.busy());
            let inactive = !busy && !held;
            let idle = inactive && !polled && quiet.elapsed() >= limit;
            let settled = done && inactive;
            let leaving = fault.is_some() || settled || idle;
            let deferred = !attempted && self.observing.is_none() && leaving;
            if deferred && self.deferred()? {
                thread::sleep(Duration::from_millis(80));
                continue;
            }
            if self.observing.is_none()
                && let Some(err) = fault.take()
            {
                return Err(err);
            }
            if notified {
                quiet = Instant::now();
                continue;
            }
            if settled {
                return Ok(Stop::Settled);
            }
            if busy || polled || held {
                quiet = Instant::now();
            } else if idle {
                if self.cfg.idle > 0 {
                    return Ok(Stop::Idle);
                }
                if !self.pending() {
                    return Ok(Stop::Settled);
                }
            }
            thread::sleep(Duration::from_millis(80));
        }
    }

    fn shutdown(&mut self) {
        self.observing = None;
        for w in std::mem::take(&mut self.workers).values_mut() {
            w.session.shutdown();
        }
    }

    fn sweep(&mut self, snap: &Frame) {
        self.workers.retain(|seat, worker| {
            let current = snap.bindings.get(seat).map(|binding| binding.id);
            if current == Some(worker.binding) {
                return true;
            }
            worker.session.shutdown();
            if seat == OBSERVER {
                self.observing = None;
            }
            false
        });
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

    fn poll(&mut self) -> Outcome<bool> {
        let mut seen = false;
        let keys: Vec<String> = self.workers.keys().cloned().collect();
        for seat in keys {
            while let Some(ev) = self.workers.get_mut(&seat).and_then(|w| w.session.poll()) {
                if self.closed()? {
                    return Ok(seen);
                }
                seen = true;
                self.settle(&seat, ev)?;
            }
        }
        Ok(seen)
    }

    fn step(&mut self) -> Outcome<(bool, bool)> {
        let (fault, snap) = Store::mutate(&self.cfg.home, |s| {
            let fault = provision(s, &self.cfg)?;
            s.overdue(&self.cfg.formation, SystemTime::now())?;
            Ok((fault, snapshot(s, &self.cfg.formation)?))
        })?;
        if let Some(err) = fault
            && !snap.held
        {
            self.notify();
            return Err(err);
        }
        let snap = if self.recover(&snap)? {
            Store::query(&self.cfg.home, |s| snapshot(s, &self.cfg.formation))?
        } else {
            snap
        };
        if snap.closed {
            self.shutdown();
            return Ok((true, false));
        }
        self.sweep(&snap);
        for ob in &snap.pending {
            self.dispatch(&snap, ob)?;
        }
        let seats: Vec<String> = self.workers.keys().cloned().collect();
        for seat in seats.into_iter().filter(|seat| seat != OBSERVER) {
            for post in &snap.posts {
                self.push(&seat, post, &snap)?;
            }
        }
        let stalled = !self.staled.is_empty()
            && snap.pending.is_empty()
            && self.workers.keys().all(|seat| seat == OBSERVER);
        let failed = !self.failures.settlements.is_empty() || !self.failures.mentions.is_empty();
        Ok((self.blocked(&snap) || stalled || failed, snap.held))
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

    fn authorize(&self, ob: &Obligation, b: &Binding) -> Outcome<()> {
        Store::query(&self.cfg.home, |s| {
            s.opened(&self.cfg.formation)?;
            s.membership(&b.snapshot)?;
            if b.survey {
                s.investigation(ob, b.id)?;
            }
            if ob.duty == Duty::Verify {
                s.independence(&self.cfg.formation, ob.id, (b.id, &b.worker))?;
            }
            Ok(())
        })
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
            usage: None,
            elapsed: None,
            at: None,
        }
    }

    fn recover(&mut self, snap: &Frame) -> Outcome<bool> {
        let mut tripped = false;
        for (seat, b) in snap
            .bindings
            .iter()
            .filter(|(seat, b)| seat.as_str() != OBSERVER && (b.depth == 1 || b.survey))
        {
            let live = self.workers.get(seat).is_some_and(|w| w.binding == b.id);
            if !live && (b.activity == Activity::Running || crate::view::outstanding(b)) {
                let ob = b
                    .outstanding
                    .iter()
                    .copied()
                    .find(|id| snap.pending.iter().any(|p| p.id == *id))
                    .or_else(|| b.outstanding.iter().next().copied());
                let ev = Evidence {
                    vendor: Some(b.snapshot.vendor),
                    session: b.session.clone(),
                    ..Evidence::default()
                };
                let info = (
                    ob,
                    (
                        Delivery::Unknown,
                        ev.attach("daemon restarted while turn in flight".to_owned()),
                    ),
                );
                self.freeze(seat, b.id, info, false)?;
                tripped = true;
            }
        }
        Ok(tripped)
    }
}
