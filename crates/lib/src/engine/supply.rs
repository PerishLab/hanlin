pub mod report;
mod scan;
use super::guard::{matches, pinned};
use super::{Pin, Profile, Request, missing};
use crate::error::{Class, Fault, Outcome};
use crate::model::{
    Candidate, Census, Constraint, Lifecycle, Provenance, Seat, Snapshot, Template, Tier, Vendor,
};
use crate::store::Store;
use crate::template::{cursor, exhausted, rules, sanitize};

#[derive(Clone, Copy)]
pub enum Supply<'a> {
    Any,
    Vendor(Vendor),
    Pin(&'a Pin),
}

impl<'a> Supply<'a> {
    pub fn prefer(vendor: Option<Vendor>, pin: Option<&'a Pin>) -> Self {
        if let Some(pin) = pin {
            Self::Pin(pin)
        } else {
            vendor.map_or(Self::Any, Self::Vendor)
        }
    }

    pub(super) fn from(constraint: &'a Constraint) -> Self {
        match constraint {
            Constraint::Vendor(vendor) => Self::Vendor(*vendor),
            Constraint::Pin(pin) => Self::Pin(pin),
        }
    }

    pub(crate) fn constraint(self) -> Option<Constraint> {
        match self {
            Self::Any => None,
            Self::Vendor(vendor) => Some(Constraint::Vendor(vendor)),
            Self::Pin(pin) => Some(Constraint::Pin(pin.clone())),
        }
    }

    pub fn fallback(self, saved: Self) -> Self {
        match self {
            Self::Any => saved,
            _ => self,
        }
    }

    pub(crate) fn restricted(self) -> bool {
        !matches!(self, Self::Any)
    }

    pub(crate) fn soft(self) -> bool {
        matches!(self, Self::Vendor(_))
    }

    pub(crate) fn allows(self, cand: &Candidate) -> bool {
        cand.healthy
            && match self {
                Self::Any => true,
                Self::Vendor(vendor) => cand.vendor == vendor,
                Self::Pin((vendor, model, effort)) => {
                    matches(cand, *vendor, model, effort.as_deref())
                }
            }
    }

    pub(crate) fn accepts(self, snap: &Snapshot) -> bool {
        self.mismatch(snap).is_none()
    }

    pub(super) fn check(self, snap: &Snapshot) -> Outcome<()> {
        match self.mismatch(snap) {
            Some(detail) => Err(Fault::new(Class::Conflict, detail)),
            None => Ok(()),
        }
    }

    fn mismatch(self, snap: &Snapshot) -> Option<&'static str> {
        match self {
            Self::Vendor(vendor) if vendor != snap.vendor => {
                Some("vendor mismatches existing binding")
            }
            Self::Pin(pin) if !pinned(snap, pin) => {
                Some("pinned candidate mismatches existing binding")
            }
            _ => None,
        }
    }

    fn unavailable(self, name: &str) -> Fault {
        let detail = match self {
            Self::Any => "no healthy candidate in template".to_owned(),
            Self::Vendor(vendor) => {
                format!("vendor {} not healthy in template: {name}", vendor.tag())
            }
            Self::Pin(_) => format!("pinned candidate not healthy in template: {name}"),
        };
        Fault::new(Class::Policy, detail)
    }
}

impl Seat {
    pub(crate) fn supply(&self) -> Supply<'_> {
        Supply::prefer(self.vendor, self.pin.as_ref())
    }
}

pub(super) struct Offer {
    pub snapshot: Snapshot,
    pub selection: Census,
    pub next: Option<usize>,
    pub skipped: Vec<String>,
    pub at: u64,
}

impl Store {
    pub fn available(&self, spec: &Profile<'_>, supply: Supply<'_>) -> Outcome<()> {
        let slot = self
            .ledger
            .formations
            .get(spec.formation)
            .and_then(|f| f.seats.get(spec.seat));
        let saved = slot.map_or(Supply::Any, Seat::supply);
        let active = slot.and_then(|s| {
            s.history
                .iter()
                .find(|b| Some(b.id) == s.current && b.lifecycle == Lifecycle::Active)
        });
        if let Some(binding) = active {
            supply.check(&binding.snapshot)?;
        }
        let supply = supply.fallback(saved);
        if !supply.restricted() {
            return Ok(());
        }
        let tier = spec
            .tier
            .or_else(|| slot.and_then(|s| s.tier))
            .or_else(|| active.map(|b| b.snapshot.tier))
            .unwrap_or_default();
        let tpl = self.pool(spec.template, tier)?;
        if !tpl.pool(tier).iter().any(|cand| supply.allows(cand)) {
            return Err(supply.unavailable(spec.template));
        }
        Ok(())
    }

