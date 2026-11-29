use crate::error::{Class, Fault, Outcome};
use crate::model::{Candidate, Policy, Template, Tier, Vendor};
use crate::store::Store;
use std::collections::BTreeMap;

pub struct Spec {
    pub name: String,
    pub summary: String,
    pub tier: Tier,
    pub supply: Vec<Candidate>,
    pub policy: Option<Policy>,
}

impl Store {
    pub fn define(&mut self, spec: Spec) -> Outcome<Template> {
        if spec.name.trim().is_empty() || spec.supply.is_empty() {
            return Err(Fault::new(
                Class::Input,
                "template name and supply required",
            ));
        }
        let mut item = match self.ledger.templates.get(&spec.name).cloned() {
            Some(mut old) => {
                if !spec.summary.trim().is_empty() {
                    old.summary = spec.summary;
                }
                if let Some(mode) = spec.policy {
                    old.policy = mode;
                }
                migrate(&mut old);
                old
            }
            None => Template {
                name: spec.name.clone(),
                summary: spec.summary,
                supply: Vec::new(),
                cursor: 0,
                tiers: BTreeMap::new(),
                cursors: BTreeMap::new(),
                policy: spec.policy.unwrap_or(Policy::Autonomous),
            },
        };
        let prev = cursorof(&item, spec.tier);
        let cursor = prev % spec.supply.len();
        item.tiers.insert(spec.tier, spec.supply.clone());
        item.cursors.insert(spec.tier, cursor);
        if spec.tier == Tier::Standard {
            item.supply = spec.supply;
            item.cursor = cursor;
        }
        self.ledger.templates.insert(spec.name, item.clone());
        Ok(item)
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

pub(crate) type Choice = (Vendor, String, Option<String>);

pub(crate) fn pick(
    tpl: &mut Template,
    tier: Tier,
    avoid: &[Vendor],
    distinct: bool,
) -> Outcome<Choice> {
    let total = tpl.pool(tier).len();
    if total == 0 {
        return Err(Fault::new(
            Class::Policy,
            format!(
                "tier {} not configured in template: {}",
                tier.tag(),
                tpl.name
            ),
        ));
    }
    let start = cursorof(tpl, tier) % total;
    for blocked in rules(avoid, distinct) {
        if let Some((idx, chosen)) = scan(tpl.pool(tier), start, blocked) {
            let next = (idx + 1) % total;
            tpl.cursors.insert(tier, next);
            if tier == Tier::Standard {
                tpl.cursor = next;
            }
            return Ok(chosen);
        }
    }
    let msg = if distinct && !avoid.is_empty() {
        format!(
            "no distinct-vendor healthy candidate in template: {}",
            tpl.name
        )
    } else {
        "no healthy candidate in template".to_owned()
    };
    Err(Fault::new(Class::Policy, msg))
}

fn migrate(old: &mut Template) {
    if !old.supply.is_empty() && !old.tiers.contains_key(&Tier::Standard) {
        old.tiers.insert(Tier::Standard, old.supply.clone());
        old.cursors.insert(Tier::Standard, old.cursor);
    }
}

fn cursorof(tpl: &Template, tier: Tier) -> usize {
    if let Some(pos) = tpl.cursors.get(&tier).copied() {
        return pos;
    }
    if tier == Tier::Standard {
        return tpl.cursor;
    }
    0
}

fn rules(avoid: &[Vendor], distinct: bool) -> Vec<&[Vendor]> {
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

fn scan(pool: &[Candidate], start: usize, blocked: &[Vendor]) -> Option<(usize, Choice)> {
    let total = pool.len();
    for offset in 0..total {
        let idx = (start + offset) % total;
        let cand = &pool[idx];
        if !cand.healthy || blocked.contains(&cand.vendor) {
            continue;
        }
        return Some((idx, (cand.vendor, cand.model.clone(), cand.effort.clone())));
    }
    None
}
