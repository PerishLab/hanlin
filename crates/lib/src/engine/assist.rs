use super::{Request, missing, reserved};
mod reply;

pub(crate) use reply::{Recipient, handoff};

use crate::board::Task;
use crate::error::{Class, Fault, Outcome};
use crate::model::{Binding, Dispatch, Duty, Lifecycle, OBSERVER, Obligation, State, Tier};
use crate::store::Store;
use std::path::PathBuf;

struct Holder {
    name: String,
    role: String,
    current: Option<u64>,
    item: Binding,
}

impl Holder {
    fn find(name: &str, slot: &crate::model::Seat, binding: u64) -> Option<Self> {
        let item = slot.history.iter().find(|b| b.id == binding)?.clone();
        Some(Self {
            name: name.to_owned(),
            role: slot.role.clone(),
            current: slot.current,
            item,
        })
    }

    fn qualified(&self) -> bool {
        self.author() && self.live() && self.heavy()
    }

    fn author(&self) -> bool {
        self.role == "author"
            && self.item.role == "author"
            && self.item.lifecycle == Lifecycle::Active
    }

    fn live(&self) -> bool {
        self.current == Some(self.item.id) && self.item.depth == 1 && !self.item.survey
    }

    fn heavy(&self) -> bool {
        self.item.snapshot.tier == Tier::Heavy && self.name != OBSERVER
    }
}

fn open(ob: &Obligation) -> bool {
    matches!(ob.state, State::Pending | State::Blocked)
}

fn authoring(ob: &Obligation) -> bool {
    ob.duty == Duty::Implement && open(ob)
}

pub struct Inquiry {
    pub formation: String,
    pub parent: u64,
    pub obligation: Option<u64>,
    pub seat: String,
    pub template: String,
    pub summary: String,
    pub cwd: Option<PathBuf>,
}

impl Store {
    pub fn permit(&mut self, formation: &str, enabled: bool) -> Outcome<bool> {
        self.open(formation)?.assist = enabled;
        Ok(enabled)
    }

    pub fn scout(&mut self, req: Inquiry) -> Outcome<(Binding, Obligation)> {
        let (parent, task) = self.eligible(&req)?;
        let cwd = parent.item.snapshot.cwd.ok_or_else(|| {
            Fault::new(
                Class::Policy,
                "scout requires a working directory on the parent binding",
            )
        })?;
        if req.cwd.as_ref().is_some_and(|requested| *requested != cwd) || !cwd.is_dir() {
            return Err(Fault::new(
                Class::Policy,
                "scout must use the parent binding cwd",
            ));
        }
        self.collaboration(&req.formation, &req.summary)?;
        if reserved(&req.seat) || req.seat == OBSERVER || req.seat == parent.name {
            return Err(Fault::new(Class::Policy, "scout seat is reserved"));
        }
        self.ensure(&req.formation, &req.seat, "scout")?;
        let role = self
            .opened(&req.formation)?
            .seats
            .get(&req.seat)
            .map(|slot| slot.role.clone())
            .ok_or_else(|| missing("seat", &req.seat))?;
        if role != "scout" {
            return Err(Fault::new(Class::Policy, "scout seat is reserved"));
        }
        if self
            .opened(&req.formation)?
            .seats
            .get(&req.seat)
            .is_some_and(|slot| slot.current.is_some())
        {
            return Err(Fault::new(Class::Conflict, "scout seat already occupied"));
        }
        let binding = self.enlist(
            Request {
                formation: req.formation.clone(),
                seat: req.seat.clone(),
                worker: req.seat.clone(),
                role: Some("scout".to_owned()),
                template: req.template,
                tier: Some(Tier::Light),
                pin: None,
                entry: "resident".to_owned(),
                confirmed: None,
                session: None,
                cwd: Some(cwd),
                distinct: false,
            },
            None,
        )?;
        self.stamp(&req.formation, &req.seat, binding.id, req.parent)?;
        let marked = self.marked(&req.formation, &req.seat)?;
        let mut obligation = self.queue(
            Task {
                formation: req.formation,
                seat: req.seat,
                duty: Duty::Decide,
                summary: req.summary,
                post: None,
                artifact: None,
                against: None,
            },
            None,
            Some(Dispatch::Binding(req.parent)),
        )?;
        obligation.investigation = Some(task);
        self.ledger
            .obligations
            .insert(obligation.id, obligation.clone());
        Ok((marked, obligation))
    }

    pub fn adopt(&mut self, formation: &str, seat: &str) -> Outcome<Binding> {
        if !self.waiting(formation, seat) {
            return Err(Fault::new(
                Class::Policy,
                "takeover requires an unsettled scout",
            ));
        }
        let slot = self.slot(formation, seat)?;
        let cur = slot
            .current
            .ok_or_else(|| Fault::new(Class::Conflict, "takeover requires a scout binding"))?;
        let item = slot
            .history
            .iter_mut()
            .find(|b| b.id == cur)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown binding"))?;
        if !item.survey || item.depth != 2 || item.lifecycle != Lifecycle::Active {
            return Err(Fault::new(
                Class::Policy,
                "takeover requires a scout binding",
            ));
        }
        item.sponsor = None;
        Ok(item.clone())
    }

