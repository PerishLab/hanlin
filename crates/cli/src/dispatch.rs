use crate::command::{Cli, Command, Preset, Roster, Team, Work};
use crate::parse::{home, kind, pair, runtime, signal, split};
use hanlin::board::{Draft, Review, Submit, Task};
use hanlin::engine::Assign;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{Candidate, Observation};
use hanlin::store::Store;
use hanlin::template::Spec;
use hanlin::view::wait;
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
    let ctx = Context {
        dir: home(cli.home)?,
        pretty,
    };
    ctx.run(cmd)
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
            } => {
                let draft = Draft {
                    formation,
                    author,
                    binding,
                    key,
                    body,
                    mentions: mention,
                };
                self.emit(&Store::mutate(&self.dir, |s| s.publish(draft))?)
            }
            Command::Inbox {
                formation,
                reader,
                ack,
            } => self.inbox(&formation, &reader, ack),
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
            Command::Wait {
                formation,
                since,
                timeout,
            } => self.emit(&wait(&self.dir, &formation, since, timeout)?),
        }
    }

    fn inbox(&self, formation: &str, reader: &str, ack: bool) -> Outcome<String> {
        if ack {
            return self.emit(&Store::mutate(&self.dir, |s| {
                s.inbox(formation, reader, true)
            })?);
        }
        let dir = &self.dir;
        let res = Store::query(dir, |_| Store::read(dir)?.inbox(formation, reader, false))?;
        self.emit(&res)
    }

    fn preset(&self, action: Preset) -> Outcome<String> {
        match action {
            Preset::Set {
                name,
                summary,
                supply,
            } => {
                let items: Outcome<Vec<Candidate>> = supply
                    .iter()
                    .map(|s| {
                        pair(s).map(|(v, m)| Candidate {
                            vendor: v,
                            model: m,
                            healthy: true,
                        })
                    })
                    .collect();
                let spec = Spec {
                    name,
                    summary,
                    supply: items?,
                };
                self.emit(&Store::mutate(&self.dir, |s| s.define(spec))?)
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
                    Ok(s.ledger.templates.values().cloned().collect::<Vec<_>>())
                })?;
                self.emit(&list)
            }
        }
    }

    fn team(&self, action: Team) -> Outcome<String> {
        match action {
            Team::Create { id, goal, seat } => {
                let specs: Outcome<Vec<(String, String)>> = seat.iter().map(|r| split(r)).collect();
                self.emit(&Store::mutate(&self.dir, |s| s.create(&id, &goal, specs?))?)
            }
            Team::Close { id } => self.emit(&Store::mutate(&self.dir, |s| s.close(&id))?),
            Team::List => {
                let list = Store::query(&self.dir, |s| {
                    Ok(s.ledger.formations.values().cloned().collect::<Vec<_>>())
                })?;
                self.emit(&list)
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
                pin,
                entry,
                confirmed,
                session,
            } => {
                let pinned = match pin {
                    Some(raw) => Some(pair(&raw)?),
                    None => None,
                };
                let req = Assign {
                    formation,
                    seat,
                    worker,
                    role,
                    template,
                    pin: pinned,
                    entry,
                    confirmed,
                    session,
                };
                self.emit(&Store::mutate(&self.dir, |s| s.bind(req))?)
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
            } => {
                let sub = Submit {
                    obligation,
                    binding,
                    artifact,
                    post,
                };
                self.emit(&Store::mutate(&self.dir, |s| s.submit(sub))?)
            }
            Work::Judge {
                obligation,
                binding,
                approved,
                detail,
                repair,
            } => {
                let rev = Review {
                    obligation,
                    binding,
                    approved,
                    detail,
                    repair,
                };
                self.emit(&Store::mutate(&self.dir, |s| s.judge(rev))?)
            }
        }
    }

    fn emit<T: Serialize>(&self, value: &T) -> Outcome<String> {
        render(value, self.pretty)
    }
}

fn render<T: Serialize>(value: &T, pretty: bool) -> Outcome<String> {
    if pretty {
        serde_json::to_string_pretty(value).map_err(|e| Fault::new(Class::State, e.to_string()))
    } else {
        serde_json::to_string(value).map_err(|e| Fault::new(Class::State, e.to_string()))
    }
}
