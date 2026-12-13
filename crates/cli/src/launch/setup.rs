use crate::action::Observer;
use crate::process::{Boot, validcwd, validtpl};
use hanlin::engine::{Override, Pin, Profile, Supply, reserved};
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{OBSERVER, Origin, Status, Vendor, Window};
use hanlin::store::Store;

pub struct Request {
    pub boot: Boot,
    pub goal: String,
    pub vendor: Option<Vendor>,
    pub pin: Option<Pin>,
    pub summary: String,
    pub seat: String,
    pub verification: Option<Override>,
    pub distinct: bool,
    pub repairs: Option<usize>,
    pub observer: Observer,
    pub window: Option<Window>,
    pub caller: String,
    pub origin: Vec<String>,
    pub skip: bool,
    pub manual: bool,
    pub assist: bool,
    pub parent: Option<u64>,
    pub obligation: Option<u64>,
}

pub fn guarded(store: &Store, req: &Request) -> Outcome<()> {
    if reserved(&req.seat) || req.seat == OBSERVER {
        return Err(Fault::new(
            Class::Policy,
            format!("seat {} is reserved", req.seat),
        ));
    }
    let Some(form) = store.ledger().formations.get(&req.boot.formation) else {
        return Ok(());
    };
    let blocked = form
        .seats
        .get(&req.seat)
        .is_some_and(|slot| slot.role == "verifier");
    if blocked {
        return Err(Fault::new(
            Class::Policy,
            "cannot assign author obligation to verifier seat",
        ));
    }
    Ok(())
}

pub fn prepare(store: &Store, req: &Request, origin: Option<&Origin>) -> Outcome<()> {
    guarded(store, req)?;
    if let Some(form) = store.ledger().formations.get(&req.boot.formation) {
        if form.status == Status::Closed {
            return Err(Fault::new(
                Class::Policy,
                format!("formation is closed: {}", req.boot.formation),
            ));
        }
        if let Some(want) = req.repairs
            && form.repairs != want
        {
            return Err(Fault::new(
                Class::Conflict,
                format!(
                    "repairs does not match existing formation: {}",
                    req.boot.formation
                ),
            ));
        }
        if (req.observer.disabled && form.observer.enabled)
            || req
                .observer
                .after
                .is_some_and(|seconds| seconds != form.observer.after)
            || req.observer.selection.as_ref().is_some_and(|name| {
                !form.observer.enabled
                    || form
                        .observer
                        .template
                        .as_ref()
                        .is_none_or(|current| &current.name != name)
            })
        {
            return Err(Fault::new(
                Class::Conflict,
                "observer options do not match existing formation",
            ));
        }
        if let Some(origin) = origin
            && match &form.origin {
                Some(current) => current != origin,
                None => !req.origin.is_empty(),
            }
        {
            return Err(Fault::new(
                Class::Conflict,
                format!(
                    "origin does not match existing formation: {}",
                    req.boot.formation
                ),
            ));
        }
    }
    let prof = req.profile();
    store.available(&prof, req.supply())?;
    if store
        .ledger()
        .formations
        .get(&req.boot.formation)
        .is_some_and(|f| f.seats.contains_key(&req.seat))
    {
        store.validate(&prof)?;
    }
    validcwd(&req.boot.cwd)?;
    validtpl(store, &req.boot.template, req.boot.tier)?;
    Ok(())
}

pub fn setup(store: &mut Store, req: &mut Request, origin: Option<Origin>) -> Outcome<()> {
    if !store.ledger().formations.contains_key(&req.boot.formation) {
        let seats = vec![(req.seat.clone(), "author".to_owned())];
        store.found(
            &req.boot.formation,
            &req.goal,
            seats,
            req.observer.settings(origin),
        )?;
        if let Some(limit) = req.repairs {
            store.limit(&req.boot.formation, limit)?;
        }
    }
    store.ensure(&req.boot.formation, &req.seat, "author")?;
    store.prefer(req.profile(), req.supply())?;
    if let Some(change) = req.verification.take() {
        store.supervise(&req.boot.formation, &req.seat, change)?;
    }
    store.setdistinct(&req.boot.formation, req.distinct)
}

impl Request {
    pub(super) fn profile(&self) -> Profile<'_> {
        Profile {
            formation: &self.boot.formation,
            seat: &self.seat,
            template: &self.boot.template,
            tier: Some(self.boot.tier),
            cwd: &self.boot.cwd,
        }
    }

    fn supply(&self) -> Supply<'_> {
        Supply::prefer(self.vendor, self.pin.as_ref())
    }
}
