use super::authoring;
use crate::board::Draft;
use crate::error::{Class, Fault, Outcome};
use crate::model::{Dispatch, Duty, Obligation, Post, Tier};
use crate::store::Store;

impl Store {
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
        }
        Ok(())
    }

    pub(crate) fn recipient(&self, post: &Post) -> Option<u64> {
        let id = post.key.strip_prefix("scout-")?.parse::<u64>().ok()?;
        let task = self.ledger.obligations.get(&id)?;
        if task.formation != post.formation || task.post != Some(post.sequence) {
            return None;
        }
        let scout = self.binding(&post.formation, post.binding?)?;
        scout.survey.then_some(scout.sponsor).flatten()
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
    let post = store.append(Draft {
        formation: ob.formation.clone(),
        author: ob.seat.clone(),
        binding: Some(binding),
        key: format!("scout-{}", ob.id),
        body: ob.artifact.clone().unwrap_or_default(),
        mentions: vec![seat.clone()],
        reply: false,
    })?;
    if sponsor.is_some()
        && let Some(parent) = store.ledger.obligations.values_mut().find(|parent| {
            parent.formation == ob.formation && parent.seat == seat && authoring(parent)
        })
    {
        parent.resume = Some(post.sequence);
    }
    Ok(post.sequence)
}
