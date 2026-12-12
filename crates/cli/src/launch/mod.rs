mod setup;
use crate::command::Command;
use crate::parse::{agy, caller, codex, level, origin, pair, render, runtime};
use crate::process::{Boot, attach, binary, log, resolve, spawn, validcwd, verify};
use hanlin::adaptor::caller::standalone;
use hanlin::board::Task;
use hanlin::daemon::{Config, preflight, serve};
use hanlin::engine::assist::Inquiry;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::material;
use hanlin::model::{Duty, Tier, View};
use hanlin::store::Store;
use hanlin::view::{Waiter, block};
use setup::{Request, prepare, setup};
use std::env;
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
            capture,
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
                capture,
            )?,
            pretty,
        ),
        Command::Commission {
            formation,
            goal,
            cwd,
            template,
            tier,
            review,
            vendor,
            pin,
            summary,
            seat,
            verify,
            distinct,
            repairs,
            observer,
            window,
            idle,
            caller,
            origin,
            skip,
            manual,
            assist,
            binding,
            obligation,
        } => render(
            &host.commission(Request {
                boot: Boot {
                    formation,
                    cwd: cwd.unwrap_or_default(),
                    template,
                    tier: level(tier),
                    idle,
                },
                goal,
                review: review.map(level),
                vendor: vendor.map(runtime),
                pin: pin.as_deref().map(pair).transpose()?,
                summary,
                seat,
                verify,
                distinct,
                repairs,
                observer,
                window,
                caller,
                origin,
                skip,
                manual,
                assist,
                parent: binding,
                obligation,
            })?,
            pretty,
        ),
        _ => unreachable!(),
    }
}

impl Host<'_> {
    fn launch(&self, spec: Boot, explicit: Option<Tier>, capture: bool) -> Outcome<bool> {
        if capture {
            attach(self.home, &spec.formation)?;
        }
        let cwd = resolve(&spec.cwd)?;
        validcwd(&cwd)?;
        Store::query(self.home, |s| {
            verify(s, &spec.formation, &spec.template, explicit)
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

    fn commission(&self, mut req: Request) -> Outcome<View> {
        if req.assist {
            return self.inquiry(&req);
        }
        standalone()?;
        material::preflight(self.home, &req.boot.formation, &req.goal)?;
        material::preflight(self.home, &req.boot.formation, &req.summary)?;
        if req.distinct && !req.verify {
            return Err(Fault::new(Class::Input, "--distinct requires --verify"));
        }
        let bound = caller(&req.caller)?;
        let replace = req.caller != "auto";
        let source = if req.skip {
            None
        } else {
            origin(&req.origin)?.or_else(agy).or_else(codex)
        };
        req.boot.cwd = resolve(&req.boot.cwd)?;
        let exe = binary()?;
        let mut output = None;
        let mut view = Store::mutate(self.home, |s| {
            s.collaboration(&req.boot.formation, &req.goal)?;
            s.collaboration(&req.boot.formation, &req.summary)?;
            prepare(s, &req, source.as_ref())?;
            setup(s, &req, source)?;
            s.attach(&req.boot.formation, bound.caller.clone(), replace)?;
            s.schedule(
                Task {
                    formation: req.boot.formation.clone(),
                    seat: req.seat.clone(),
                    duty: Duty::Implement,
                    summary: req.summary.clone(),
                    post: None,
                    artifact: None,
                    against: None,
                },
                req.window,
            )?;
            preflight(s, &req.profile())?;
            if !req.manual {
                output = Some(log(self.home, &req.boot.formation)?);
            }
            s.inspect(&req.boot.formation)
        })?;
        if view.caller.is_none() {
            view.unavailable = bound.unavailable;
        }
        if let Some(file) = output {
            spawn(self.home, &req.boot, &exe, file)?;
        }
        Ok(view)
    }

    fn inquiry(&self, req: &Request) -> Outcome<View> {
        let parent = req.parent.ok_or_else(|| {
            Fault::new(
                Class::Input,
                "assist requires --binding of the heavy author",
            )
        })?;
        match env::var("HANLIN_DEPTH") {
            Ok(raw) if raw.trim() == "1" => {}
            Ok(raw) => {
                return Err(Fault::new(
                    Class::Policy,
                    format!("assist requires depth 1, found {raw}"),
                ));
            }
            Err(_) => {
                return Err(Fault::new(Class::Policy, "assist requires depth 1"));
            }
        }
        if !narrow(req) {
            return Err(Fault::new(
                Class::Policy,
                "assist opens only a light scout with --caller none --no-origin",
            ));
        }
        material::preflight(self.home, &req.boot.formation, &req.summary)?;
        let cwd = (!req.boot.cwd.as_os_str().is_empty())
            .then(|| resolve(&req.boot.cwd))
            .transpose()?;
        Store::mutate(self.home, |s| {
            s.scout(Inquiry {
                formation: req.boot.formation.clone(),
                parent,
                obligation: req.obligation,
                seat: req.seat.clone(),
                template: req.boot.template.clone(),
                summary: req.summary.clone(),
                cwd,
            })?;
            s.inspect(&req.boot.formation)
        })
    }
}

fn narrow(req: &Request) -> bool {
    if req.boot.tier != Tier::Light {
        return false;
    }
    if req.verify || req.distinct {
        return false;
    }
    req.caller == "none" && req.skip
}
