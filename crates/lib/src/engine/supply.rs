use super::guard::{matches, pinned};
use super::{Pin, Profile, Request, missing};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Candidate, Lifecycle, Seat, Snapshot, Template, Tier, Vendor, lineage};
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

    pub fn fallback(self, saved: Self) -> Self {
        match self {
            Self::Any => saved,
            _ => self,
        }
    }

    pub(crate) fn restricted(self) -> bool {
        !matches!(self, Self::Any)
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

    pub(super) fn select(
        &self,
        req: &Request,
        supply: Supply<'_>,
        lineages: (&[String], Option<&str>),
        opt: (Tier, bool),
    ) -> Outcome<(Snapshot, Option<usize>)> {
        let (tier, strict) = opt;
        let (avoid, excluded) = lineages;
        let tpl = self.pool(&req.template, tier)?;
        let pool = tpl.pool(tier);
        if let Supply::Pin((vendor, model, _)) = supply {
            let cand = pool
                .iter()
                .find(|cand| supply.allows(cand))
                .ok_or_else(|| supply.unavailable(&req.template))?;
            let key = lineage(*vendor, model);
            if excluded == Some(key.as_str()) || (strict && avoid.contains(&key)) {
                return Err(exhausted(&req.template));
            }
            let snap = snapshot(req, tpl, tier, cand);
            self.reserve(req, &snap)?;
            return Ok((snap, None));
        }
        if supply.restricted() && !pool.iter().any(|cand| supply.allows(cand)) {
            return Err(supply.unavailable(&req.template));
        }
        let total = pool.len();
        let start = cursor(tpl, tier) % total;
        let mut captured = None;
        for blocked in rules(avoid, strict) {
            for offset in 0..total {
                let idx = (start + offset) % total;
                let cand = &pool[idx];
                if !supply.allows(cand) {
                    continue;
                }
                let key = cand.lineage();
                if excluded == Some(key.as_str()) || blocked.contains(&key) {
                    continue;
                }
                let snap = snapshot(req, tpl, tier, cand);
                match self.reserve(req, &snap) {
                    Ok(()) => return Ok((snap, Some((idx + 1) % total))),
                    Err(fault) => captured = captured.or(Some(fault)),
                }
            }
        }
        if let Some(fault) = captured {
            return Err(fault);
        }
        if strict && !avoid.is_empty() {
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

fn snapshot(req: &Request, tpl: &Template, tier: Tier, cand: &Candidate) -> Snapshot {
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

fn label(raw: &str, vendor: Vendor) -> String {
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
