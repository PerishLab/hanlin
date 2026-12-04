use crate::action::{Mount, Preset, Roster, Team, Work};
use crate::command::{Cli, Command};
use crate::launch::control;
use crate::mount::read;
use crate::parse::{
    candidates, home, kind, level, origin, pair, policy, render, runtime, signal, split, target,
};
use crate::post::{Notice, publish};
use hanlin::adaptor::caller::standalone;
use hanlin::board::{Draft, Review, Submit, Task};
use hanlin::engine::Request;
use hanlin::error::Outcome;
use hanlin::model::Observation;
use hanlin::store::Store;
use hanlin::template::Spec;
use serde::Serialize;
use std::path::PathBuf;

struct Dispatcher {
    dir: PathBuf,
    pretty: bool,
}

pub fn execute(cli: Cli) -> Outcome<String> {
    let pretty = cli.json;
    let Some(cmd) = cli.command else {
        return render(&hanlin::name(), pretty);
    };
    Dispatcher {
        dir: home(cli.home)?,
        pretty,
    }
    .run(cmd)
}

impl Dispatcher {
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
            } => self.query(|s| s.lookup(&formation, &sequence)),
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
                    usage: None,
                    elapsed: None,
                };
                self.mutate(|s| s.observe(obs))
            }
            Command::Status { formation } => self.query(|s| s.inspect(&formation)),
            Command::Usage { formation } => crate::usage::show(&self.dir, formation, self.pretty),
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
                self.mutate(|s| {
                    s.define(Spec {
                        name,
                        summary,
                        tier: tier.map(level),
                        charter,
                        supply: items,
                        policy: mode.map(policy),
                    })
                })
            }
            Preset::Remove { name } => self.mutate(|s| s.undefine(&name)),
            Preset::Health {
                name,
                vendor,
                healthy,
            } => self.mutate(|s| s.health(&name, runtime(vendor), healthy)),
            Preset::List => {
                self.query(|s| Ok(s.ledger().templates.values().cloned().collect::<Vec<_>>()))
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
                repairs,
            } => {
                let specs: Outcome<Vec<(String, String)>> = seat.iter().map(|r| split(r)).collect();
                let caller = target(spec.as_deref())?;
                self.mutate(|s| {
                    s.create(&id, &goal, specs?)?;
                    repairs.map_or(Ok(()), |limit| s.limit(&id, limit))?;
                    s.attach(&id, caller, true)
                })
            }
            Team::Close { id } => self.mutate(|s| s.close(&id)),
            Team::List { origin: parts } => {
                let source = origin(&parts)?;
                self.query(|s| Ok(s.formations(source.as_ref())))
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
                standalone()?;
                let req = Request {
                    formation,
                    seat,
                    worker,
                    role,
                    template,
                    tier: Some(level(tier)),
                    pin: pin.as_deref().map(pair).transpose()?,
                    entry,
                    confirmed,
                    session,
                    cwd: None,
                    distinct,
                };
                let vendor = vendor.map(runtime);
                self.mutate(|s| s.enlist(req, vendor))
            }
            Roster::Release {
                formation,
                seat,
                binding,
            } => self.mutate(|s| s.release(&formation, &seat, binding)),
            Roster::Stale {
                formation,
                seat,
                binding,
            } => self.mutate(|s| s.stale(&formation, &seat, binding)),
            Roster::Revoke { formation, seat } => self.mutate(|s| s.revoke(&formation, &seat)),
        }
    }

    fn work(&self, action: Work) -> Outcome<String> {
        match action {
            Work::Assign {
                formation,
                seat,
                duty,
                window,
                summary,
                post,
                artifact,
                against,
            } => self.mutate(|s| {
                s.schedule(
                    Task {
                        formation,
                        seat,
                        duty: kind(duty),
                        summary,
                        post,
                        artifact,
                        against,
                    },
                    window,
                )
            }),
            Work::Submit {
                obligation,
                binding,
                artifact,
                post,
            } => self.mutate(|s| {
                s.submit(Submit {
                    obligation,
                    binding,
                    artifact,
                    post,
                })
            }),
            Work::Judge {
                obligation,
                binding,
                approved,
                detail,
                repair,
            } => self.mutate(|s| {
                s.judge(Review {
                    obligation,
                    binding,
                    approved,
                    detail,
                    repair,
                })
            }),
        }
    }

    fn mutate<T: Serialize>(&self, f: impl FnOnce(&mut Store) -> Outcome<T>) -> Outcome<String> {
        self.emit(&Store::mutate(&self.dir, f)?)
    }

    fn query<T: Serialize>(&self, f: impl FnOnce(&Store) -> Outcome<T>) -> Outcome<String> {
        self.emit(&Store::query(&self.dir, f)?)
    }

    fn emit<T: Serialize>(&self, value: &T) -> Outcome<String> {
        render(value, self.pretty)
    }
}
