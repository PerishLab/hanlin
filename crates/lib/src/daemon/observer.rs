mod evidence;
mod state;

use crate::adaptor::{Boot, Event, Session};
use crate::engine::Link;
use crate::error::{Class, Fault, Outcome};
use crate::model::{Binding, Delivery, Formation, OBSERVER, SCOPE, Status, Verdict, epoch};
use crate::store::Store;
use radicula_lock::{Wait, file::Permit};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const LIMIT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(50);
const RETRY: Duration = Duration::from_millis(500);
const CLEANUP: Duration = Duration::from_millis(150);

pub fn close(home: &Path, id: &str, exe: &Path) -> Outcome<Formation> {
    let at = now();
    let started = Instant::now();
    let deadline = at.saturating_add(LIMIT.as_millis() as u64);
    let form = Store::mutate(home, |s| s.commence(id, deadline))?;
    let review = match form.observer.review {
        Some(review) if form.status == Status::Open && review.outcome.pending() => review,
        _ if form.status == Status::Open => {
            return Store::mutate(home, |s| s.finalize(id, false));
        }
        _ => return Ok(form),
    };
    let deadline = review.deadline.unwrap_or(0);
    let task = Reviewer {
        home: home.to_owned(),
        formation: id.to_owned(),
        exe: exe.to_owned(),
        deadline: started + remaining(deadline, at),
    };
    let gate = Store::exclusive(home, &format!("close-review-{}.lock", review.id))?;
    let mut driver = None;
    let result = loop {
        let store = Store::read(home)?;
        let form = store.formation(id)?;
        if form.status == Status::Closed {
            break Ok(form.clone());
        }
        let pending = form
            .observer
            .review
            .as_ref()
            .is_some_and(|r| r.outcome.pending());
        let budget = task
            .deadline
            .saturating_duration_since(Instant::now())
            .min(remaining(deadline, now()));
        if !pending || budget.is_zero() {
            break Store::mutate(home, |s| s.finalize(id, budget.is_zero()));
        }
        if store
            .ledger()
            .obligations
            .values()
            .any(|ob| crate::engine::observer::business(form, ob) && crate::engine::blocks(ob))
        {
            Store::mutate(home, |s| s.closable(id))?;
        }
        if driver.is_none()
            && let Ok(permit) = gate.acquire(Wait::immediate())
        {
            driver = Some(task.clone().start(permit)?);
        }
        thread::sleep(POLL.min(budget));
    };
    if let Some(worker) = driver {
        let until = Instant::now() + CLEANUP;
        while !worker.is_finished() && Instant::now() < until {
            thread::sleep(POLL.min(until.saturating_duration_since(Instant::now())));
        }
    }
    result
}

pub(super) fn now() -> u64 {
    epoch(SystemTime::now()).unwrap_or(0)
}

fn remaining(deadline: u64, at: u64) -> Duration {
    Duration::from_millis(deadline.saturating_sub(at)).min(LIMIT)
}

#[derive(Clone)]
struct Reviewer {
    home: PathBuf,
    formation: String,
    exe: PathBuf,
    deadline: Instant,
}

impl Reviewer {
    fn start(self, permit: Permit) -> Outcome<thread::JoinHandle<()>> {
        thread::Builder::new()
            .name("hanlin-close-review".into())
            .spawn(move || {
                if let Err(err) = self.run() {
                    eprintln!("close review: {err}");
                }
                drop(permit);
            })
            .map_err(|err| {
                Fault::new(
                    crate::error::Class::State,
                    format!("start close review: {err}"),
                )
            })
    }

    fn run(&self) -> Outcome<()> {
        let id = &self.formation;
        let cwd = self.home.join("observer");
        let recovered = Store::mutate(&self.home, |s| {
            let form = s.formation(id)?;
            if form.status == Status::Closed
                || Instant::now() >= self.deadline
                || state::live(form).is_err()
            {
                return Ok(false);
            }
            let review = s.reviewing(id)?;
            if review.outcome == Verdict::Sending {
                let binding = review.binding;
                let detail = "close executor exited after dispatch claim; result unconfirmed";
                review.outcome = Verdict::Unknown;
                review.detail = Some(detail.into());
                if let Some(binding) = binding {
                    s.reviewed(id, binding, (Delivery::Unknown, detail.into(), None))?;
                }
                return Ok(false);
            }
            Ok(review.outcome == Verdict::Preparing)
        })?;
        if !recovered {
            return Ok(());
        }
        while Instant::now() < self.deadline {
            match self.recruit(&cwd) {
                Ok(binding) => {
                    if !self.attempt(&binding, &cwd)? {
                        return Ok(());
                    }
                }
                Err((err, unavailable)) => {
                    if !self.fail(None, err.to_string(), unavailable)? {
                        return Ok(());
                    }
                }
            }
            thread::sleep(RETRY.min(self.deadline.saturating_duration_since(Instant::now())));
        }
        Ok(())
    }

