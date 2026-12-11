use super::Draft;
use crate::engine::{observer, observer::reservation};
use crate::error::Outcome;
use crate::model::OBSERVER;
use crate::store::Store;

impl Store {
    pub(super) fn reminder(&self, draft: &Draft) -> Outcome<()> {
        let Some(form) = self.ledger.formations.get(&draft.formation) else {
            return Ok(());
        };
        if draft.author != OBSERVER && !form.seats.get(&draft.author).is_some_and(observer) {
            return Ok(());
        }
        self.opened(&draft.formation)?;
        let binding = draft.binding.ok_or_else(reservation)?;
        self.verify(&draft.formation, &draft.author, binding)?;
        let config = &form.observer;
        let allowed = !draft.reply && draft.mentions == ["coordinator"];
        let expected = config.wake.map(key);
        if allowed && config.flight == Some(binding) && expected.as_ref() == Some(&draft.key) {
            return Ok(());
        }
        Err(reservation())
    }
}

pub(crate) fn key(wake: u64) -> String {
    format!("observer-{wake}")
}
