use super::Dispatcher;
use crate::action::{Handoff, Work};
use crate::parse::{kind, pair, runtime};
use hanlin::adaptor::caller::standalone;
use hanlin::board::{Block, Order, Submit, Task};
use hanlin::engine::Reassign;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::material;
use hanlin::model::{Constraint, Obligation};
use hanlin::store::Store;
use serde::Serialize;
use std::env;

#[derive(Serialize)]
struct Read<T> {
    #[serde(flatten)]
    obligation: Obligation,
    #[serde(rename = "decision_context", skip_serializing_if = "Option::is_none")]
    context: Option<T>,
}

#[derive(Serialize)]
struct Lease {
    #[serde(flatten)]
    obligation: Obligation,
    #[serde(rename = "runner_active")]
    serving: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
}

impl Dispatcher {
    pub(super) fn work(&self, action: Work) -> Outcome<String> {
        match action {
            Work::Read { obligation } => self.query(|s| {
                let obligation = s
                    .ledger()
                    .obligations
                    .get(&obligation)
                    .cloned()
                    .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
                Ok(Read {
                    context: s.comparison(&obligation)?,
                    obligation,
                })
            }),
            Work::Assign {
                formation,
                seat,
                duty,
                window,
                summary,
                post,
                artifact,
                against,
                continues,
                reason,
            } => {
                deeper()?;
                material::preflight(&self.dir, &formation, &summary)?;
                if let Some(text) = &artifact {
                    material::preflight(&self.dir, &formation, text)?;
                }
                let link = continues.zip(reason).map(|(predecessor, reason)| {
                    hanlin::model::Continuation {
                        predecessor,
                        reason,
                    }
                });
                if let Some(link) = &link {
                    standalone()?;
                    material::preflight(&self.dir, &formation, &link.reason)?;
                }
                self.mutate(|s| {
                    let task = Task {
                        formation,
                        seat,
                        duty: kind(duty),
                        summary,
                        post,
                        artifact,
                        against,
                    };
                    let obligation = match link {
                        Some(link) => s.continuation(task, window, link)?,
                        None => s.place(task, window, standalone().is_ok())?,
                    };
                    let serving = s.serving(&obligation.formation);
                    let warning = Store::warning(&obligation.formation, serving);
                    Ok(Lease {
                        obligation,
                        serving,
                        warning,
                    })
                })
            }
            Work::Reassign(change) => self.reassign(change),
            Work::Acknowledge { obligation, block } => {
                standalone()?;
                self.mutate(|s| s.acknowledge(obligation, block))
            }
            Work::Block {
                obligation,
                binding,
                reason,
                post,
            } => self.mutate(|s| {
                s.block(Block {
                    obligation,
                    binding,
                    reason,
                    post,
                })
            }),
            Work::Submit {
                obligation,
                binding,
                artifact,
                post,
                basis,
            } => self.mutate(|s| {
                s.file(
                    Submit {
                        obligation,
                        binding,
                        artifact,
                        post,
                    },
                    &basis,
                )
            }),
            Work::Relieve {
                obligation,
                substitute,
                reason,
                key,
            } => {
                standalone()?;
                let formation = Store::query(&self.dir, |s| {
                    s.ledger()
                        .obligations
                        .get(&obligation)
                        .map(|item| item.formation.clone())
                        .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))
                })?;
                material::preflight(&self.dir, &formation, &reason)?;
                self.mutate(|s| {
                    s.relieve(Order {
                        obligation,
                        substitute,
                        reason,
                        key,
                    })
                })
            }
            Work::Judge(judgment) => {
                deeper()?;
                self.judgment(judgment)
            }
            Work::Evaluations {
                formation,
                original,
                since,
                until,
            } => self.evaluations(formation, original, since, until),
        }
    }

    fn reassign(&self, change: Handoff) -> Outcome<String> {
        let supply = match (change.vendor, change.pin.as_deref()) {
            (Some(vendor), None) => Constraint::Vendor(runtime(vendor)),
            (None, Some(pin)) => Constraint::Pin(pair(pin)?),
            _ => return Err(Fault::new(Class::Input, "specify one of --vendor or --pin")),
        };
        let request = Reassign {
            obligation: change.obligation,
            binding: change.binding,
            supply,
        };
        if let Some(token) = change.confirm {
            standalone()?;
            self.mutate(|s| {
                let mut receipt = s.reassign(&request, &token)?;
                s.project(&mut receipt.plan);
                Ok(receipt)
            })
        } else {
            self.query(|s| {
                let mut plan = s.preview(&request)?;
                s.project(&mut plan);
                Ok(plan)
            })
        }
    }
}

fn deeper() -> Outcome<()> {
    match env::var("HANLIN_DEPTH") {
        Ok(raw) => {
            let text = raw.trim();
            if text.is_empty() || text == "0" || text == "1" {
                return Ok(());
            }
            Err(Fault::new(
                Class::Policy,
                "readonly scout cannot assign or judge",
            ))
        }
        Err(_) => Ok(()),
    }
}
