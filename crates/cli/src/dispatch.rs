mod assist;
mod evaluation;
mod material;
mod observer;
mod work;
pub use observer::guard;

use crate::action::{Mount, Preset, Roster, Team};
use crate::command::{Cli, Command};
use crate::launch::control;
use crate::mount::read;
use crate::parse::{
    candidates, home, level, origin, pair, policy, render, runtime, signal, split, target,
};
use crate::post::{Notice, publish};
use crate::process::{binary, resolve, validcwd};
use hanlin::adaptor::caller::standalone;
use hanlin::board::Draft;
use hanlin::engine::Request;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::Observation;
use hanlin::store::Store;
use hanlin::template::Spec;
use serde::Serialize;
use std::collections::BTreeMap;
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
            Command::Material { action } => self.material(action),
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
            } => {
                if reply && binding.is_none() && author == "coordinator" {
                    standalone()?;
                }
                self.emit(&publish(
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
                )?)
            }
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
                    at: None,
                };
                self.mutate(|s| s.observe(obs))
            }
            Command::Status { formation } => self.query(|s| s.inspect(&formation)),
            cmd @ Command::Usage { .. } => crate::usage::run(&self.dir, self.pretty, cmd),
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
                env,
                clear,
            } => {
                let items = candidates(&supply)?;
                let vars = environ(&env)?;
                self.mutate(|s| {
                    let tpl = s.define(Spec {
                        name: name.clone(),
                        summary,
                        tier: tier.map(level),
                        charter,
                        supply: items,
                        policy: mode.map(policy),
                    })?;
                    if clear || !vars.is_empty() {
                        return s.environ(&name, vars, clear);
                    }
                    Ok(tpl)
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
                observer,
            } => {
                hanlin::material::preflight(&self.dir, &id, &goal)?;
                let specs: Outcome<Vec<(String, String)>> = seat.iter().map(|r| split(r)).collect();
                let caller = target(spec.as_deref())?;
                self.mutate(|s| {
                    s.collaboration(&id, &goal)?;
                    s.create(&id, &goal, specs?)?;
                    s.watch(&id, observer.disabled, observer.after)?;
                    repairs.map_or(Ok(()), |limit| s.limit(&id, limit))?;
                    s.attach(&id, caller, true)
                })
            }
            Team::Close { id } => {
                standalone()?;
                self.emit(&hanlin::daemon::close(
                    &resolve(&self.dir)?,
                    &id,
                    &binary()?,
                )?)
            }
            Team::Evidence { id } => match observer::scope()? {
                Some(binding) => self.mutate(|s| s.generate(&id, binding)),
                None => self.query(|s| s.evidence(&id, None)),
            },
            Team::Findings { id, binding, body } => {
                self.mutate(|s| s.findings(&id, binding, &body))
            }

            Team::List { origin: parts } => {
                let source = origin(&parts)?;
                self.query(|s| Ok(s.formations(source.as_ref())))
            }
            Team::Assist {
                id,
                enable,
                disable,
                adopt,
            } => self.assist(id, enable, disable, adopt),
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
                cwd,
                distinct,
            } => {
                standalone()?;
                let cwd = cwd.as_deref().map(resolve).transpose()?;
                if let Some(path) = &cwd {
                    validcwd(path)?;
                }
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
                    cwd,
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

fn environ(raw: &[String]) -> Outcome<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for item in raw {
        let Some((key, val)) = item.split_once('=') else {
            return Err(Fault::new(
                Class::Input,
                format!("environment variable must be KEY=VALUE: {item}"),
            ));
        };
        if key.trim().is_empty() {
            return Err(Fault::new(
                Class::Input,
                "environment variable key required",
            ));
        }
        if key.contains('\0') {
            return Err(Fault::new(
                Class::Input,
                format!("invalid environment variable key: {key}"),
            ));
        }
        if hanlin::template::reserved(key) {
            return Err(Fault::new(
                Class::Input,
                format!("reserved environment variable: {key}"),
            ));
        }
        out.insert(key.to_owned(), val.to_owned());
    }
    Ok(out)
}
