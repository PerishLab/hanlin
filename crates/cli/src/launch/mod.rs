mod setup;
use crate::command::Command;
use crate::parse::{caller, codex, level, origin, pair, render, runtime};
use crate::process::{Boot, binary, resolve, spawnserve, stderrlog, validcwd, validserve};
use hanlin::adaptor::caller::rootguard;
use hanlin::board::Task;
use hanlin::daemon::{Config, preflight, serve};
use hanlin::engine::Profile;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{Duty, Tier, View};
use hanlin::store::Store;
use hanlin::view::{Waiter, block};
use setup::{Request, prepare, setup};
use std::path::Path;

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
            vendor,
            pin,
            summary,
            seat,
            verify,
            distinct,
            repairs,
            window,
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
                vendor: vendor.map(runtime),
                pin: pin.as_deref().map(pair).transpose()?,
                summary,
                seat,
                verify,
                distinct,
                repairs,
                window,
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
            tier = prepare(s, &req, &cwd, source.as_ref())?;
            setup(s, &req, &cwd, source)?;
            s.attach(&req.formation, bound.caller.clone(), replace)?;
            s.assignwith(
                Task {
                    formation: req.formation.clone(),
                    seat: req.seat.clone(),
                    duty: Duty::Implement,
                    summary: req.summary.clone(),
                    post: None,
                    artifact: None,
                    against: None,
                },
                req.window,
            )?;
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
}
