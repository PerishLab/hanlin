use super::Draft;
use crate::error::{Class, Fault, Outcome};
use crate::model::{
    Callback, Change, Escalation, Formation, Obligation, Reminder, State, Status, Watch, epoch,
};
use crate::store::Store;
use std::time::SystemTime;

impl Store {
    pub(crate) fn watch(&mut self, obligation: u64, binding: u64) -> Outcome<u64> {
        let id = self.transition(obligation, Some(binding), Change::Blocked)?;
        let form = &self.ledger.formations[&self.ledger.obligations[&obligation].formation];
        self.ledger
            .watches
            .insert(id, Watch::new(obligation, form.caller.as_ref()));
        Ok(id)
    }

    pub fn acknowledge(&mut self, obligation: u64, block: u64) -> Outcome<Escalation> {
        let ob = self
            .ledger
            .obligations
            .get(&obligation)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?;
        self.opened(&ob.formation)?;
        let conflict = || Fault::new(Class::Conflict, "expected the current block event");
        if !ob.paused(block) {
            return Err(conflict());
        }
        let now =
            epoch(SystemTime::now()).ok_or_else(|| Fault::new(Class::State, "time unavailable"))?;
        let watch = self
            .ledger
            .watches
            .get_mut(&block)
            .filter(|w| w.obligation == obligation)
            .ok_or_else(conflict)?;
        watch.acknowledged.get_or_insert(now);
        let form = &self.ledger.formations[&ob.formation];
        self.ledger
            .escalations(form, self.serving(&ob.formation), Some(now))
            .into_iter()
            .find(|e| e.obligation == obligation && e.current)
            .ok_or_else(conflict)
    }

    pub fn reminders(&mut self, formation: &str, now: SystemTime) -> Outcome<Vec<u64>> {
        let Some(now) = epoch(now) else {
            return Ok(Vec::new());
        };
        let Some(form) = self
            .ledger
            .formations
            .get(formation)
            .filter(|f| f.status == Status::Open)
        else {
            return Ok(Vec::new());
        };
        let due: Vec<_> = self
            .ledger
            .obligations
            .values()
            .filter(|ob| ob.formation == formation && ob.state == State::Blocked)
            .filter_map(|ob| self.due(form, ob, now))
            .collect();
        let mut dispatch = Vec::new();
        for (obligation, block, callback) in due {
            let note = if callback.is_some() {
                " Callback unavailable. Manual follow-up required."
            } else {
                ""
            };
            let post = self.append(Draft {
                formation: formation.to_owned(),
                author: "hanlin".to_owned(),
                binding: None,
                key: self.deduplicate(formation, format!("ob-{obligation}-block-{block}")),
                body: format!("@coordinator Obligation #{obligation}, block #{block} has awaited acknowledgement for at least 5 minutes.{note} Use the owning formation's --home for acknowledgement."),
                mentions: vec!["coordinator".to_owned()],
                reply: false,
            })?;
            let watch = self
                .ledger
                .watches
                .get_mut(&block)
                .ok_or_else(|| Fault::new(Class::State, "missing block event"))?;
            watch.reminder = Some(Reminder {
                post: post.sequence,
                at: now,
                callback: callback.unwrap_or(Callback::Unknown),
                detail: None,
            });
            if callback.is_none() {
                dispatch.push(block);
            }
        }
        Ok(dispatch)
    }

    fn due(
        &self,
        form: &Formation,
        ob: &Obligation,
        now: u64,
    ) -> Option<(u64, u64, Option<Callback>)> {
        let block = ob.latest()?;
        let watch = self.ledger.watches.get(&block)?;
        if watch.obligation != ob.id || watch.acknowledged.is_some() || watch.reminder.is_some() {
            return None;
        }
        let event = self
            .ledger
            .transitions
            .iter()
            .rev()
            .find(|t| t.id == block)?;
        if event.obligation != ob.id || event.change != Change::Blocked || event.at == 0 {
            return None;
        }
        (now.checked_sub(event.at)? >= 300_000).then(|| (ob.id, block, watch.unavailable(form)))
    }

    pub(crate) fn reminded(&self, formation: &str, sequence: u64) -> bool {
        self.ledger.watches.values().any(|w| {
            w.reminder.as_ref().is_some_and(|r| r.post == sequence)
                && self
                    .ledger
                    .obligations
                    .get(&w.obligation)
                    .is_some_and(|ob| ob.formation == formation)
        })
    }
}
