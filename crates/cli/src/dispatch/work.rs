use super::Dispatcher;
use crate::action::Work;
use crate::parse::kind;
use hanlin::board::{Block, Review, Submit, Task};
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
}
