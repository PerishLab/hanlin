pub mod assist;
pub(crate) mod distinct;
mod guard;
pub(crate) mod observer;
pub(crate) mod profile;
pub(crate) mod quota;
mod reassign;
mod seat;
mod supply;
mod verification;

pub use distinct::{designation, paired, reserved, verifier};
pub use verification::{Override, reviewer};

pub use observer::observer;
pub use reassign::Reassign;
pub use supply::Supply;

use crate::error::{Class, Fault, Outcome};
use crate::model::{
    Duty, Formation, Lifecycle, Obligation, Origin, Seat, State, Status, Tier, allowance,
};
use crate::store::Store;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub use crate::model::Pin;

pub struct Request {
    pub formation: String,
    pub seat: String,
    pub worker: String,
    pub role: Option<String>,
    pub template: String,
    pub tier: Option<Tier>,
    pub pin: Option<Pin>,
    pub entry: String,
    pub confirmed: Option<String>,
    pub session: Option<String>,
    pub cwd: Option<PathBuf>,
    pub distinct: bool,
}

pub struct Link {
    pub formation: String,
    pub seat: String,
    pub binding: u64,
    pub session: String,
    pub confirmed: Option<String>,
}

pub struct Profile<'a> {
    pub formation: &'a str,
    pub seat: &'a str,
    pub template: &'a str,
    pub tier: Option<Tier>,
    pub cwd: &'a Path,
}

#[derive(Default)]
pub struct Settings<'a> {
    pub origin: Option<Origin>,
    pub disabled: bool,
    pub after: Option<u64>,
    pub template: Option<&'a str>,
}

impl Store {
    pub fn create(
        &mut self,
        id: &str,
        goal: &str,
        specs: Vec<(String, String)>,
    ) -> Outcome<Formation> {
        self.establish(id, goal, specs, None)
    }

    pub fn establish(
        &mut self,
        id: &str,
        goal: &str,
        specs: Vec<(String, String)>,
        origin: Option<Origin>,
    ) -> Outcome<Formation> {
        self.found(
            id,
            goal,
            specs,
            Settings {
                origin,
                ..Settings::default()
            },
        )
    }

