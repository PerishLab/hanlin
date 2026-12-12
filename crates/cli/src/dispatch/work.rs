use super::Dispatcher;
use crate::action::Work;
use crate::parse::kind;
use hanlin::adaptor::caller::standalone;
use hanlin::board::{Block, Submit, Task};
use hanlin::error::Outcome;
use hanlin::material;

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
            Work::Judge(judgment) => self.judgment(judgment),
            Work::Evaluations {
                formation,
                original,
                since,
                until,
            } => self.evaluations(formation, original, since, until),
        }
    }
}
