use crate::error::{Class, Fault, Outcome};
use crate::model::{Candidate, Template, Vendor};
use crate::store::Store;

pub struct Spec {
    pub name: String,
    pub summary: String,
    pub supply: Vec<Candidate>,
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

pub(crate) fn pick(tpl: &mut Template, avoid: Option<Vendor>) -> Outcome<(Vendor, String)> {
    let total = tpl.supply.len();
    for strict in [true, false] {
        for offset in 0..total {
            let idx = (tpl.cursor + offset) % total;
            let cand = &tpl.supply[idx];
            if !cand.healthy || (strict && avoid == Some(cand.vendor)) {
                continue;
            }
            tpl.cursor = (idx + 1) % total;
            return Ok((cand.vendor, cand.model.clone()));
        }
    }
    Err(Fault::new(
        Class::Policy,
        "no healthy candidate in template",
    ))
}