    pub fn prefer(&mut self, spec: Profile<'_>, supply: Supply<'_>) -> Outcome<()> {
        self.available(&spec, supply)?;
        let (formation, seat) = (spec.formation, spec.seat);
        self.configure(spec)?;
        let slot = self.slot(formation, seat)?;
        match supply {
            Supply::Any => (),
            Supply::Vendor(vendor) => {
                slot.vendor = Some(vendor);
                slot.pin = None;
            }
            Supply::Pin(pin) => {
                slot.vendor = None;
                slot.pin = Some(pin.clone());
            }
        }
        Ok(())
    }

    pub(super) fn pick(
        &self,
        req: &Request,
        target: (&Seat, &crate::model::Binding),
        avoid: &[String],
        opt: (Tier, bool, bool),
    ) -> Outcome<(Offer, bool)> {
        let (slot, failed) = target;
        let (tier, strict, limited) = opt;
        let base = failed
            .constraint
            .as_ref()
            .map_or(slot.supply(), Supply::from);
        let excluded = failed.snapshot.lineage();
        let lineages = (avoid, Some(excluded.as_str()));
        let relax = limited && slot.pin.is_none() && base.soft();
        match self.select(req, base, lineages, (tier, strict)) {
            Ok(mut offer) => {
                if failed.constraint.is_some() {
                    offer.selection.source = Provenance::Binding;
                }
                Ok((offer, false))
            }
            Err(_) if relax => {
                let mut offer = self.select(req, Supply::Any, lineages, (tier, strict))?;
                offer.selection.source = Provenance::Relaxed;
                if let Supply::Vendor(vendor) = base {
                    offer.selection.relaxed = Some(vendor);
                }
                Ok((offer, true))
            }
            Err(err) => Err(err),
        }
    }

    pub(super) fn select(
        &self,
        req: &Request,
        supply: Supply<'_>,
        lineages: (&[String], Option<&str>),
        opt: (Tier, bool),
    ) -> Outcome<Offer> {
        let (tier, strict) = opt;
        let (avoid, excluded) = lineages;
        let tpl = self.pool(&req.template, tier)?;
        let pool = tpl.pool(tier);
        let pin = matches!(supply, Supply::Pin(_));
        if supply.restricted() && !pool.iter().any(|cand| supply.allows(cand)) {
            return Err(supply.unavailable(&req.template));
        }
        let start = if pin {
            0
        } else {
            cursor(tpl, tier) % pool.len()
        };
        let mut scan = scan::Scan::new(req, tpl, tier, supply);
        for blocked in rules(if pin && !strict { &[] } else { avoid }, strict) {
            if let Some(offer) = scan.round(self, start, (blocked, excluded), strict) {
                return Ok(offer);
            }
        }
        scan.failure()?;
        if (strict && !avoid.is_empty()) || (pin && excluded.is_some()) {
            return Err(exhausted(&tpl.name));
        }
        Err(supply.unavailable(&tpl.name))
    }

    pub(super) fn pool(&self, template: &str, tier: Tier) -> Outcome<&Template> {
        let tpl = self
            .ledger
            .templates
            .get(template)
            .ok_or_else(|| missing("template", template))?;
        if tpl.pool(tier).is_empty() {
            return Err(Fault::new(
                Class::Policy,
                format!("tier {} not configured in template: {template}", tier.tag()),
            ));
        }
        Ok(tpl)
    }
}

pub(super) fn snapshot(req: &Request, tpl: &Template, tier: Tier, cand: &Candidate) -> Snapshot {
    let vendor = cand.vendor;
    Snapshot {
        template: req.template.clone(),
        tier,
        vendor,
        model: cand.model.clone(),
        effort: cand.effort.clone(),
        entry: label(&req.entry, vendor),
        confirmed: req.confirmed.clone(),
        cwd: req.cwd.clone(),
        policy: tpl.policy,
        charter: tpl.charter(tier),
        env: sanitize(&tpl.env),
    }
}

pub(super) fn label(raw: &str, vendor: Vendor) -> String {
    if raw == "resident" || raw == "default" || raw.trim().is_empty() {
        return match vendor {
            Vendor::Agy => "agy-acp",
            Vendor::Codex => "codex-app",
            Vendor::Claude => "claude-stream",
            Vendor::Grok => "grok-acp",
            Vendor::Santi => "santi-http",
        }
        .to_owned();
    }
    raw.to_owned()
}
