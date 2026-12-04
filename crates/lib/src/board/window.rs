use super::Draft;
use crate::error::Outcome;
use crate::model::{Duty, Obligation, State, Status};
use crate::store::Store;
use std::time::SystemTime;

impl Store {
    pub fn overdue(&mut self, formation: &str, now: SystemTime) -> Outcome<()> {
        if self
            .ledger
            .formations
            .get(formation)
            .is_none_or(|form| form.status != Status::Open)
        {
            return Ok(());
        }
        let due: Vec<_> = self
            .ledger
            .obligations
            .values()
            .filter(|ob| ob.formation == formation)
            .filter_map(|ob| ob.reminder(now).map(|body| (ob.id, body)))
            .collect();
        for (id, body) in due {
            let post = self.publish(Draft {
                formation: formation.to_owned(),
                author: "hanlin".to_owned(),
                binding: None,
                key: self.deduplicate(formation, format!("ob-{id}-overdue")),
                body,
                mentions: vec!["coordinator".to_owned()],
                reply: false,
            })?;
            if let Some(timing) = self
                .ledger
                .obligations
                .get_mut(&id)
                .and_then(|ob| ob.timing.as_mut())
            {
                timing.notice = Some(post.sequence);
            }
        }
        Ok(())
    }
}

impl Obligation {
    fn reminder(&self, now: SystemTime) -> Option<String> {
        let reviewing = self.duty == Duty::Verify && self.state == State::Submitted;
        if self.state != State::Pending && !reviewing {
            return None;
        }
        let timing = self.timing?;
        let elapsed = timing.elapsed(now)?;
        Some(format!(
            "Delivery window reached for seat `{}`, obligation #{}. Expected {} min, elapsed {elapsed} s since started.",
            self.seat,
            self.id,
            timing.window.minutes(),
        ))
    }
}
