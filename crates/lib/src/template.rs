use crate::error::{Class, Fault, Outcome};
use crate::model::{Candidate, Policy, Template, Tier, Vendor};
use crate::store::Store;
use std::collections::BTreeMap;

pub(crate) const GUIDANCE: &str = "If you need a coordinator decision before continuing, publish a board post mentioning @coordinator and run `obligation block` before ending the turn. This keeps your session available for their reply.";

pub struct Spec {
    pub name: String,
    pub summary: String,
    pub tier: Option<Tier>,
    pub charter: Option<String>,
    pub supply: Vec<Candidate>,
    pub policy: Option<Policy>,
}

impl Store {
    pub fn define(&mut self, spec: Spec) -> Outcome<Template> {
        if spec.name.trim().is_empty() {
            return Err(Fault::new(Class::Input, "template name required"));
        }
        let mut item = self
            .ledger
            .templates
            .get(&spec.name)
            .cloned()
            .unwrap_or_else(|| Template {
                name: spec.name.clone(),
                summary: String::new(),
                supply: Vec::new(),
                cursor: 0,
                tiers: BTreeMap::new(),
                cursors: BTreeMap::new(),
                observer: BTreeMap::new(),
                policy: Policy::Autonomous,
                charter: String::new(),
                charters: BTreeMap::new(),
                env: BTreeMap::new(),
            });
        let tier = spec.tier.unwrap_or_default();
        if spec.supply.is_empty() && item.pool(tier).is_empty() {
            return Err(Fault::new(Class::Input, "template tier supply required"));
        }
        if !spec.supply.is_empty() {
            replace(&mut item, tier, spec.supply);
        }
        if !spec.summary.trim().is_empty() {
            item.summary = spec.summary;
        }
        if let Some(mode) = spec.policy {
            item.policy = mode;
        }
        if let Some(text) = spec.charter {
            charter(&mut item, spec.tier, text.trim());
        }
        self.ledger.templates.insert(spec.name, item.clone());
        Ok(item)
    }

    pub fn environ(
        &mut self,
        name: &str,
        vars: BTreeMap<String, String>,
        clear: bool,
    ) -> Outcome<Template> {
        for key in vars.keys() {
            if key.trim().is_empty() {
                return Err(Fault::new(
                    Class::Input,
                    "environment variable key required",
                ));
            }
            if key.contains('=') || key.contains('\0') {
                return Err(Fault::new(
                    Class::Input,
                    format!("invalid environment variable key: {key}"),
                ));
            }
            if reserved(key) {
                return Err(Fault::new(
                    Class::Input,
                    format!("reserved environment variable: {key}"),
                ));
            }
            if secret(key) {
                return Err(Fault::new(
                    Class::Input,
                    format!("credential environment variable forbidden in template: {key}"),
                ));
            }
        }
        let item = self
            .ledger
            .templates
            .get_mut(name)
            .ok_or_else(|| Fault::new(Class::Missing, format!("unknown template: {name}")))?;
        if clear {
            item.env.clear();
        }
        for (key, val) in vars {
            item.env.insert(key, val);
        }
        Ok(item.clone())
    }

    pub fn undefine(&mut self, name: &str) -> Outcome<Template> {
        self.ledger
            .templates
            .remove(name)
            .ok_or_else(|| Fault::new(Class::Missing, format!("unknown template: {name}")))
    }

    pub fn health(&mut self, template: &str, vendor: Vendor, healthy: bool) -> Outcome<Template> {
        let item =
            self.ledger.templates.get_mut(template).ok_or_else(|| {
                Fault::new(Class::Missing, format!("unknown template: {template}"))
            })?;
        let mut matched = false;
        for cand in &mut item.supply {
            if cand.vendor == vendor {
                cand.healthy = healthy;
                matched = true;
            }
        }
        for list in item.tiers.values_mut() {
            for cand in list {
                if cand.vendor == vendor {
                    cand.healthy = healthy;
                    matched = true;
                }
            }
        }
        if !matched {
            return Err(Fault::new(Class::Missing, "vendor not present in template"));
        }
        Ok(item.clone())
    }
}

pub(crate) fn secret(key: &str) -> bool {
    matches!(
        key.to_ascii_uppercase().as_str(),
        "SANTI_API_KEY" | "SANTI_API_KEY_FILE" | "SANTI_OPERATOR_TOKEN_FILE"
    )
}

pub(crate) fn sanitize(env: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    env.iter()
        .filter(|(k, _)| !secret(k) && !reserved(k))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

pub(crate) fn exhausted(template: &str) -> Fault {
    Fault::new(
        Class::Policy,
        format!("no distinct-vendor healthy candidate in template: {template}"),
    )
}

pub(crate) fn advance(tpl: &mut Template, tier: Tier, next: usize) {
    tpl.cursors.insert(tier, next);
    if tier == Tier::Standard {
        tpl.cursor = next;
    }
}

fn charter(item: &mut Template, tier: Option<Tier>, text: &str) {
    match tier {
        None => item.charter = text.to_owned(),
        Some(tier) if text.is_empty() => {
            item.charters.remove(&tier);
        }
        Some(tier) => {
            item.charters.insert(tier, text.to_owned());
        }
    }
}

fn replace(item: &mut Template, tier: Tier, supply: Vec<Candidate>) {
    migrate(item);
    let cursor = cursor(item, tier) % supply.len();
    if let Some(position) = item.observer.get_mut(&tier) {
        *position %= supply.len();
    }
    item.tiers.insert(tier, supply.clone());
    item.cursors.insert(tier, cursor);
    if tier == Tier::Standard {
        item.supply = supply;
        item.cursor = cursor;
    }
}

fn migrate(old: &mut Template) {
    if !old.supply.is_empty() && !old.tiers.contains_key(&Tier::Standard) {
        old.tiers.insert(Tier::Standard, old.supply.clone());
        old.cursors.insert(Tier::Standard, old.cursor);
    }
}

pub(crate) fn cursor(tpl: &Template, tier: Tier) -> usize {
    if let Some(pos) = tpl.cursors.get(&tier).copied() {
        return pos;
    }
    if tier == Tier::Standard {
        return tpl.cursor;
    }
    0
}

pub(crate) fn rules(avoid: &[String], distinct: bool) -> Vec<&[String]> {
    if distinct && !avoid.is_empty() {
        return vec![avoid];
    }
    if avoid.len() > 1 {
        return vec![avoid, &avoid[..1], &[]];
    }
    if !avoid.is_empty() {
        return vec![avoid, &[]];
    }
    vec![&[]]
}

pub fn reserved(key: &str) -> bool {
    key.eq_ignore_ascii_case("HANLIN_DEPTH")
        || key.eq_ignore_ascii_case(crate::model::SCOPE)
        || key.eq_ignore_ascii_case(crate::model::SCOUT)
}
