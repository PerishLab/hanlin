use crate::action::{Mount, Preset, Roster, Team, Work};
use crate::command::{Cli, Command};
use crate::launch::control;
use crate::mount::read;
use crate::parse::{
    candidates, home, kind, level, origin, pair, policy, render, runtime, signal, split, target,
};
use crate::post::{Notice, publish};
use hanlin::adaptor::caller::rootguard;
use hanlin::board::{Draft, Review, Submit, Task};
use hanlin::engine::Assign;
use hanlin::error::Outcome;
use hanlin::model::Observation;
use hanlin::store::Store;
use hanlin::template::Spec;
use serde::Serialize;
use std::path::PathBuf;

struct Context {
    dir: PathBuf,
    pretty: bool,
}

pub fn execute(cli: Cli) -> Outcome<String> {
    let pretty = cli.json;
    let Some(cmd) = cli.command else {
        return render(&hanlin::name(), pretty);
    };
    Context {
        dir: home(cli.home)?,
        pretty,
    }
    .run(cmd)
}

impl Context {
    fn run(&self, cmd: Command) -> Outcome<String> {
        match cmd {
            Command::Template { action } => self.preset(action),
            Command::Formation { action } => self.team(action),
            Command::Seat { action } => self.roster(action),
            Command::Post {
                formation,
                author,
                binding,
                key,
                body,
                mention,
                reply,
                cwd,
                template,
                tier,
                idle,
            } => self.emit(&publish(
                &self.dir,
                Notice {
                    draft: Draft {
                        formation,
                        author,
                        binding,
                        key,
                        body,
                        mentions: mention,
                        reply,
                    },
                    cwd,
                    template,
                    tier: tier.map(level),
                    idle,
                },
            )?),
            Command::Inbox {
                formation,
                reader,
                ack,
            } => self.inbox(&formation, &reader, ack),
            Command::Read {
                formation,
                sequence,
            } => self.emit(&Store::query(&self.dir, |s| {
                s.lookup(&formation, &sequence)
            })?),
            Command::Mount { action } => match action {
                Mount::Read => read(&self.dir),
            },
            Command::Obligation { action } => self.work(action),
            Command::Observe {
                formation,
                seat,
                binding,
                obligation,
                delivery,
                detail,
            } => {
                let obs = Observation {
                    id: 0,
                    formation,
                    seat,
                    binding,
                    obligation,
                    delivery: signal(delivery),
                    detail,
                };
                self.emit(&Store::mutate(&self.dir, |s| s.observe(obs))?)
            }
            Command::Status { formation } => {
                self.emit(&Store::query(&self.dir, |s| s.inspect(&formation))?)
            }
            other => control(&self.dir, other, self.pretty),
        }
    }

    fn inbox(&self, formation: &str, reader: &str, ack: bool) -> Outcome<String> {
        if ack {
            return self.emit(&Store::mutate(&self.dir, |s| {
                s.inbox(formation, reader, true)
            })?);
        }
        let dir = &self.dir;
        self.emit(&Store::query(dir, |_| {
            Store::read(dir)?.inbox(formation, reader, false)
        })?)
    }

    fn preset(&self, action: Preset) -> Outcome<String> {
        match action {
            Preset::Set {
                name,
                summary,
                tier,
                supply,
                charter,
                policy: mode,
            } => {
                let items = candidates(&supply)?;
                self.emit(&Store::mutate(&self.dir, |s| {
                    s.define(Spec {
                        name,
                        summary,
                        tier: tier.map(level),
                        charter,
                        supply: items,
                        policy: mode.map(policy),
                    })
                })?)
            }
            Preset::Remove { name } => self.emit(&Store::mutate(&self.dir, |s| s.undefine(&name))?),
            Preset::Health {
                name,
                vendor,
                healthy,
            } => self.emit(&Store::mutate(&self.dir, |s| {
                s.health(&name, runtime(vendor), healthy)
            })?),
            Preset::List => {
                let list = Store::query(&self.dir, |s| {
                    Ok(s.ledger().templates.values().cloned().collect::<Vec<_>>())
                })?;
                self.emit(&list)
            }
        }
    }

    fn team(&self, action: Team) -> Outcome<String> {
        match action {
            Team::Create {
                id,
                goal,
                seat,
                caller: spec,
            } => {
                let specs: Outcome<Vec<(String, String)>> = seat.iter().map(|r| split(r)).collect();
                let caller = target(spec.as_deref())?;
                self.emit(&Store::mutate(&self.dir, |s| {
                    s.create(&id, &goal, specs?)?;
                    s.attach(&id, caller, true)
                })?)
            }
            Team::Close { id } => self.emit(&Store::mutate(&self.dir, |s| s.close(&id))?),
            Team::List { origin: parts } => {
                let source = origin(&parts)?;
                self.emit(&Store::query(&self.dir, |s| {
                    Ok(s.formations(source.as_ref()))
                })?)
            }
        }
    }

    fn roster(&self, action: Roster) -> Outcome<String> {
        match action {
            Roster::Bind {
                formation,
                seat,
                worker,
                role,
                template,
                tier,
                vendor,
                pin,
                entry,
                confirmed,
                session,
                distinct,
            } => {
                rootguard()?;
                let req = Assign {
                    formation,
                    seat,
                    worker,
                    role,
                    template,
                    tier: tier.map(level),
                    pin: pin.as_deref().map(pair).transpose()?,
                    entry,
                    confirmed,
                    session,
                    cwd: None,
                    distinct,
                };
                let vendor = vendor.map(runtime);
                self.emit(&Store::mutate(&self.dir, |s| s.bindwith(req, vendor))?)
            }
            Roster::Release {
                formation,
                seat,
                binding,
            } => self.emit(&Store::mutate(&self.dir, |s| {
                s.release(&formation, &seat, binding)
            })?),
            Roster::Stale {
                formation,
                seat,
                binding,
            } => self.emit(&Store::mutate(&self.dir, |s| {
                s.stale(&formation, &seat, binding)
            })?),
            Roster::Revoke { formation, seat } => {
                self.emit(&Store::mutate(&self.dir, |s| s.revoke(&formation, &seat))?)
            }
        }
    }

    fn work(&self, action: Work) -> Outcome<String> {
        match action {
            Work::Assign {
                formation,
                seat,
                duty,
                summary,
                post,
                artifact,
                against,
            } => {
                let task = Task {
                    formation,
                    seat,
                    duty: kind(duty),
                    summary,
                    post,
                    artifact,
                    against,
                };
                self.emit(&Store::mutate(&self.dir, |s| s.assign(task))?)
            }
            Work::Submit {
                obligation,
                binding,
                artifact,
                post,
            } => self.emit(&Store::mutate(&self.dir, |s| {
                s.submit(Submit {
                    obligation,
                    binding,
                    artifact,
                    post,
                })
            })?),
            Work::Judge {
                obligation,
                binding,
                approved,
                detail,
                repair,
            } => self.emit(&Store::mutate(&self.dir, |s| {
                s.judge(Review {
                    obligation,
                    binding,
                    approved,
                    detail,
                    repair,
                })
            })?),
        }
    }

    fn emit<T: Serialize>(&self, value: &T) -> Outcome<String> {
        render(value, self.pretty)
    }
}
