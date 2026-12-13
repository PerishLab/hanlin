use super::{designation, missing, observer, reserved, verifier};
use crate::error::{Class, Fault, Outcome};
use crate::model::{
    Duty, Formation, Obligation, Provision, Route, Seat, Settings, Source, State, Verification,
};
use crate::store::Store;

pub enum Override {
    Enable(Settings),
    Disable,
    Inherit,
}

pub fn reviewer<'a>(form: &'a Formation, ob: &'a Obligation) -> Option<&'a str> {
    match &ob.verification {
        Some(Route::Automatic { seat, .. }) => Some(seat),
        Some(Route::Manual) => None,
        None => super::paired(form, &ob.seat),
    }
}

fn author(slot: &Seat) -> bool {
    let service = observer(slot) || verifier(slot);
    !service && !reserved(&slot.name) && slot.role != "scout"
}

impl Formation {
    pub(crate) fn verification(&self, slot: &Seat) -> Option<Provision> {
        if !author(slot) {
            return None;
        }
        use Source::{Formation, Legacy, Seat, Unconfigured};
        let (source, route) = match &slot.verification {
            Some(Verification::Enabled(profile)) => (Seat, automatic(slot, profile.clone())),
            Some(Verification::Disabled) => (Seat, Route::Manual),
            None => match self.verification {
                Some(true) => (Formation, automatic(slot, Settings::default())),
                Some(false) => (Formation, Route::Manual),
                None => match super::paired(self, &slot.name) {
                    Some(name) => (Legacy, legacy(self, name)),
                    None => (Unconfigured, Route::Manual),
                },
            },
        };
        let active = slot
            .history
            .iter()
            .find(|binding| Some(binding.id) == slot.current);
        let (template, tier) = match &route {
            Route::Automatic { profile, .. } => (
                profile
                    .template
                    .clone()
                    .or_else(|| slot.template.clone())
                    .or_else(|| active.map(|binding| binding.snapshot.template.clone())),
                profile
                    .tier
                    .or(slot.tier)
                    .or_else(|| active.map(|binding| binding.snapshot.tier)),
            ),
            Route::Manual => (None, None),
        };
        Some(Provision {
            source,
            route,
            template,
            tier,
        })
    }
}

fn automatic(slot: &Seat, profile: Settings) -> Route {
    Route::Automatic {
        seat: designation(&slot.name),
        profile,
    }
}

fn legacy(form: &Formation, seat: &str) -> Route {
    Route::Automatic {
        seat: seat.to_owned(),
        profile: Settings {
            template: None,
            tier: form.seats[seat].review,
        },
    }
}

impl Store {
    pub fn verification(&mut self, formation: &str, enabled: bool) -> Outcome<()> {
        let form = self.opened(formation)?;
        if form.verification == Some(enabled) {
            return Ok(());
        }
        self.preserve(formation);
        self.open(formation)?.verification = Some(enabled);
        Ok(())
    }

    pub fn supervise(&mut self, formation: &str, name: &str, change: Override) -> Outcome<()> {
        let form = self.opened(formation)?;
        let slot = form.seats.get(name).ok_or_else(|| missing("seat", name))?;
        if !author(slot) {
            return Err(Fault::new(
                Class::Policy,
                "verification configuration requires an author seat",
            ));
        }
        let value = match change {
            Override::Enable(mut profile) => {
                let previous = match &slot.verification {
                    Some(Verification::Enabled(previous)) => previous.clone(),
                    None => {
                        let tier = form
                            .seats
                            .get(&designation(name))
                            .and_then(|slot| slot.review);
                        Settings {
                            template: None,
                            tier,
                        }
                    }
                    Some(Verification::Disabled) => Settings::default(),
                };
                profile.template = profile.template.or(previous.template);
                profile.tier = profile.tier.or(previous.tier);
                self.check(slot, &profile)?;
                Some(Verification::Enabled(profile))
            }
            Override::Disable => Some(Verification::Disabled),
            Override::Inherit => None,
        };
        self.preserve(formation);
        if matches!(&value, Some(Verification::Enabled(_))) {
            self.provision(formation, &designation(name))?;
        }
        self.slot(formation, name)?.verification = value;
        let form = self.open(formation)?;
        if let Some(slot) = form.seats.get_mut(&designation(name)) {
            slot.review = None;
        }
        Ok(())
    }

    pub(crate) fn pairing(
        &mut self,
        formation: &str,
        seat: &str,
        duty: Duty,
    ) -> Outcome<Option<Route>> {
        if !matches!(duty, Duty::Implement | Duty::Repair) {
            return Ok(None);
        }
        let form = self.opened(formation)?;
        let slot = form.seats.get(seat).ok_or_else(|| missing("seat", seat))?;
        let Some(view) = form.verification(slot) else {
            return Ok(None);
        };
        if let Route::Automatic { seat, profile } = &view.route
            && view.source != Source::Legacy
        {
            self.check(slot, profile)?;
            self.provision(formation, seat)?;
        }
        Ok(Some(view.route))
    }

    fn provision(&mut self, formation: &str, seat: &str) -> Outcome<()> {
        let form = self.opened(formation)?;
        if let Some(slot) = form.seats.get(seat) {
            if slot.role != "verifier" {
                return Err(Fault::new(
                    Class::Policy,
                    format!("seat {seat} must have the verifier role"),
                ));
            }
            return Ok(());
        }
        self.ensure(formation, seat, "verifier")?;
        self.slot(formation, seat)?.managed = true;
        Ok(())
    }

    fn check(&self, slot: &Seat, profile: &Settings) -> Outcome<()> {
        let Some(template) = profile.template.as_ref().or(slot.template.as_ref()) else {
            return Ok(());
        };
        if let Some(tier) = profile.tier.or(slot.tier) {
            let tpl = self.pool(template, tier)?;
            if !tpl.pool(tier).iter().any(|candidate| candidate.healthy) {
                return Err(Fault::new(
                    Class::Policy,
                    format!("no healthy candidate in template: {template}"),
                ));
            }
        } else if !self.ledger.templates.contains_key(template) {
            return Err(missing("template", template));
        }
        Ok(())
    }

    fn preserve(&mut self, formation: &str) {
        let form = &self.ledger.formations[formation];
        for ob in self.ledger.obligations.values_mut().filter(|ob| {
            let delivery = matches!(ob.duty, Duty::Implement | Duty::Repair);
            let unresolved = matches!(ob.state, State::Pending | State::Blocked | State::Submitted);
            let legacy = unresolved && ob.verification.is_none();
            ob.formation == formation && delivery && legacy
        }) {
            ob.verification = Some(
                super::paired(form, &ob.seat).map_or(Route::Manual, |seat| legacy(form, seat)),
            );
        }
    }
}
