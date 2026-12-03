use crate::process::{Boot, validcwd, validtpl};
use hanlin::engine::{Pin, Profile, Supply, reservedseat, verifier, verifierseat};
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{Origin, Status, Tier, Vendor, Window};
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
    pub window: Option<Window>,
    pub caller: String,
    pub origin: Vec<String>,
    pub skip: bool,
}

pub fn guarded(store: &Store, req: &Request) -> Outcome<()> {
    if reservedseat(&req.seat) {
        return Err(Fault::new(
            Class::Policy,
            "seat verifier is reserved for verification",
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
    store.checksupply(&prof, req.supply())?;
    if store
        .ledger()
        .formations
        .get(&req.boot.formation)
        .is_some_and(|f| f.seats.contains_key(&req.seat))
    {
        store.checkprofile(&prof)?;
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
        if let Some(limit) = req.repairs {
            store.setrepairs(&req.boot.formation, limit)?;
        }
    }
    store.ensure(&req.boot.formation, &req.seat, "author")?;
    store.configurewith(req.profile(), req.supply())?;
    if req.verify {
        for name in authors(store, &req.boot.formation) {
            store.ensure(&req.boot.formation, &verifierseat(&name), "verifier")?;
        }
        store.reviewtier(&req.boot.formation, &verifierseat(&req.seat), req.review)?;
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
                .filter(|(_, slot)| !verifier(slot))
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
