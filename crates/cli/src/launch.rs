use crate::command::Command;
use crate::parse::{caller, render};
use hanlin::board::Task;
use hanlin::daemon::{Config, serve};
use hanlin::engine::Profile;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{Duty, Status, View};
use hanlin::store::Store;
use hanlin::view::{Waiter, block};
use std::env;
use std::fs::{self, OpenOptions};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};

pub struct Request {
    pub formation: String,
    pub goal: String,
    pub cwd: PathBuf,
    pub template: String,
    pub summary: String,
    pub seat: String,
    pub verify: bool,
    pub idle: u64,
    pub caller: String,
}

pub struct Daemon {
    pub formation: String,
    pub cwd: PathBuf,
    pub template: String,
    pub idle: u64,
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
            &host.launch(Daemon {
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
                idle,
                caller,
            })?,
            pretty,
        ),
        _ => unreachable!(),
    }
}

impl Host<'_> {
    fn launch(&self, spec: Daemon) -> Outcome<bool> {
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
            errlog = Some(self.stderrlog(&req.formation)?);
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
        self.spawnserve(&req, &cwd, (&exe, errlog.expect("log")))?;
        Ok(view)
    }

    fn prepare(&self, store: &mut Store, req: &Request, cwd: &Path) -> Outcome<()> {
        if let Some(form) = store.ledger.formations.get(&req.formation) {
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
            let has = form.seats.contains_key(&req.seat);
            if has {
                store.configure(Profile {
                    formation: &req.formation,
                    seat: &req.seat,
                    template: &req.template,
                    cwd,
                })?;
            }
        }
        validcwd(cwd)?;
        validtpl(store, &req.template)
    }

    fn setup(&self, store: &mut Store, req: &Request, cwd: &Path) -> Outcome<()> {
        let prof = Profile {
            formation: &req.formation,
            seat: &req.seat,
            template: &req.template,
            cwd,
        };
        if !store.ledger.formations.contains_key(&req.formation) {
            let mut seats = vec![(req.seat.clone(), "author".to_owned())];
            if req.verify {
                seats.push(("verifier".to_owned(), "verifier".to_owned()));
            }
            store.create(&req.formation, &req.goal, seats)?;
            return store.configure(prof);
        }
        store.ensure(&req.formation, &req.seat, "author")?;
        store.configure(prof)?;
        if req.verify {
            store.ensure(&req.formation, "verifier", "verifier")?;
        }
        Ok(())
    }

    fn spawnserve(&self, req: &Request, cwd: &Path, boot: (&Path, Stdio)) -> Outcome<()> {
        let mut cmd = Process::new(boot.0);
        cmd.arg("--home")
            .arg(self.home)
            .args(["serve", "--formation", &req.formation, "--cwd"])
            .arg(cwd)
            .args(["--template", &req.template, "--idle", &req.idle.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(boot.1);
        detach(&mut cmd);
        cmd.spawn()
            .map_err(|e| Fault::new(Class::State, format!("spawn hanlin serve: {e}")))?;
        Ok(())
    }

    fn stderrlog(&self, formation: &str) -> Outcome<Stdio> {
        let dir = self.home.join("logs");
        fs::create_dir_all(&dir)
            .map_err(|e| Fault::new(Class::State, format!("create log dir: {e}")))?;
        let path = dir.join(format!("serve-{formation}.log"));
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| Fault::new(Class::State, format!("open serve log: {e}")))?;
        Ok(Stdio::from(file))
    }
}

fn resolve(cwd: &Path) -> Outcome<PathBuf> {
    if let Ok(canon) = fs::canonicalize(cwd) {
        return Ok(canon);
    }
    if cwd.is_absolute() {
        return Ok(cwd.to_path_buf());
    }
    let base =
        env::current_dir().map_err(|e| Fault::new(Class::State, format!("current_dir: {e}")))?;
    Ok(base.join(cwd))
}

fn validcwd(cwd: &Path) -> Outcome<()> {
    if !cwd.exists() {
        return Err(Fault::new(
            Class::Input,
            format!("cwd does not exist: {}", cwd.display()),
        ));
    }
    if !cwd.is_dir() {
        return Err(Fault::new(
            Class::Input,
            format!("cwd is not a directory: {}", cwd.display()),
        ));
    }
    if cwd.to_str().is_none() {
        return Err(Fault::new(
            Class::Input,
            format!("cwd is not valid utf-8: {}", cwd.display()),
        ));
    }
    Ok(())
}

fn validtpl(store: &Store, template: &str) -> Outcome<()> {
    let tpl = store
        .ledger
        .templates
        .get(template)
        .ok_or_else(|| Fault::new(Class::Missing, format!("unknown template: {template}")))?;
    if !tpl.supply.iter().any(|c| c.healthy) {
        return Err(Fault::new(
            Class::Policy,
            format!("no healthy candidate in template: {template}"),
        ));
    }
    Ok(())
}

fn binary() -> Outcome<PathBuf> {
    env::current_exe().map_err(|e| Fault::new(Class::State, format!("current_exe: {e}")))
}

#[cfg(unix)]
fn detach(cmd: &mut Process) {
    cmd.process_group(0);
}

#[cfg(not(unix))]
fn detach(_: &mut Process) {}
