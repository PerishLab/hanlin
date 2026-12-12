use super::scan::{fault, holder};
use crate::error::{Class, Outcome};
use crate::model::{Duty, Obligation, State};
use crate::store::Store;

struct Witness {
    role: String,
    name: String,
    worker: String,
    binding: u64,
    lineage: String,
    distinct: bool,
}

impl Store {
    pub(super) fn invalid(&self, original: &Obligation, substitute: &Obligation) -> Outcome<()> {
        if !matches!(original.state, State::Pending | State::Blocked) {
            return Err(fault(Class::Conflict, "obligation is not a failed review"));
        }
        if !self.ledger.failed(original) {
            return Err(fault(Class::Policy, "obligation is not a failed review"));
        }
        self.approved(substitute)?;
        if !self.ledger.fitted(original, substitute)? {
            return Err(fault(Class::Policy, "work scope differs"));
        }
        let subject = self.ledger.parent(original, "original subject missing")?;
        let other = self
            .ledger
            .parent(substitute, "substitute subject missing")?;
        self.ledger.scope(subject, other)?;
        self.ledger.aligned(original, subject)?;
        self.ledger.aligned(substitute, other)?;
        self.separate(subject, substitute)
    }

    pub(super) fn delivery(&self, original: &Obligation, substitute: &Obligation) -> Outcome<()> {
        if original.state != State::Submitted {
            return Err(fault(
                Class::Conflict,
                "only a submitted delivery can be closed by substitute review",
            ));
        }
        self.ledger.covered(original, substitute)?;
        self.approved(substitute)?;
        let other = self
            .ledger
            .parent(substitute, "substitute subject missing")?;
        self.ledger.scope(original, other)?;
        self.ledger.aligned(substitute, original)?;
        self.separate(original, substitute)
    }

    pub(super) fn answered(&self, original: &Obligation, substitute: &Obligation) -> Outcome<()> {
        if !matches!(original.state, State::Pending | State::Blocked) {
            return Err(fault(Class::Conflict, "obligation already settled"));
        }
        if self.ledger.unsettled(original) {
            return Err(fault(Class::Conflict, "obligation still in flight"));
        }
        if substitute.duty != Duty::Decide || substitute.state != State::Submitted {
            return Err(fault(Class::Policy, "substitute reminder is not answered"));
        }
        if substitute
            .artifact
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty)
        {
            return Err(fault(Class::Input, "substitute answer missing"));
        }
        let author = substitute
            .author
            .ok_or_else(|| fault(Class::Input, "answer binding is not the reminded seat"))?;
        let form = self
            .ledger
            .formations
            .get(&substitute.formation)
            .ok_or_else(|| fault(Class::Missing, "unknown formation"))?;
        let (seat, _) = holder(form, author)
            .ok_or_else(|| fault(Class::Input, "answer binding is not the reminded seat"))?;
        if seat.name != substitute.seat {
            return Err(fault(
                Class::Policy,
                "answer binding is not the reminded seat",
            ));
        }
        if self.ledger.asked(original)? != self.ledger.asked(substitute)? {
            return Err(fault(Class::Policy, "reminder subject differs"));
        }
        Ok(())
    }

    fn approved(&self, substitute: &Obligation) -> Outcome<()> {
        if substitute.duty != Duty::Verify {
            return Err(fault(Class::Policy, "substitute is not a review"));
        }
        if substitute.state != State::Approved {
            return Err(fault(Class::Policy, "substitute review is not approved"));
        }
        if substitute
            .verdict
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty)
        {
            return Err(fault(Class::Input, "substitute verdict missing"));
        }
        Ok(())
    }

    fn separate(&self, subject: &Obligation, review: &Obligation) -> Outcome<()> {
        let witness = self.witness(review)?;
        if witness.role != "verifier"
            || (review.formation == subject.formation && witness.name == subject.seat)
        {
            return Err(fault(
                Class::Policy,
                "substitute seat is not an independent verifier",
            ));
        }
        if subject.worker.as_deref() == Some(witness.worker.as_str())
            || (review.formation == subject.formation && subject.author == Some(witness.binding))
        {
            return Err(fault(
                Class::Policy,
                "substitute verifier matches artifact author",
            ));
        }
        let strict = self
            .ledger
            .formations
            .get(&subject.formation)
            .is_some_and(|item| item.distinct);
        if !(strict || witness.distinct) {
            return Ok(());
        }
        let author = subject
            .author
            .ok_or_else(|| fault(Class::Input, "author lineage missing under distinct policy"))?;
        let left = self
            .lineage(&subject.formation, author)
            .ok_or_else(|| fault(Class::Input, "author lineage missing under distinct policy"))?;
        if left == witness.lineage {
            return Err(fault(
                Class::Policy,
                "verifier lineage matches artifact author",
            ));
        }
        Ok(())
    }

    fn witness(&self, review: &Obligation) -> Outcome<Witness> {
        let judged = review
            .judged
            .ok_or_else(|| fault(Class::Input, "substitute verdict has no verifier binding"))?;
        let form = self
            .ledger
            .formations
            .get(&review.formation)
            .ok_or_else(|| fault(Class::Missing, "unknown formation"))?;
        let (seat, binding) = holder(form, judged)
            .ok_or_else(|| fault(Class::Input, "substitute verdict has no verifier binding"))?;
        Ok(Witness {
            role: seat.role.clone(),
            name: seat.name.clone(),
            worker: binding.worker.clone(),
            binding: binding.id,
            lineage: binding.snapshot.lineage(),
            distinct: form.distinct,
        })
    }
}
