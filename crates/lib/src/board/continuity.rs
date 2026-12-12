use super::{Task, evaluation::original};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Continuation, Duty, Ledger, Obligation, State, Window};
use crate::store::Store;
use std::collections::{BTreeMap, BTreeSet};

impl Store {
    pub fn continuation(
        &mut self,
        task: Task,
        window: Option<Window>,
        link: Continuation,
    ) -> Outcome<Obligation> {
        if task.duty != Duty::Implement || task.against.is_some() {
            return Err(Fault::new(
                Class::Input,
                "a continuation requires Implement without --against",
            ));
        }
        let form = self.opened(&task.formation)?;
        if form
            .seats
            .get(&task.seat)
            .is_none_or(|seat| seat.role != "author")
        {
            return Err(Fault::new(
                Class::Policy,
                "a continuation requires an author seat",
            ));
        }
        let reason = link.reason.trim();
        if reason.is_empty() {
            return Err(Fault::new(Class::Input, "continuation reason required"));
        }
        self.collaboration(&task.formation, reason)?;
        let target = self.origin(&task.formation, link.predecessor)?;
        if !matches!(target.duty, Duty::Implement | Duty::Repair)
            || !matches!(target.state, State::Approved | State::Rejected)
        {
            return Err(unsettled());
        }
        self.writable(&task.formation, target.id)?;
        let step = stage(&self.ledger, target);
        if step.duty != Duty::Implement || original(&self.ledger, step).duty != Duty::Implement {
            return Err(Fault::new(
                Class::Policy,
                "continuation requires an original implementation",
            ));
        }
        let members: Vec<_> = self
            .ledger
            .obligations
            .values()
            .filter(|ob| ob.formation == task.formation && stage(&self.ledger, ob).id == step.id)
            .collect();
        let (leaves, _) = deliveries(step, &members);
        let open = members.iter().any(|item| {
            matches!(
                item.state,
                State::Pending | State::Blocked | State::Submitted
            )
        });
        if leaves.len() != 1 || open {
            return Err(unsettled());
        }
        let terminal = leaves
            .first()
            .and_then(|id| self.ledger.obligations.get(id));
        let Some(terminal) = terminal.filter(|ob| {
            (target.id == step.id || target.id == ob.id)
                && matches!(ob.state, State::Approved | State::Rejected)
        }) else {
            return Err(unsettled());
        };
        let link = Continuation {
            predecessor: terminal.id,
            reason: reason.to_owned(),
        };
        let mut ob = self.schedule(task, window)?;
        ob.continuation = Some(link);
        self.ledger.obligations.insert(ob.id, ob.clone());
        Ok(ob)
    }

    pub(super) fn writable(&self, formation: &str, target: u64) -> Outcome<()> {
        let ob = self.origin(formation, target)?;
        let step = stage(&self.ledger, ob);
        if self
            .ledger
            .obligations
            .values()
            .filter(|item| item.formation == formation)
            .filter_map(|item| item.continuation.as_ref())
            .filter_map(|link| self.ledger.obligations.get(&link.predecessor))
            .any(|prior| stage(&self.ledger, prior).id == step.id)
        {
            return Err(Fault::new(
                Class::Conflict,
                "delivery already has a continuation",
            ));
        }
        Ok(())
    }
}

fn unsettled() -> Fault {
    Fault::new(
        Class::Conflict,
        "continuation requires the latest settled delivery with a unique result",
    )
}

fn stage<'a>(book: &'a Ledger, mut ob: &'a Obligation) -> &'a Obligation {
    while let Some(parent) = ob.against.and_then(|id| book.obligations.get(&id)) {
        if parent.formation != ob.formation || parent.id >= ob.id {
            break;
        }
        ob = parent;
    }
    ob
}

pub(crate) fn deliveries(
    root: &Obligation,
    members: &[&Obligation],
) -> (BTreeSet<u64>, BTreeSet<u64>) {
    let mut owners = BTreeMap::from([(root.id, root.id)]);
    let mut leaves = BTreeSet::from([root.id]);
    let mut attempts = BTreeSet::from([root.id]);
    for ob in members.iter().copied().filter(|ob| ob.id != root.id) {
        let Some(parent) = ob.parent().and_then(|id| owners.get(&id).copied()) else {
            continue;
        };
        if ob.duty == Duty::Verify {
            owners.insert(ob.id, parent);
        } else if ob.duty == Duty::Repair || ob.continuation.is_some() {
            owners.insert(ob.id, ob.id);
            attempts.insert(ob.id);
            leaves.remove(&parent);
            leaves.insert(ob.id);
        }
    }
    (leaves, attempts)
}
