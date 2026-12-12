use crate::action::Observer;
use crate::process::{Boot, validcwd, validtpl};
use hanlin::engine::{Pin, Profile, Supply, designation, observer, reserved, verifier};
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{OBSERVER, Origin, Status, Tier, Vendor, Window};
use hanlin::store::Store;

pub struct Request {
    pub boot: Boot,
    pub goal: String,
    pub review: Option<Tier>,
    pub vendor: Option<Vendor>,
    pub pin: Option<Pin>,
    pub summary: String,
    pub seat: String,
    pub verify: bool,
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
    if let Some(tier) = req.review {
        validtpl(store, &req.boot.template, tier)?;
    }
    Ok(())
}

pub fn setup(store: &mut Store, req: &Request, origin: Option<Origin>) -> Outcome<()> {
    if !store.ledger().formations.contains_key(&req.boot.formation) {
        let seats = vec![(req.seat.clone(), "author".to_owned())];
        store.establish(&req.boot.formation, &req.goal, seats, origin)?;
        store.watch(
            &req.boot.formation,
            req.observer.disabled,
            req.observer.after,
        )?;
        if let Some(limit) = req.repairs {
            store.limit(&req.boot.formation, limit)?;
        }
    }
    store.ensure(&req.boot.formation, &req.seat, "author")?;
    store.prefer(req.profile(), req.supply())?;
    if req.verify {
        for name in authors(store, &req.boot.formation) {
            store.ensure(&req.boot.formation, &designation(&name), "verifier")?;
        }
        store.supervise(&req.boot.formation, &designation(&req.seat), req.review)?;
    }
    store.setdistinct(&req.boot.formation, req.distinct)
}

fn authors(store: &Store, formation: &str) -> Vec<String> {
    store
        .ledger()
        .formations
        .get(formation)
        .map(|form| {
            form.seats
                .iter()
                .filter(|(_, slot)| !verifier(slot) && !observer(slot))
                .map(|(name, _)| name.clone())
                .collect()
        })
        .unwrap_or_default()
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
