use super::super::scope::owner;
use super::Quality;
use crate::model::{Change, Dispatch, Duty, Ledger, Obligation, Route, State};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Counts {
    pub settled: u64,
    pub approved: u64,
    pub rejected: u64,
    #[serde(rename = "first_pass")]
    pub clean: u64,
    pub repairs: u64,
    pub independent: u64,
}

pub(super) struct Sample {
    pub approved: bool,
    pub clean: bool,
    pub repairs: u64,
}

pub(super) struct Evidence<'a> {
    pub book: &'a Ledger,
    direct: BTreeSet<u64>,
    reviews: BTreeMap<u64, Vec<&'a Obligation>>,
}

impl<'a> Evidence<'a> {
    pub(super) fn new(book: &'a Ledger) -> Self {
        let mut direct = BTreeSet::new();
        for event in &book.transitions {
            if matches!(
                event.change,
                Change::Approved { .. } | Change::Rejected { .. }
            ) {
                direct.insert(event.obligation);
            }
        }
        let mut reviews = BTreeMap::<_, Vec<_>>::new();
        for ob in book.obligations.values() {
            if ob.duty == Duty::Verify
                && let Some(id) = ob.against
                && book
                    .obligations
                    .get(&id)
                    .is_some_and(|target| target.formation == ob.formation)
            {
                reviews.entry(id).or_default().push(ob);
            }
        }
        Self {
            book,
            direct,
            reviews,
        }
    }

    pub(super) fn group(&self, quality: &mut Quality, attempts: &[&Obligation], sample: Sample) {
        let configuration = bucket(attempts.iter().map(|ob| match ob.verification {
            Some(Route::Automatic { .. }) => "automatic",
            Some(Route::Manual) => "manual",
            None => "unknown",
        }));
        let mut independent = true;
        let path = bucket(attempts.iter().map(|ob| {
            let (path, verified) = self.review(ob);
            independent &= verified;
            path
        }));
        for counts in [
            quality.configurations.entry(configuration).or_default(),
            quality.paths.entry(path).or_default(),
        ] {
            counts.settled += 1;
            counts.approved += u64::from(sample.approved);
            counts.rejected += u64::from(!sample.approved);
            counts.clean += u64::from(sample.clean);
            counts.repairs += sample.repairs;
            counts.independent += u64::from(independent);
        }
    }

    fn review(&self, ob: &Obligation) -> (&'static str, bool) {
        let direct = self.direct.contains(&ob.id);
        let Some(reviews) = self.reviews.get(&ob.id) else {
            return (if direct { "direct" } else { "unknown" }, false);
        };
        let [review] = reviews.as_slice() else {
            return ("unknown", false);
        };
        let state = if review.rejection.is_some() {
            State::Rejected
        } else {
            review.state
        };
        if direct || state != ob.state || !matches!(state, State::Approved | State::Rejected) {
            return ("unknown", false);
        }
        let path = match review.dispatcher {
            Some(Dispatch::Promotion) => "automatic",
            Some(Dispatch::Coordinator | Dispatch::Binding(_)) => "manual",
            None => "unknown",
        };
        (path, self.independent(ob, review))
    }

    fn independent(&self, ob: &Obligation, review: &Obligation) -> bool {
        let Some(author) = owner(self.book, ob) else {
            return false;
        };
        let Some(judge) = owner(self.book, review) else {
            return false;
        };
        if judge.role != "verifier" || ob.seat == review.seat || author.id == judge.id {
            return false;
        }
        author.worker != judge.worker
            && review
                .artifact
                .as_ref()
                .is_none_or(|artifact| Some(artifact) == ob.artifact.as_ref())
    }
}

fn bucket(labels: impl Iterator<Item = &'static str>) -> &'static str {
    labels
        .reduce(|a, b| match (a, b) {
            ("unknown", _) | (_, "unknown") => "unknown",
            _ if a == b => a,
            _ => "mixed",
        })
        .unwrap_or("unknown")
}
