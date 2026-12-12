use super::Dispatcher;
use crate::action::Work;
use crate::parse::kind;
use hanlin::adaptor::caller::standalone;
use hanlin::board::{Block, Submit, Task};
use hanlin::error::{Class, Fault, Outcome};
use hanlin::material;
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
