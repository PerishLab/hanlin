mod finish;
mod git;
mod notify;
pub mod prompt;
mod provision;
mod step;
mod work;

use crate::adaptor::{Evidence, Session};
use crate::error::{Fault, Outcome};
use crate::model::{Activity, Binding, Delivery, Duty, Obligation, Observation, Tier, Vendor};
use crate::store::Store;
pub use provision::{preflight, provision};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use step::{Frame, failure, snapshot};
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
    outstanding: BTreeMap<u64, u64>,
    reminded: BTreeSet<u64>,
    steered: BTreeSet<u64>,
    watermark: u64,
    clock: Option<Instant>,
}

struct Runner {
    cfg: Config,
    workers: BTreeMap<String, Worker>,
    halted: BTreeSet<(u64, u64)>,
    staled: BTreeSet<u64>,
    failures: Failures,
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
        loop {
            if !self.cfg.home.exists() {
                return Ok(Stop::Missing);
            }
            if self.closed()? {
                return Ok(Stop::Closed);
            }
            let polled = self.poll()?;
            let state = self.step();
            let notified = state.is_ok() && self.notify();
            if self.closed()? {
                return Ok(Stop::Closed);
            }
            let (done, held) = state?;
            if notified {
                quiet = Instant::now();
                continue;
            }
            let busy = self.workers.values().any(|w| w.session.busy());
            if done && !busy && !held {
                return Ok(Stop::Settled);
            }
            if busy || polled || held {
                quiet = Instant::now();
            } else if quiet.elapsed() >= limit {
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
        for w in std::mem::take(&mut self.workers).values_mut() {
            w.session.shutdown();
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
        for ob in &snap.pending {
            self.dispatch(&snap, ob)?;
        }
        let seats: Vec<String> = self.workers.keys().cloned().collect();
        for seat in seats {
            for post in &snap.posts {
                self.push(&seat, post, &snap.pending)?;
            }
        }
        let stalled = !self.staled.is_empty() && snap.pending.is_empty() && self.workers.is_empty();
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
            if ob.duty == Duty::Verify {
                s.independence(&self.cfg.formation, ob.id, (b.id, &b.worker))?;
            }
            Ok(())
        })
    }

    fn refuse(&mut self, ob: &Obligation, binding: u64, err: Fault) -> Outcome<()> {
        self.freeze(
            &ob.seat,
            binding,
            (Some(ob.id), (Delivery::Failed, err.to_string())),
        )?;
        self.notify();
        Err(err)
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
        let (obligation, (delivery, mut detail)) = info;
        if let Some(w) = self.workers.get_mut(seat) {
            detail = w.session.evidence().attach(detail);
        }
        let mut item = self.note(seat, binding, obligation, (delivery, detail));
        if !self.update(|s, form| {
            let _ = s.stale(form, seat, binding);
            item.obligation = s.unsettled(item.obligation);
            s.observe(item)?;
            Ok(())
        })? {
            return Ok(());
        }
        if let Some(mut w) = self.workers.remove(seat) {
            w.session.shutdown();
        }
        if let Some(oid) = obligation {
            self.halted.insert((oid, binding));
        }
        self.staled.insert(binding);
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
            usage: None,
            elapsed: None,
            at: None,
        }
    }

    fn recover(&mut self, snap: &Frame) -> Outcome<bool> {
        let mut tripped = false;
        for (seat, b) in &snap.bindings {
            let live = self.workers.get(seat).is_some_and(|w| w.binding == b.id);
            if !live && (!b.outstanding.is_empty() || b.activity == Activity::Running) {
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
                self.freeze(seat, b.id, info)?;
                tripped = true;
            }
        }
        Ok(tripped)
    }
}