    pub(crate) fn gather(&mut self, formation: &str, parent: u64) -> Outcome<()> {
        let names = self.sponsored(formation, Some(parent));
        for name in names {
            self.revoke(formation, &name)?;
        }
        Ok(())
    }

    pub(crate) fn reap(&mut self, formation: &str) -> Outcome<()> {
        let names = self.sponsored(formation, None);
        for name in names {
            self.revoke(formation, &name)?;
        }
        Ok(())
    }

    pub(crate) fn noted(&self, formation: &str, binding: u64) -> bool {
        self.binding(formation, binding)
            .is_some_and(|item| item.survey)
    }

    pub(crate) fn owner(&self, formation: &str, binding: u64) -> Option<String> {
        let form = self.ledger.formations.get(formation)?;
        form.seats.iter().find_map(|(name, slot)| {
            slot.history
                .iter()
                .any(|item| item.id == binding)
                .then(|| name.clone())
        })
    }

    fn eligible(&self, req: &Inquiry) -> Outcome<(Holder, u64)> {
        let form = self.opened(&req.formation)?;
        if !form.assist {
            return Err(Fault::new(Class::Policy, "assist is disabled"));
        }
        let parent = form
            .seats
            .iter()
            .find_map(|(name, slot)| Holder::find(name, slot, req.parent))
            .ok_or_else(|| Fault::new(Class::Policy, "assist requires an active heavy author"))?;
        if !parent.qualified() {
            return Err(Fault::new(
                Class::Policy,
                "assist requires an active heavy author",
            ));
        }
        let mut tasks =
            self.ledger.obligations.values().filter(|ob| {
                ob.formation == req.formation && ob.seat == parent.name && authoring(ob)
            });
        let task = if let Some(id) = req.obligation {
            tasks.find(|ob| ob.id == id)
        } else {
            let first = tasks.next();
            if tasks.next().is_some() {
                return Err(Fault::new(
                    Class::Policy,
                    "multiple open author obligations; select --parent-obligation",
                ));
            }
            first
        }
        .ok_or_else(|| {
            Fault::new(
                Class::Policy,
                "assist requires an open Implement on the active heavy author seat",
            )
        })?;
        let count = self
            .sponsored(&req.formation, Some(req.parent))
            .iter()
            .filter(|seat| self.waiting(&req.formation, seat))
            .count();
        if count >= 2 {
            return Err(Fault::new(Class::Policy, "assist allows two light scouts"));
        }
        Ok((parent, task.id))
    }

    fn waiting(&self, formation: &str, seat: &str) -> bool {
        self.ledger
            .obligations
            .values()
            .any(|ob| ob.formation == formation && ob.seat == *seat && open(ob))
    }

    fn sponsored(&self, formation: &str, parent: Option<u64>) -> Vec<String> {
        let Some(form) = self.ledger.formations.get(formation) else {
            return Vec::new();
        };
        form.seats
            .iter()
            .filter_map(|(name, slot)| {
                let cur = slot.current?;
                let item = slot.history.iter().find(|b| b.id == cur)?;
                let live =
                    item.survey && matches!(item.lifecycle, Lifecycle::Active | Lifecycle::Stale);
                let matched = parent.is_none_or(|id| item.sponsor == Some(id));
                (live && matched).then(|| name.clone())
            })
            .collect()
    }

    fn stamp(&mut self, formation: &str, seat: &str, id: u64, sponsor: u64) -> Outcome<()> {
        let slot = self.slot(formation, seat)?;
        let item = slot
            .history
            .iter_mut()
            .find(|b| b.id == id)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown binding"))?;
        item.depth = 2;
        item.survey = true;
        item.sponsor = Some(sponsor);
        Ok(())
    }

    fn marked(&self, formation: &str, seat: &str) -> Outcome<Binding> {
        let form = self.opened(formation)?;
        let slot = form.seats.get(seat).ok_or_else(|| missing("seat", seat))?;
        let cur = slot
            .current
            .ok_or_else(|| Fault::new(Class::Missing, "unknown binding"))?;
        slot.history
            .iter()
            .find(|b| b.id == cur)
            .cloned()
            .ok_or_else(|| Fault::new(Class::Missing, "unknown binding"))
    }

    fn binding(&self, formation: &str, id: u64) -> Option<&Binding> {
        let form = self.ledger.formations.get(formation)?;
        form.seats
            .values()
            .find_map(|slot| slot.history.iter().find(|item| item.id == id))
    }

    pub(super) fn cancel(&mut self, formation: &str, seat: &str) {
        for ob in self.ledger.obligations.values_mut() {
            if ob.formation == formation
                && ob.seat == seat
                && matches!(ob.state, State::Pending | State::Blocked | State::Submitted)
            {
                ob.state = State::Canceled;
                ob.verdict = Some("gathered with parent binding".to_owned());
            }
        }
    }
}