    fn recruit(&self, cwd: &Path) -> Result<Binding, (Fault, bool)> {
        fs::create_dir_all(cwd).map_err(|err| {
            let fault = Fault::new(Class::State, format!("prepare observer directory: {err}"));
            (fault, false)
        })?;
        let mut unavailable = false;
        Store::mutate(&self.home, |store| {
            store.closable(&self.formation)?;
            store.recruit(&self.formation, cwd).inspect_err(|err| {
                unavailable = matches!(err.class, Class::Missing | Class::Policy);
            })
        })
        .map_err(|err| (err, unavailable))
    }

    fn attempt(&self, binding: &Binding, cwd: &Path) -> Outcome<bool> {
        let id = binding.id;
        let mut env = binding.snapshot.env.clone();
        env.insert(SCOPE.into(), id.to_string());
        let boot = Boot {
            vendor: binding.snapshot.vendor,
            model: binding.snapshot.model.clone(),
            effort: binding.snapshot.effort.clone(),
            cwd: cwd.to_owned(),
            primer: String::new(),
            resume: None,
            policy: binding.snapshot.policy,
            env,
        };
        let cutoff = self.deadline - CLEANUP;
        if Instant::now() >= cutoff {
            return Ok(false);
        }
        let mut session = match Session::bounded(boot, cutoff) {
            Ok(session) => session,
            Err(err) if err.class == crate::error::Class::Timeout => return Ok(false),
            Err(err) => return self.fail(Some(id), err.to_string(), false),
        };
        let result = self.turn(&mut session, id);
        session.shutdown();
        result
    }

    fn turn(&self, session: &mut Session, id: u64) -> Outcome<bool> {
        let (sid, confirmed) = session.identity();
        Store::mutate(&self.home, |s| {
            s.link(Link {
                formation: self.formation.clone(),
                seat: OBSERVER.into(),
                binding: id,
                session: sid.to_owned(),
                confirmed: confirmed.map(str::to_owned),
            })?;
            Ok(())
        })?;
        let task = self.clone();
        let before = move || {
            if Instant::now() >= task.deadline {
                return false;
            }
            match Store::mutate(&task.home, |s| s.dispatch(&task.formation, id)) {
                Ok(allowed) => allowed && Instant::now() < task.deadline - CLEANUP,
                Err(err) => {
                    eprintln!("close review dispatch: {err}");
                    false
                }
            }
        };
        match session.dispatch(&self.prompt(id), Box::new(before)) {
            Err(err) => return self.conclude(id, Event::Unknown(err.to_string()), session),
            Ok(false) => return Ok(false),
            Ok(true) => {}
        }
        while Instant::now() < self.deadline {
            if let Some(event) = session.poll() {
                match event {
                    Event::Accepted(detail) => self.progress(id, Delivery::Accepted, detail)?,
                    Event::Started(detail) => self.progress(id, Delivery::Started, detail)?,
                    event => return self.conclude(id, event, session),
                }
            } else {
                thread::sleep(POLL.min(self.deadline.saturating_duration_since(Instant::now())));
            }
        }
        Ok(false)
    }

    fn fail(&self, id: Option<u64>, mut detail: String, unavailable: bool) -> Outcome<bool> {
        Store::mutate(&self.home, |s| {
            let form = s.formation(&self.formation)?;
            let Ok(review) = state::live(form) else {
                return Ok(false);
            };
            if review.outcome != Verdict::Preparing {
                return Ok(false);
            }
            let terminal = if unavailable && let Some(template) = &form.observer.template {
                detail = format!(
                    "observer template {} tier {}: {detail}",
                    template.name,
                    form.observer.tier.tag()
                );
                true
            } else {
                false
            };
            if let Some(binding) = id {
                s.reviewed(
                    &self.formation,
                    binding,
                    (Delivery::Failed, detail.clone(), None),
                )?;
                s.stale(&self.formation, OBSERVER, binding)?;
            }
            let review = s.reviewing(&self.formation)?;
            review.failure = Some(detail.clone());
            review.detail = Some(detail);
            if terminal {
                review.outcome = Verdict::Failed;
            }
            Ok(!terminal)
        })
    }

    fn progress(&self, binding: u64, delivery: Delivery, detail: String) -> Outcome<()> {
        Store::mutate(&self.home, |s| {
            let form = s.formation(&self.formation)?;
            if form.status == Status::Open
                && state::live(form).is_ok_and(|review| review.binding == Some(binding))
            {
                let item = s.reviewed(&self.formation, binding, (delivery, detail, None))?;
                if delivery == Delivery::Started
                    && let Some(receipt) = &mut s.reviewing(&self.formation)?.receipt
                {
                    receipt.start = receipt.start.or(item.at);
                }
            }
            Ok(())
        })
    }
}
