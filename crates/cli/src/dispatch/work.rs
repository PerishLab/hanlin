use super::Dispatcher;
use crate::action::{Handoff, Work};
use crate::parse::{kind, pair, runtime};
use hanlin::adaptor::caller::standalone;
use hanlin::board::{Block, Order, Submit, Task};
use hanlin::engine::Reassign;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::material;
use hanlin::model::Constraint;
use hanlin::store::Store;
use std::env;

impl Dispatcher {
    pub(super) fn work(&self, action: Work) -> Outcome<String> {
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
            } => {
                deeper()?;
                material::preflight(&self.dir, &formation, &summary)?;
                if let Some(text) = &artifact {
                    material::preflight(&self.dir, &formation, text)?;
                }
                self.mutate(|s| {
                    s.place(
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
                        standalone().is_ok(),
                    )
                })
            }
            Work::Reassign(change) => self.reassign(change),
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
            } => self.mutate(|s| {
                s.submit(Submit {
                    obligation,
                    binding,
                    artifact,
                    post,
                })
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
            self.mutate(|s| s.reassign(&request, &token))
        } else {
            self.query(|s| s.preview(&request))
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
