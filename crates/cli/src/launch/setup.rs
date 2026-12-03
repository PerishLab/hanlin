use crate::process::{validcwd, validtpl};
use hanlin::engine::{Pin, Profile, Supply, reservedseat, verifier, verifierseat};
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{Origin, Status, Tier, Vendor, Window};
use hanlin::store::Store;
use std::path::{Path, PathBuf};

pub struct Request {
    pub formation: String,
    pub goal: String,
    pub cwd: PathBuf,
    pub template: String,
    pub tier: Option<Tier>,
    pub vendor: Option<Vendor>,
    pub pin: Option<Pin>,
    pub summary: String,
    pub seat: String,
    pub verify: bool,
    pub distinct: bool,
    pub repairs: Option<usize>,
    pub window: Option<Window>,
    pub idle: u64,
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
    let Some(form) = store.ledger().formations.get(&req.formation) else {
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

pub fn prepare(store: &Store, req: &Request, cwd: &Path, origin: Option<&Origin>) -> Outcome<Tier> {
    guarded(store, req)?;
    let tier = req.resolvetier(store);
    if let Some(form) = store.ledger().formations.get(&req.formation) {
        if form.status == Status::Closed {
            return Err(Fault::new(
                Class::Policy,
                format!("formation is closed: {}", req.formation),
            ));
        }
        if let Some(want) = req.repairs
            && form.repairs != want
        {
            return Err(Fault::new(
                Class::Conflict,
                format!(
                    "repairs does not match existing formation: {}",
                    req.formation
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
                    req.formation
                ),
            ));
        }
    }
    let prof = req.profile(cwd);
    store.checksupply(&prof, req.supply())?;
    if store
        .ledger()
        .formations
        .get(&req.formation)
        .is_some_and(|f| f.seats.contains_key(&req.seat))
    {
        store.checkprofile(&prof)?;
    }
    validcwd(cwd)?;
    validtpl(store, &req.template, tier)?;
    Ok(tier)
}

pub fn setup(store: &mut Store, req: &Request, cwd: &Path, origin: Option<Origin>) -> Outcome<()> {
    if !store.ledger().formations.contains_key(&req.formation) {
        let mut seats = vec![(req.seat.clone(), "author".to_owned())];
        if req.verify {
            seats.push((verifierseat(&req.seat), "verifier".to_owned()));
        }
        store.establish(&req.formation, &req.goal, seats, origin)?;
        if let Some(limit) = req.repairs {
            store.setrepairs(&req.formation, limit)?;
        }
        store.setdistinct(&req.formation, req.distinct)?;
        return store.configurewith(req.profile(cwd), req.supply());
    }
    store.ensure(&req.formation, &req.seat, "author")?;
    store.configurewith(req.profile(cwd), req.supply())?;
    if req.verify {
        for name in authors(store, &req.formation) {
            store.ensure(&req.formation, &verifierseat(&name), "verifier")?;
        }
    }
    store.setdistinct(&req.formation, req.distinct)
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
    fn resolvetier(&self, store: &Store) -> Tier {
        if let Some(t) = self.tier {
            return t;
        }
        let Some(slot) = store
            .ledger()
            .formations
            .get(&self.formation)
            .and_then(|f| f.seats.get(&self.seat))
        else {
            return Tier::Standard;
        };
        slot.tier
            .or_else(|| {
                slot.current
                    .and_then(|id| slot.history.iter().find(|b| b.id == id))
                    .map(|b| b.snapshot.tier)
            })
            .unwrap_or(Tier::Standard)
    }

    fn profile<'a>(&'a self, cwd: &'a Path) -> Profile<'a> {
        Profile {
            formation: &self.formation,
            seat: &self.seat,
            template: &self.template,
            tier: self.tier,
            cwd,
        }
    }

    fn supply(&self) -> Supply<'_> {
        Supply::prefer(self.vendor, self.pin.as_ref())
    }
}
