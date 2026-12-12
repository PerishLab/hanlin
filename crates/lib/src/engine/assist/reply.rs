use super::{authoring, open};
use crate::board::Draft;
use crate::error::{Class, Fault, Outcome};
use crate::model::{Dispatch, Duty, Obligation, Post, Tier};
use crate::store::Store;

pub(crate) struct Recipient {
    pub binding: u64,
    pub obligation: Option<u64>,
}

impl Store {
    pub(crate) fn blocking(&self, task: &Obligation) -> bool {
        let Some(form) = self.ledger.formations.get(&task.formation) else {
            return false;
        };
        let Some(id) = form.seats.get(&task.seat).and_then(|slot| slot.current) else {
            return false;
        };
        self.research(&task.formation, id, Some(task.id))
    }

    pub(crate) fn owed(&self, formation: &str, sponsor: u64) -> bool {
        self.research(formation, sponsor, None)
    }

    pub(crate) fn research(&self, formation: &str, sponsor: u64, task: Option<u64>) -> bool {
        self.sponsored(formation, Some(sponsor)).iter().any(|seat| {
            self.ledger
                .obligations
                .values()
                .filter(|ob| ob.formation == formation && ob.seat == *seat && open(ob))
                .any(|ob| task.is_none_or(|id| ob.investigation.is_none_or(|parent| parent == id)))
        })
    }

    pub(crate) fn investigation(&self, ob: &Obligation, binding: u64) -> Outcome<()> {
        let scout = self.binding(&ob.formation, binding).ok_or_else(denied)?;
        let Some(Dispatch::Binding(dispatcher)) = ob.dispatcher else {
            return Err(denied());
        };
        let qualified = scout.survey && scout.depth == 2 && scout.snapshot.tier == Tier::Light;
        if !qualified
            || ob.duty != Duty::Decide
            || scout.sponsor.is_some_and(|parent| parent != dispatcher)
        {
            return Err(denied());
        }
        self.verify(&ob.formation, &ob.seat, binding)?;
        if let Some(parent) = scout.sponsor {
            let seat = self.owner(&ob.formation, parent).ok_or_else(denied)?;
            self.verify(&ob.formation, &seat, parent)?;
            if let Some(id) = ob.investigation
                && !self.ledger.obligations.get(&id).is_some_and(|task| {
                    task.formation == ob.formation && task.seat == seat && authoring(task)
                })
            {
                return Err(denied());
            }
        }
        Ok(())
    }

    pub(crate) fn recipient(&self, post: &Post) -> Option<Recipient> {
        let id = post.key.strip_prefix("scout-")?.parse::<u64>().ok()?;
        let task = self.ledger.obligations.get(&id)?;
        if task.formation != post.formation || task.post != Some(post.sequence) {
            return None;
        }
        let scout = self.binding(&post.formation, post.binding?)?;
        scout.survey.then_some(Recipient {
            binding: scout.sponsor?,
            obligation: task.investigation,
        })
    }
}

fn denied() -> Fault {
    Fault::new(
        Class::Policy,
        "scout requires its delegated investigation and a current binding",
    )
}

pub(crate) fn handoff(store: &mut Store, ob: &Obligation, binding: u64) -> Outcome<u64> {
    let sponsor = store
        .binding(&ob.formation, binding)
        .and_then(|item| item.sponsor);
    let seat = if let Some(sponsor) = sponsor {
        store
            .owner(&ob.formation, sponsor)
            .ok_or_else(|| Fault::new(Class::Conflict, "scout parent binding is gone"))?
    } else {
        "coordinator".to_owned()
    };
    let recipient = sponsor.and(ob.investigation);
    let key = format!("scout-{}", ob.id);
    if store.published(&ob.formation, &key) {
        return Err(Fault::new(
            Class::Conflict,
            "scout evidence post key already used",
        ));
    }
    let post = store.address(
        Draft {
            formation: ob.formation.clone(),
            author: ob.seat.clone(),
            binding: Some(binding),
            key,
            body: ob.artifact.clone().unwrap_or_default(),
            mentions: vec![seat.clone()],
            reply: false,
        },
        recipient,
    )?;
    if sponsor.is_some() && recipient.is_none() {
        let mut tasks = store.ledger.obligations.values_mut().filter(|parent| {
            parent.formation == ob.formation && parent.seat == seat && authoring(parent)
        });
        if let Some(parent) = tasks.next()
            && tasks.next().is_none()
        {
            parent.resume = Some(post.sequence);
        }
    }
    Ok(post.sequence)
}
