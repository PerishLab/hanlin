use crate::error::{Class, Fault, Outcome};
use crate::model::{
    Activity, Binding, Duty, Formation, Lifecycle, Obligation, Seat, Snapshot, State, Status,
    Vendor,
};
use crate::store::Store;
use crate::template::pick;
use std::collections::BTreeMap;

pub struct Assign {
    pub formation: String,
    pub seat: String,
    pub worker: String,
    pub role: Option<String>,
    pub template: String,
    pub pin: Option<(Vendor, String)>,
    pub entry: String,
    pub confirmed: Option<String>,
    pub session: Option<String>,
}

pub struct Link {
    pub formation: String,
    pub seat: String,
    pub binding: u64,
    pub session: String,
    pub confirmed: Option<String>,
}

impl Store {
    pub fn create(
        &mut self,
        id: &str,
        goal: &str,
        specs: Vec<(String, String)>,
    ) -> Outcome<Formation> {
        if id.trim().is_empty() || goal.trim().is_empty() {
            return Err(Fault::new(Class::Input, "formation id and goal required"));
        }
        if self.ledger.formations.contains_key(id) {
            return Err(Fault::new(
                Class::Conflict,
                format!("formation exists: {id}"),
            ));
        }
        let mut seats = BTreeMap::new();
        for (name, role) in specs {
            if name.trim().is_empty() || role.trim().is_empty() {
                return Err(Fault::new(Class::Input, "seat name and role required"));
            }
            seats.insert(
                name.clone(),
                Seat {
                    name,
                    role,
                    current: None,
                    history: Vec::new(),
                },
            );
        }
        let formation = Formation {
            id: id.to_owned(),
            goal: goal.to_owned(),
            status: Status::Open,
            sequence: 0,
            seats,
        };
        self.ledger
            .formations
            .insert(id.to_owned(), formation.clone());
        Ok(formation)
    }

    pub fn close(&mut self, formation: &str) -> Outcome<Formation> {
        let open = self
            .ledger
            .obligations
            .values()
            .any(|ob| ob.formation == formation && unset(&ob.state));
        if open {
            return Err(Fault::new(
                Class::Policy,
                "unresolved obligations block close",
            ));
        }
        let item =
            self.ledger.formations.get_mut(formation).ok_or_else(|| {
                Fault::new(Class::Missing, format!("unknown formation: {formation}"))
            })?;
        item.status = Status::Closed;
        Ok(item.clone())
    }

    pub fn ensure(&mut self, formation: &str, name: &str, role: &str) -> Outcome<()> {
        if name.trim().is_empty() || role.trim().is_empty() {
            return Err(Fault::new(Class::Input, "seat name and role required"));
        }
        let form =
            self.ledger.formations.get_mut(formation).ok_or_else(|| {
                Fault::new(Class::Missing, format!("unknown formation: {formation}"))
            })?;
        if form.status == Status::Closed {
            return Err(Fault::new(
                Class::Policy,
                format!("formation is closed: {formation}"),
            ));
        }
        form.seats.entry(name.to_owned()).or_insert_with(|| Seat {
            name: name.to_owned(),
            role: role.to_owned(),
            current: None,
            history: Vec::new(),
        });
        Ok(())
    }

    pub fn bind(&mut self, req: Assign) -> Outcome<Binding> {
        self.guard(&req.formation, &req.seat, &req.worker)?;
        let avoid = self.contrast(&req.formation, &req.seat);
        let snapshot = self.select(&req, avoid)?;
        let id = self.allocate();
        let slot = self.slot(&req.formation, &req.seat)?;
        if let Some(cur) = slot.current
            && let Some(existing) = slot.history.iter().find(|b| b.id == cur)
        {
            if same(existing, &req) {
                return Ok(existing.clone());
            }
            return Err(Fault::new(Class::Conflict, "seat already occupied"));
        }
        let role = req.role.unwrap_or_else(|| slot.role.clone());
        let binding = Binding {
            id,
            worker: req.worker,
            role,
            session: req.session,
            lifecycle: Lifecycle::Active,
            activity: Activity::Idle,
            snapshot,
        };
        slot.current = Some(id);
        slot.history.push(binding.clone());
        Ok(binding)
    }

    pub fn link(&mut self, info: Link) -> Outcome<Binding> {
        let slot = self.slot(&info.formation, &info.seat)?;
        if slot.current != Some(info.binding) {
            return Err(Fault::new(Class::Conflict, "binding is not active holder"));
        }
        let entry = slot
            .history
            .iter_mut()
            .find(|b| b.id == info.binding)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown binding"))?;
        entry.session = Some(info.session);
        if info.confirmed.is_some() {
            entry.snapshot.confirmed = info.confirmed;
        }
        Ok(entry.clone())
    }

