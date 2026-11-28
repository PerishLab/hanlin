use crate::command::Command;
use crate::parse::render;
use hanlin::board::Task;
use hanlin::daemon::{Config, serve};
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{Duty, View};
use hanlin::store::Store;
use hanlin::view::{Waiter, block};
use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};

pub struct Request {
    pub formation: String,
    pub goal: String,
    pub cwd: PathBuf,
    pub template: String,
    pub summary: String,
    pub verify: bool,
    pub idle: u64,
}

pub struct Daemon {
    pub formation: String,
    pub cwd: PathBuf,
    pub template: String,
    pub idle: u64,
}

pub fn control(home: &Path, cmd: Command, pretty: bool) -> Outcome<String> {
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
            &launch(
                home,
                Daemon {
                    formation,
                    cwd,
                    template,
                    idle,
                },
            )?,
            pretty,
        ),
        Command::Commission {
            formation,
            goal,
            cwd,
            template,
            summary,
            verify,
            idle,
        } => render(
            &commission(
                home,
                Request {
                    formation,
                    goal,
                    cwd,
                    template,
                    summary,
                    verify,
                    idle,
                },
            )?,
            pretty,
        ),
        _ => unreachable!(),
    }
}

pub fn launch(home: &Path, spec: Daemon) -> Outcome<bool> {
    let exe = binary()?;
    serve(Config {
        home: home.to_path_buf(),
        formation: spec.formation,
        cwd: spec.cwd,
        template: spec.template,
        exe,
        idle: spec.idle,
    })
}

pub fn commission(home: &Path, req: Request) -> Outcome<View> {
    let view = Store::mutate(home, |s| {
        if !s.ledger.formations.contains_key(&req.formation) {
            let mut seats = vec![("author".to_owned(), "author".to_owned())];
            if req.verify {
                seats.push(("verifier".to_owned(), "verifier".to_owned()));
            }
            s.create(&req.formation, &req.goal, seats)?;
        }
        s.assign(Task {
            formation: req.formation.clone(),
            seat: "author".to_owned(),
            duty: Duty::Implement,
            summary: req.summary,
            post: None,
            artifact: None,
            against: None,
        })?;
        s.inspect(&req.formation)
    })?;
    let exe = binary()?;
    Process::new(exe)
        .arg("--home")
        .arg(home)
        .args([
            "serve",
            "--formation",
            &req.formation,
            "--cwd",
            &req.cwd.to_string_lossy(),
            "--template",
            &req.template,
            "--idle",
            &req.idle.to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| Fault::new(Class::State, format!("spawn hanlin serve: {e}")))?;
    Ok(view)
}

fn binary() -> Outcome<PathBuf> {
    env::current_exe().map_err(|e| Fault::new(Class::State, format!("current_exe: {e}")))
}
