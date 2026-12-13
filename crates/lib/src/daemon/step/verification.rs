use crate::board::Task;
use crate::engine::reviewer;
use crate::error::{Fault, Outcome};
use crate::model::{Activity, Duty, Formation, Lifecycle, Obligation, Post, State};
use crate::store::Store;
use std::collections::BTreeSet;

pub fn promote(store: &mut Store, formation: &str) -> Outcome<()> {
    lift(store, formation).map_err(|(_, err)| err)
}

pub fn lift(store: &mut Store, formation: &str) -> Result<(), (String, Fault)> {
    let ready: Vec<_> = ready(store, formation)
        .into_iter()
        .map(|(seat, ob)| (seat.to_owned(), ob.clone()))
        .collect();
    for (vseat, sub) in ready {
        let post = evidence(&store.ledger.posts, formation, &sub);
        let err = store.enqueue(
            Task {
                formation: formation.to_owned(),
                seat: vseat.clone(),
                duty: Duty::Verify,
                summary: format!(
                    "Independently verify obligation #{} ({})",
                    sub.id, sub.summary
                ),
                post,
                artifact: sub.artifact,
                against: Some(sub.id),
            },
            None,
        );
        if let Err(err) = err {
            return Err((vseat, err));
        }
    }
    Ok(())
}

fn evidence(posts: &[Post], formation: &str, sub: &Obligation) -> Option<u64> {
    posts
        .iter()
        .filter(|p| p.formation == formation && p.author == sub.seat && p.id >= sub.id)
        .map(|p| p.sequence)
        .max()
        .or(sub.post)
}

pub(in crate::daemon) fn readyvseats(store: &Store, formation: &str) -> Vec<String> {
    ready(store, formation)
        .into_iter()
        .map(|(seat, _)| seat.to_owned())
        .collect()
}

fn ready<'a>(store: &'a Store, formation: &str) -> Vec<(&'a str, &'a Obligation)> {
    let Some(form) = store.ledger.formations.get(formation) else {
        return Vec::new();
    };
    let mut occupied: BTreeSet<&str> = store
        .ledger
        .obligations
        .values()
        .filter(|ob| {
            ob.formation == formation
                && ob.duty == Duty::Verify
                && matches!(ob.state, State::Pending | State::Blocked)
        })
        .map(|ob| ob.seat.as_str())
        .collect();
    store
        .ledger
        .obligations
        .values()
        .filter(|ob| promotable(ob, formation, store))
        .filter_map(|ob| {
            let seat = reviewer(form, ob)?;
            (!delayed(form, store.ledger.obligations.values(), seat)
                && !busy(&form.seats[seat])
                && occupied.insert(seat))
            .then_some((seat, ob))
        })
        .collect()
}

fn busy(slot: &crate::model::Seat) -> bool {
    slot.history.iter().any(|binding| {
        let current = Some(binding.id) == slot.current && binding.lifecycle == Lifecycle::Active;
        current && (binding.activity != Activity::Idle || !binding.outstanding.is_empty())
    })
}

fn delayed<'a>(
    form: &Formation,
    mut obligations: impl Iterator<Item = &'a Obligation>,
    vseat: &str,
) -> bool {
    obligations.any(|o| {
        if o.formation != form.id || o.duty == Duty::Verify {
            return false;
        }
        o.state == State::Pending && reviewer(form, o) == Some(vseat)
    })
}

fn promotable(ob: &Obligation, formation: &str, store: &Store) -> bool {
    if ob.formation != formation || ob.state != State::Submitted {
        return false;
    }
    if !matches!(ob.duty, Duty::Implement | Duty::Repair) {
        return false;
    }
    !store
        .ledger
        .obligations
        .values()
        .any(|other| other.against == Some(ob.id))
}
