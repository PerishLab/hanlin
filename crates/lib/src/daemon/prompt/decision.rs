use crate::board::evaluation::original;
use crate::error::{Class, Fault, Outcome};
use crate::model::{Basis, Decision, Duty};
use crate::store::Store;
use std::fmt::Write;

#[derive(Default)]
pub(in crate::daemon) struct Brief {
    pub(in crate::daemon) current: Decision,
    original: Option<(u64, String)>,
    submission: Option<(u64, Option<Basis>)>,
    author: bool,
    formation: String,
}

impl Store {
    pub(in crate::daemon) fn register(
        &mut self,
        formation: &str,
        seat: &str,
        pair: (u64, u64),
    ) -> Outcome<Brief> {
        self.flight(formation, seat, pair)?;
        let current = self.sample(formation, pair)?;
        let ob = self
            .ledger
            .obligations
            .get(&pair.1)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
        let parent = ob.against.and_then(|id| self.origin(formation, id).ok());
        let delivery = match (ob.duty, parent) {
            (Duty::Verify, parent) => parent,
            (Duty::Repair, Some(parent)) if parent.duty == Duty::Verify => parent
                .against
                .and_then(|id| self.origin(formation, id).ok()),
            (Duty::Repair, parent) => parent,
            _ => None,
        }
        .filter(|item| matches!(item.duty, Duty::Implement | Duty::Repair));
        let mut context = Brief {
            current,
            author: matches!(ob.duty, Duty::Implement | Duty::Repair)
                && !self.noted(formation, pair.0),
            formation: formation.to_owned(),
            ..Brief::default()
        };
        if let Some(delivery) = delivery
            && (context.current.generation != 0 || delivery.basis.is_some())
        {
            let root = original(&self.ledger, ob);
            context.original = Some((root.id, root.summary.clone()));
            context.submission = Some((delivery.id, delivery.basis.clone()));
        }
        Ok(context)
    }
}

impl Brief {
    pub(in crate::daemon) fn append(&self, prompt: &mut String) {
        if self.current.generation == 0 && self.submission.is_none() {
            return;
        }
        prompt.push_str("\n\nFormation decision context\n");
        if let Some((id, summary)) = &self.original {
            let _ = writeln!(prompt, "- Original assignment #{id}: {summary}");
        }
        if let Some((id, basis)) = &self.submission {
            let declared = basis
                .as_ref()
                .map(|item| item.declared.as_slice())
                .unwrap_or_default();
            let _ = write!(prompt, "- Declared submission basis for #{id}:");
            if declared.is_empty() {
                prompt.push_str(" none declared\n");
            } else {
                for reference in declared {
                    let _ = write!(prompt, " [[material:{reference}]]");
                }
                prompt.push('\n');
            }
            let _ = write!(prompt, "- Common decision at submission:");
            match basis {
                Some(item) => {
                    reference(prompt, item.current.as_deref());
                    if item.changed(&self.current) {
                        prompt.push_str("- The common decision changed since submission.\n");
                    }
                }
                None => prompt.push_str(" no snapshot recorded\n"),
            }
            if Basis::matches(&self.current, declared) == Some(false) {
                prompt.push_str("- The declared basis lacks the current common decision revision. Assess the difference against the task and artifact.\n");
            }
        }
        let _ = write!(prompt, "- Current common decision:");
        reference(prompt, self.current.reference.as_deref());
        prompt.push_str("Read fixed references with material read. Apply the current decision to the stated task and keep historical references as evidence.");
        if self.author {
            let _ = write!(
                prompt,
                " Before a shared write or submission, refresh with `material decision show --formation {}`. Declare the fixed material revisions you used with repeatable `--basis NAME@REV` on obligation submit.",
                self.formation
            );
        }
    }
}

pub(super) fn reference(prompt: &mut String, reference: Option<&str>) {
    match reference {
        Some(reference) => {
            let _ = writeln!(prompt, " [[material:{reference}]]");
        }
        None => prompt.push_str(" none designated\n"),
    }
}
