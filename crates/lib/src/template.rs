use crate::error::{Class, Fault, Outcome};
use crate::model::{Candidate, Policy, Template, Vendor};
use crate::store::Store;

pub struct Spec {
    pub name: String,
    pub summary: String,
    pub supply: Vec<Candidate>,
    pub policy: Policy,
}

impl Store {
    pub fn define(&mut self, spec: Spec) -> Outcome<Template> {
        if spec.name.trim().is_empty() || spec.supply.is_empty() {
            return Err(Fault::new(
                Class::Input,
                "template name and supply required",
            ));
        }
        let cursor = self
            .ledger
            .templates
            .get(&spec.name)
            .map_or(0, |old| old.cursor % spec.supply.len());
        let item = Template {
            name: spec.name.clone(),
            summary: spec.summary,
            supply: spec.supply,
            cursor,
            policy: spec.policy,
        };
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
        if !matched {
            return Err(Fault::new(Class::Missing, "vendor not present in template"));
        }
        Ok(item.clone())
    }
}

pub(crate) fn pick(
    tpl: &mut Template,
    avoid: &[Vendor],
    distinct: bool,
) -> Outcome<(Vendor, String)> {
    let sets: Vec<&[Vendor]> = if distinct && !avoid.is_empty() {
        vec![avoid]
    } else if avoid.len() > 1 {
        vec![avoid, &avoid[..1], &[]]
    } else if !avoid.is_empty() {
        vec![avoid, &[]]
    } else {
        vec![&[]]
    };
    let total = tpl.supply.len();
    for blocked in sets {
        for offset in 0..total {
            let idx = (tpl.cursor + offset) % total;
            let cand = &tpl.supply[idx];
            if !cand.healthy || blocked.contains(&cand.vendor) {
                continue;
            }
            tpl.cursor = (idx + 1) % total;
            return Ok((cand.vendor, cand.model.clone()));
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