    pub fn found(
        &mut self,
        id: &str,
        goal: &str,
        specs: Vec<(String, String)>,
        settings: Settings<'_>,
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
            observer::ordinary(&name, Some(&role))?;
            if name.trim().is_empty() || role.trim().is_empty() {
                return Err(Fault::new(Class::Input, "seat name and role required"));
            }
            seats.insert(
                name.clone(),
                Seat {
                    name,
                    role,
                    template: None,
                    tier: None,
                    review: None,
                    verification: None,
                    managed: false,
                    vendor: None,
                    pin: None,
                    cwd: None,
                    delivered: BTreeSet::new(),
                    current: None,
                    history: Vec::new(),
                },
            );
        }
        let observer = self.observer(&settings)?;
        let formation = Formation {
            id: id.to_owned(),
            goal: goal.to_owned(),
            status: Status::Open,
            sequence: 0,
            seats,
            caller: None,
            origin: settings.origin,
            distinct: false,
            verification: None,
            repairs: allowance(),
            observer,
            settlement: None,
            assist: false,
            decision: Default::default(),
        };
        self.ledger
            .formations
            .insert(id.to_owned(), formation.clone());
        Ok(formation)
    }

    pub fn setdistinct(&mut self, formation: &str, distinct: bool) -> Outcome<()> {
        let form = self.open(formation)?;
        if distinct {
            form.distinct = true;
        }
        Ok(())
    }

    pub fn limit(&mut self, formation: &str, repairs: usize) -> Outcome<()> {
        let form = self.open(formation)?;
        form.repairs = repairs;
        Ok(())
    }

    pub(crate) fn closable(&mut self, formation: &str) -> Outcome<()> {
        self.reap(formation)?;
        let open = self
            .ledger
            .obligations
            .values()
            .any(|ob| ob.formation == formation && blocks(ob));
        if open {
            return Err(Fault::new(
                Class::Policy,
                "unresolved obligations block close",
            ));
        }
        Ok(())
    }

    pub fn close(&mut self, formation: &str) -> Outcome<Formation> {
        self.closable(formation)?;
        let item = self
            .ledger
            .formations
            .get_mut(formation)
            .ok_or_else(|| missing("formation", formation))?;
        item.status = Status::Closed;
        let closed = item.clone();
        self.sweep(formation);
        Ok(closed)
    }

    pub fn ensure(&mut self, formation: &str, name: &str, role: &str) -> Outcome<()> {
        observer::ordinary(name, Some(role))?;
        self.insert(formation, name, role)
    }

    fn insert(&mut self, formation: &str, name: &str, role: &str) -> Outcome<()> {
        if name.trim().is_empty() || role.trim().is_empty() {
            return Err(Fault::new(Class::Input, "seat name and role required"));
        }
        let form = self.open(formation)?;
        form.seats.entry(name.to_owned()).or_insert_with(|| Seat {
            name: name.to_owned(),
            role: role.to_owned(),
            template: None,
            tier: None,
            review: None,
            verification: None,
            managed: false,
            vendor: None,
            pin: None,
            cwd: None,
            delivered: BTreeSet::new(),
            current: None,
            history: Vec::new(),
        });
        Ok(())
    }

    pub fn configure(&mut self, spec: Profile<'_>) -> Outcome<()> {
        self.validate(&spec)?;
        let slot = self.slot(spec.formation, spec.seat)?;
        if slot.current.is_none() {
            slot.template = Some(spec.template.to_owned());
            slot.tier = Some(spec.tier.or(slot.tier).unwrap_or(Tier::Standard));
            slot.cwd = Some(spec.cwd.to_owned());
        }
        Ok(())
    }

    pub fn validate(&self, spec: &Profile<'_>) -> Outcome<()> {
        let form = self.opened(spec.formation)?;
        let Some(slot) = form.seats.get(spec.seat) else {
            return Err(missing("seat", spec.seat));
        };
        if let Some(cur) = slot.current
            && let Some(active) = slot
                .history
                .iter()
                .find(|b| b.id == cur && b.lifecycle == Lifecycle::Active)
        {
            let curcwd = slot.cwd.as_deref().or(active.snapshot.cwd.as_deref());
            let curtpl = slot
                .template
                .as_deref()
                .or(Some(active.snapshot.template.as_str()));
            let curtier = slot.tier.unwrap_or(active.snapshot.tier);
            let mismatch = spec.tier.is_some_and(|want| want != curtier);
            if curcwd != Some(spec.cwd) || curtpl != Some(spec.template) || mismatch {
                return Err(Fault::new(
                    Class::Conflict,
                    format!(
                        "active seat {} has conflicting cwd, template or tier",
                        spec.seat
                    ),
                ));
            }
        }
        Ok(())
    }

    pub fn seed(&mut self, spec: Profile<'_>) -> Outcome<()> {
        let slot = self.slot(spec.formation, spec.seat)?;
        if slot.cwd.is_none() {
            slot.cwd = Some(spec.cwd.to_owned());
        }
        if slot.template.is_none() {
            slot.template = Some(spec.template.to_owned());
        }
        if slot.tier.is_none() || (slot.current.is_none() && spec.tier.is_some()) {
            slot.tier = Some(spec.tier.unwrap_or(Tier::Standard));
        }
        Ok(())
    }

    pub(crate) fn opened(&self, formation: &str) -> Outcome<&Formation> {
        let form = self
            .ledger
            .formations
            .get(formation)
            .ok_or_else(|| missing("formation", formation))?;
        if form.status == Status::Closed {
            return Err(Fault::new(
                Class::Policy,
                format!("formation is closed: {formation}"),
            ));
        }
        Ok(form)
    }

    pub(crate) fn open(&mut self, formation: &str) -> Outcome<&mut Formation> {
        let form = self
            .ledger
            .formations
            .get_mut(formation)
            .ok_or_else(|| missing("formation", formation))?;
        if form.status == Status::Closed {
            return Err(Fault::new(
                Class::Policy,
                format!("formation is closed: {formation}"),
            ));
        }
        Ok(form)
    }

    pub(crate) fn slot(&mut self, formation: &str, seat: &str) -> Outcome<&mut Seat> {
        let form = self
            .ledger
            .formations
            .get_mut(formation)
            .ok_or_else(|| missing("formation", formation))?;
        form.seats
            .get_mut(seat)
            .ok_or_else(|| missing("seat", seat))
    }
}

pub(crate) fn missing(kind: &str, name: &str) -> Fault {
    Fault::new(Class::Missing, format!("unknown {kind}: {name}"))
}

pub(crate) fn blocks(ob: &Obligation) -> bool {
    matches!(ob.state, State::Pending | State::Blocked)
        || (ob.state == State::Submitted && matches!(ob.duty, Duty::Implement | Duty::Repair))
}
