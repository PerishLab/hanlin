use crate::command::Command;
use crate::parse::{caller, codex, level, origin, render};
use crate::process::{
    Boot, binary, resolve, spawnserve, stderrlog, validcwd, validserve, validtpl,
};
use hanlin::adaptor::caller::rootguard;
use hanlin::board::Task;
use hanlin::daemon::{Config, preflight, serve};
use hanlin::engine::Profile;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{Duty, Origin, Status, Tier, View};
use hanlin::store::Store;
use hanlin::view::{Waiter, block};
use std::path::{Path, PathBuf};

pub struct Request {
    pub formation: String,
    pub goal: String,
    pub cwd: PathBuf,
    pub template: String,
    pub tier: Option<Tier>,
    pub summary: String,
    pub seat: String,
    pub verify: bool,
    pub distinct: bool,
    pub idle: u64,
    pub caller: String,
    pub origin: Vec<String>,
    pub skip: bool,
}

struct Host<'a> {
    home: &'a Path,
}

pub fn control(home: &Path, cmd: Command, pretty: bool) -> Outcome<String> {
    let host = Host { home };
    match cmd {
        Command::Wait {
            formation,
            since,
            timeout,
            settled,
        } => render(
            &block(&Waiter {
                home,
                formation: &formation,
                since,
                timeout,
                settled,
            })?,
            pretty,
        ),
        Command::Serve {
            formation,
            cwd,
            template,
            tier,
            idle,
        } => render(
            &host.launch(
                Boot {
                    formation,
                    cwd,
                    template,
                    tier: tier.map_or(Tier::Standard, level),
                    idle,
                },
                tier.map(level),
            )?,
            pretty,
        ),
        Command::Commission {
            formation,
            goal,
            cwd,
            template,
            tier,
            summary,
            seat,
            verify,
            distinct,
            idle,
            caller,
            origin,
            skip,
        } => render(
            &host.commission(Request {
                formation,
                goal,
                cwd,
                template,
                tier: tier.map(level),
                summary,
                seat,
                verify,
                distinct,
                idle,
                caller,
                origin,
                skip,
            })?,
            pretty,
        ),
        _ => unreachable!(),
    }
}

impl Host<'_> {
    fn launch(&self, spec: Boot, explicit: Option<Tier>) -> Outcome<bool> {
        let cwd = resolve(&spec.cwd)?;
        validcwd(&cwd)?;
        Store::query(self.home, |s| {
            validserve(s, &spec.formation, &spec.template, explicit)
        })?;
        let exe = binary()?;
        serve(Config {
            home: self.home.to_path_buf(),
            formation: spec.formation,
            cwd,
            template: spec.template,
            tier: spec.tier,
            exe,
            idle: spec.idle,
        })
    }

    fn commission(&self, req: Request) -> Outcome<View> {
        rootguard()?;
        if req.distinct && !req.verify {
            return Err(Fault::new(Class::Input, "--distinct requires --verify"));
        }
        if req.seat == "verifier" {
            return Err(Fault::new(
                Class::Policy,
                "seat verifier is reserved for verification",
            ));
        }
        let bound = caller(&req.caller)?;
        let replace = req.caller != "auto";
        let source = if req.skip {
            None
        } else {
            origin(&req.origin)?.or_else(codex)
        };
        let cwd = resolve(&req.cwd)?;
        let exe = binary()?;
        let mut errlog = None;
        let mut tier = Tier::Standard;
        let mut view = Store::mutate(self.home, |s| {
            tier = self.prepare(s, &req, &cwd, source.as_ref())?;
            self.setup(s, &req, &cwd, source)?;
            s.attach(&req.formation, bound.caller.clone(), replace)?;
            s.assign(Task {
                formation: req.formation.clone(),
                seat: req.seat.clone(),
                duty: Duty::Implement,
                summary: req.summary.clone(),
                post: None,
                artifact: None,
                against: None,
            })?;
            preflight(
                s,
                &Profile {
                    formation: &req.formation,
                    seat: &req.seat,
                    template: &req.template,
                    tier: Some(tier),
                    cwd: &cwd,
                },
            )?;
            errlog = Some(stderrlog(self.home, &req.formation)?);
            s.inspect(&req.formation)
        })?;
        if view.caller.is_none() {
            view.unavailable = bound.unavailable;
        }
        let boot = Boot {
            formation: req.formation,
            cwd,
            template: req.template,
            tier,
            idle: req.idle,
        };
        spawnserve(self.home, &boot, &exe, errlog.expect("log"))?;
        Ok(view)
    }

    fn prepare(
        &self,
        store: &mut Store,
        req: &Request,
        cwd: &Path,
        origin: Option<&Origin>,
    ) -> Outcome<Tier> {
        let tier = resolvetier(store, req);
        if let Some(form) = store.ledger().formations.get(&req.formation) {
            let blocked = form
                .seats
                .get(&req.seat)
                .is_some_and(|slot| slot.role == "verifier");
            if blocked {
                return Err(Fault::new(
                    Class::Policy,
                    "cannot assign author obligation to verifier seat",
                ));
            }
            if form.status == Status::Closed {
                return Err(Fault::new(
                    Class::Policy,
                    format!("formation is closed: {}", req.formation),
                ));
            }
            if let Some(origin) = origin
                && match &form.origin {
                    Some(current) => current != origin,
                    None => !req.origin.is_empty(),
                }
            {
                return Err(Fault::new(
                    Class::Conflict,
                    format!(
                        "origin does not match existing formation: {}",
                        req.formation
                    ),
                ));
            }
            if form.seats.contains_key(&req.seat) {
                store.configure(Profile {
                    formation: &req.formation,
                    seat: &req.seat,
                    template: &req.template,
                    tier: req.tier,
                    cwd,
                })?;
            }
        }
        validcwd(cwd)?;
        validtpl(store, &req.template, tier)?;
        Ok(tier)
    }

    fn setup(
        &self,
        store: &mut Store,
        req: &Request,
        cwd: &Path,
        origin: Option<Origin>,
    ) -> Outcome<()> {
        let prof = Profile {
            formation: &req.formation,
            seat: &req.seat,
            template: &req.template,
            tier: req.tier,
            cwd,
        };
        if !store.ledger().formations.contains_key(&req.formation) {
            let mut seats = vec![(req.seat.clone(), "author".to_owned())];
            if req.verify {
                seats.push(("verifier".to_owned(), "verifier".to_owned()));
            }
            store.establish(&req.formation, &req.goal, seats, origin)?;
            store.setdistinct(&req.formation, req.distinct)?;
            return store.configure(prof);
        }
        store.ensure(&req.formation, &req.seat, "author")?;
        store.configure(prof)?;
        if req.verify {
            store.ensure(&req.formation, "verifier", "verifier")?;
        }
        store.setdistinct(&req.formation, req.distinct)
    }
}

fn resolvetier(store: &Store, req: &Request) -> Tier {
    if let Some(t) = req.tier {
        return t;
    }
    let Some(slot) = store
        .ledger()
        .formations
        .get(&req.formation)
        .and_then(|f| f.seats.get(&req.seat))
    else {
        return Tier::Standard;
    };
    slot.tier
        .or_else(|| {
            slot.current
                .and_then(|id| slot.history.iter().find(|b| b.id == id))
                .map(|b| b.snapshot.tier)
        })
        .unwrap_or(Tier::Standard)
}
