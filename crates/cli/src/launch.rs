use crate::command::Command;
use crate::parse::{caller, render};
use hanlin::board::Task;
use hanlin::daemon::{Config, serve};
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{Duty, View};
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
        self.preflight(&spec.cwd, &spec.template)?;
        let exe = binary()?;
        serve(Config {
            home: self.home.to_path_buf(),
            formation: spec.formation,
            cwd: spec.cwd,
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
        self.preflight(&req.cwd, &req.template)?;
        let exe = binary()?;
        let errlog = self.stderrlog(&req.formation)?;
        let view = Store::mutate(self.home, |s| {
            if !s.ledger.formations.contains_key(&req.formation) {
                let mut seats = vec![(req.seat.clone(), "author".to_owned())];
                if req.verify {
                    seats.push(("verifier".to_owned(), "verifier".to_owned()));
                }
                s.create(&req.formation, &req.goal, seats)?;
            } else {
                let blocked = s
                    .ledger
                    .formations
                    .get(&req.formation)
                    .and_then(|f| f.seats.get(&req.seat))
                    .is_some_and(|slot| slot.role == "verifier");
                if blocked {
                    return Err(Fault::new(
                        Class::Policy,
                        "cannot assign author obligation to verifier seat",
                    ));
                }
                s.ensure(&req.formation, &req.seat, "author")?;
                if req.verify {
                    s.ensure(&req.formation, "verifier", "verifier")?;
                }
            }
            s.attach(&req.formation, target, replace)?;
            s.assign(Task {
                formation: req.formation.clone(),
                seat: req.seat,
                duty: Duty::Implement,
                summary: req.summary,
                post: None,
                artifact: None,
                against: None,
            })?;
            s.inspect(&req.formation)
        })?;
        let mut cmd = Process::new(exe);
        cmd.arg("--home")
            .arg(self.home)
            .args(["serve", "--formation", &req.formation, "--cwd"])
            .arg(&req.cwd)
            .args(["--template", &req.template, "--idle", &req.idle.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(errlog);
        detach(&mut cmd);
        cmd.spawn()
            .map_err(|e| Fault::new(Class::State, format!("spawn hanlin serve: {e}")))?;
        Ok(view)
    }

    fn preflight(&self, cwd: &Path, template: &str) -> Outcome<()> {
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
        Store::query(self.home, |s| {
            let tpl = s.ledger.templates.get(template).ok_or_else(|| {
                Fault::new(Class::Missing, format!("unknown template: {template}"))
            })?;
            if !tpl.supply.iter().any(|c| c.healthy) {
                return Err(Fault::new(
                    Class::Policy,
                    format!("no healthy candidate in template: {template}"),
                ));
            }
            Ok(())
        })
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

fn binary() -> Outcome<PathBuf> {
    env::current_exe().map_err(|e| Fault::new(Class::State, format!("current_exe: {e}")))
}

#[cfg(unix)]
fn detach(cmd: &mut Process) {
    cmd.process_group(0);
}

#[cfg(not(unix))]
fn detach(_: &mut Process) {}
