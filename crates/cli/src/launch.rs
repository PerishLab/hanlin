use crate::command::Command;
use crate::parse::{caller, render};
use crate::process::{
    Boot, binary, resolve, spawnserve, stderrlog, validcwd, validdistinct, validtpl,
};
use hanlin::board::Task;
use hanlin::daemon::{Config, serve};
use hanlin::engine::Profile;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{Duty, Status, View};
use hanlin::store::Store;
use hanlin::view::{Waiter, block};
use std::path::{Path, PathBuf};

pub struct Request {
    pub formation: String,
    pub goal: String,
    pub cwd: PathBuf,
    pub template: String,
    pub summary: String,
    pub seat: String,
    pub verify: bool,
    pub distinct: bool,
    pub idle: u64,
    pub caller: String,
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
            idle,
        } => render(
            &host.launch(Boot {
                formation,
                cwd,
                template,
                idle,
            })?,
            pretty,
        ),
        Command::Commission {
            formation,
            goal,
            cwd,
            template,
            summary,
            seat,
            verify,
            distinct,
            idle,
            caller,
        } => render(
            &host.commission(Request {
                formation,
                goal,
                cwd,
                template,
                summary,
                seat,
                verify,
                distinct,
                idle,
                caller,
            })?,
            pretty,
        ),
        _ => unreachable!(),
    }
}

impl Host<'_> {
    fn launch(&self, spec: Boot) -> Outcome<bool> {
        let cwd = resolve(&spec.cwd)?;
        validcwd(&cwd)?;
        Store::query(self.home, |s| validtpl(s, &spec.template))?;
        let exe = binary()?;
        serve(Config {
            home: self.home.to_path_buf(),
            formation: spec.formation,
            cwd,
            template: spec.template,
            exe,
            idle: spec.idle,
        })
    }

    fn commission(&self, req: Request) -> Outcome<View> {
        if req.distinct && !req.verify {
            return Err(Fault::new(Class::Input, "--distinct requires --verify"));
        }
        if req.seat == "verifier" {
            return Err(Fault::new(
                Class::Policy,
                "seat verifier is reserved for verification",
            ));
        }
        let target = caller(&req.caller)?;
        let replace = req.caller != "auto";
        let cwd = resolve(&req.cwd)?;
        let exe = binary()?;
        let mut errlog = None;
        let view = Store::mutate(self.home, |s| {
            self.prepare(s, &req, &cwd)?;
            errlog = Some(stderrlog(self.home, &req.formation)?);
            self.setup(s, &req, &cwd)?;
            s.attach(&req.formation, target, replace)?;
            s.assign(Task {
                formation: req.formation.clone(),
                seat: req.seat.clone(),
                duty: Duty::Implement,
                summary: req.summary.clone(),
                post: None,
                artifact: None,
                against: None,
            })?;
            s.inspect(&req.formation)
        })?;
        let boot = Boot {
            formation: req.formation,
            cwd,
            template: req.template,
            idle: req.idle,
        };
        spawnserve(self.home, &boot, &exe, errlog.expect("log"))?;
        Ok(view)
    }

    fn prepare(&self, store: &mut Store, req: &Request, cwd: &Path) -> Outcome<()> {
        let mut need = req.distinct;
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
            let hasver = req.verify || form.seats.contains_key("verifier");
            if form.distinct && hasver {
                need = true;
            }
            if form.seats.contains_key(&req.seat) {
                store.configure(Profile {
                    formation: &req.formation,
                    seat: &req.seat,
                    template: &req.template,
                    cwd,
                })?;
            }
        }
        validcwd(cwd)?;
        validtpl(store, &req.template)?;
        if need {
            validdistinct(store, &req.formation, &req.template)?;
        }
        Ok(())
    }

    fn setup(&self, store: &mut Store, req: &Request, cwd: &Path) -> Outcome<()> {
        let prof = Profile {
            formation: &req.formation,
            seat: &req.seat,
            template: &req.template,
            cwd,
        };
        if !store.ledger().formations.contains_key(&req.formation) {
            let mut seats = vec![(req.seat.clone(), "author".to_owned())];
            if req.verify {
                seats.push(("verifier".to_owned(), "verifier".to_owned()));
            }
            store.create(&req.formation, &req.goal, seats)?;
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