    pub fn release(&mut self, formation: &str, seat: &str, binding: u64) -> Outcome<Binding> {
        let slot = self.slot(formation, seat)?;
        if slot.current != Some(binding) {
            return Err(Fault::new(Class::Conflict, "binding is not active holder"));
        }
        slot.current = None;
        let entry = slot
            .history
            .iter_mut()
            .find(|b| b.id == binding)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown binding"))?;
        entry.lifecycle = Lifecycle::Released;
        entry.activity = Activity::Idle;
        Ok(entry.clone())
    }

    pub fn stale(&mut self, formation: &str, seat: &str, binding: u64) -> Outcome<Binding> {
        let slot = self.slot(formation, seat)?;
        if slot.current != Some(binding) {
            return Err(Fault::new(Class::Conflict, "binding is not active holder"));
        }
        let entry = slot
            .history
            .iter_mut()
            .find(|b| b.id == binding)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown binding"))?;
        entry.lifecycle = Lifecycle::Stale;
        entry.activity = Activity::Unknown;
        Ok(entry.clone())
    }

    pub fn revoke(&mut self, formation: &str, seat: &str) -> Outcome<Option<Binding>> {
        let slot = self.slot(formation, seat)?;
        let Some(cur) = slot.current.take() else {
            return Ok(None);
        };
        let entry = slot
            .history
            .iter_mut()
            .find(|b| b.id == cur)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown binding"))?;
        entry.lifecycle = Lifecycle::Revoked;
        entry.activity = Activity::Unknown;
        Ok(Some(entry.clone()))
    }

    fn guard(&self, formation: &str, seat: &str, worker: &str) -> Outcome<()> {
        for ob in self.ledger.obligations.values() {
            if let Some(target) = pending(ob, formation, seat)
                && let Some(origin) = self.ledger.obligations.get(&target)
                && origin.worker.as_deref() == Some(worker)
            {
                return Err(Fault::new(
                    Class::Policy,
                    "worker cannot verify own artifact",
                ));
            }
        }
        Ok(())
    }

    fn contrast(&self, formation: &str, seat: &str) -> Option<Vendor> {
        for ob in self.ledger.obligations.values() {
            if let Some(target) = pending(ob, formation, seat)
                && let Some(origin) = self.ledger.obligations.get(&target)
                && let Some(bid) = origin.author
            {
                return self.vendor(formation, bid);
            }
        }
        None
    }

    fn vendor(&self, formation: &str, binding: u64) -> Option<Vendor> {
        let form = self.ledger.formations.get(formation)?;
        form.seats
            .values()
            .flat_map(|s| s.history.iter())
            .find(|b| b.id == binding)
            .map(|b| b.snapshot.vendor)
    }

    fn select(&mut self, req: &Assign, avoid: Option<Vendor>) -> Outcome<Snapshot> {
        let tpl = self
            .ledger
            .templates
            .get_mut(&req.template)
            .ok_or_else(|| {
                Fault::new(
                    Class::Missing,
                    format!("unknown template: {}", req.template),
                )
            })?;
        let (vendor, model) = match &req.pin {
            Some((v, m)) => (*v, m.clone()),
            None => pick(tpl, avoid)?,
        };
        Ok(Snapshot {
            template: req.template.clone(),
            vendor,
            model,
            entry: req.entry.clone(),
            confirmed: req.confirmed.clone(),
        })
    }

    pub(crate) fn slot(&mut self, formation: &str, seat: &str) -> Outcome<&mut Seat> {
        let form =
            self.ledger.formations.get_mut(formation).ok_or_else(|| {
                Fault::new(Class::Missing, format!("unknown formation: {formation}"))
            })?;
        form.seats
            .get_mut(seat)
            .ok_or_else(|| Fault::new(Class::Missing, format!("unknown seat: {seat}")))
    }
}

fn unset(state: &State) -> bool {
    matches!(state, State::Pending | State::Submitted)
}

fn same(existing: &Binding, req: &Assign) -> bool {
    if existing.lifecycle != Lifecycle::Active {
        return false;
    }
    existing.worker == req.worker && existing.session == req.session
}

fn pending(ob: &Obligation, formation: &str, seat: &str) -> Option<u64> {
    if ob.formation != formation || ob.seat != seat {
        return None;
    }
    if ob.duty == Duty::Verify && ob.state == State::Pending {
        return ob.against;
    }
    None
}
