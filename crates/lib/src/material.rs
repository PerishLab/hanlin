mod decision;

use crate::error::{Class, Fault, Outcome};
use crate::model::{Ledger, Material, Revision};
use crate::store::Store;
use std::collections::BTreeMap;
use std::path::Path;

pub const LIMIT: usize = 1024;
pub const HELP: &str = "Collaboration text allows up to 1024 UTF-8 bytes. Cite [[material:NAME]] for the latest revision or [[material:NAME@REV]] for a fixed revision in this formation.";
const PREFIX: &str = "[[material:";

pub struct Edition {
    pub formation: String,
    pub author: String,
    pub binding: Option<u64>,
    pub name: String,
    pub base: Option<u64>,
    pub body: String,
}

impl Store {
    pub fn materials(&self, formation: &str) -> Outcome<Vec<Revision>> {
        if !self.ledger.formations.contains_key(formation) {
            return Err(Fault::new(Class::Missing, "unknown formation"));
        }
        Ok(self
            .ledger
            .materials
            .get(formation)
            .into_iter()
            .flat_map(BTreeMap::iter)
            .filter_map(|(name, history)| {
                let (&revision, body) = history.last_key_value()?;
                Some(Revision::new(name, revision, body))
            })
            .collect())
    }

    pub fn material(&self, formation: &str, reference: &str) -> Outcome<Material> {
        if !self.ledger.formations.contains_key(formation) {
            return Err(Fault::new(Class::Missing, "unknown formation"));
        }
        let (name, revision, body) = self.resolve(formation, reference)?;
        Ok(Material {
            info: Revision::new(name, revision, body),
            body: body.to_owned(),
        })
    }

    pub fn revise(&mut self, edition: Edition) -> Outcome<Revision> {
        self.business(&edition.formation, &edition.author)?;
        match edition.binding {
            Some(binding) => {
                self.verify(&edition.formation, &edition.author, binding)?;
                if self.noted(&edition.formation, binding) {
                    return Err(Fault::new(
                        Class::Policy,
                        "readonly scout cannot write material",
                    ));
                }
            }
            None if edition.author == "coordinator" => {}
            None => {
                return Err(Fault::new(
                    Class::Policy,
                    "seat material writes require a binding",
                ));
            }
        }
        let form = self.opened(&edition.formation)?;
        if form.decision.name.as_deref() == Some(&edition.name)
            && (edition.author != "coordinator" || edition.binding.is_some())
        {
            return Err(Fault::new(
                Class::Policy,
                "only the coordinator may revise the designated decision material",
            ));
        }
        name(&edition.name)?;
        let current = self
            .history(&edition.formation, &edition.name)
            .and_then(BTreeMap::last_key_value)
            .map(|(&revision, _)| revision);
        let revision = match (edition.base, current) {
            (None, None) => 1,
            (None, Some(found)) => {
                return Err(Fault::new(
                    Class::Conflict,
                    format!("material already exists at revision {found}"),
                ));
            }
            (Some(_), None) => return Err(Fault::new(Class::Missing, "unknown material")),
            (Some(base), Some(found)) if base != found => {
                return Err(Fault::new(
                    Class::Conflict,
                    format!("material revision conflict: base {base}, current {found}"),
                ));
            }
            (Some(base), Some(_)) => base
                .checked_add(1)
                .ok_or_else(|| Fault::new(Class::State, "material revision exhausted"))?,
        };
        let info = Revision::new(&edition.name, revision, &edition.body);
        self.ledger
            .materials
            .entry(edition.formation)
            .or_default()
            .entry(edition.name)
            .or_default()
            .insert(revision, edition.body);
        Ok(info)
    }

    pub fn collaboration(&self, formation: &str, text: &str) -> Outcome<()> {
        length(text)?;
        let mut rest = text;
        while let Some((_, tail)) = rest.split_once(PREFIX) {
            let (reference, after) = tail.split_once("]]").ok_or_else(|| {
                Fault::new(
                    Class::Input,
                    "unclosed material reference; use [[material:NAME]]",
                )
            })?;
            self.resolve(formation, reference)?;
            rest = after;
        }
        Ok(())
    }

    pub(crate) fn resolve<'a, 'b>(
        &'a self,
        formation: &str,
        reference: &'b str,
    ) -> Outcome<(&'b str, u64, &'a str)> {
        let (label, revision) = match reference.split_once('@') {
            Some((label, raw)) => (label, Some(number(raw)?)),
            None => (reference, None),
        };
        name(label)?;
        let found = self
            .history(formation, label)
            .and_then(|history| match revision {
                Some(revision) => history.get_key_value(&revision),
                None => history.last_key_value(),
            });
        let (&revision, body) = found.ok_or_else(|| {
            Fault::new(
                Class::Missing,
                format!("material {reference:?} not found in formation {formation:?}"),
            )
        })?;
        Ok((label, revision, body))
    }

    fn history(&self, formation: &str, name: &str) -> Option<&BTreeMap<u64, String>> {
        self.ledger.materials.get(formation)?.get(name)
    }
}

impl Ledger {
    pub(crate) fn stable<'a>(&'a self, formation: &str, text: &str) -> Outcome<Vec<&'a str>> {
        self.walk(formation, text, true)
    }

    fn walk<'a>(&'a self, formation: &str, text: &str, fixed: bool) -> Outcome<Vec<&'a str>> {
        let mut rest = text;
        let mut found = Vec::new();
        while let Some((_, tail)) = rest.split_once(PREFIX) {
            let (reference, after) = tail.split_once("]]").ok_or_else(|| {
                Fault::new(
                    Class::Input,
                    "unclosed material reference; use [[material:NAME]]",
                )
            })?;
            found.push(self.lookup(formation, reference, fixed)?);
            rest = after;
        }
        Ok(found)
    }

    fn lookup<'a>(&'a self, formation: &str, reference: &str, fixed: bool) -> Outcome<&'a str> {
        let (label, revision) = match reference.split_once('@') {
            Some((label, raw)) => (label, Some(number(raw)?)),
            None => (reference, None),
        };
        name(label)?;
        let history = self
            .materials
            .get(formation)
            .and_then(|items| items.get(label));
        let body = match revision {
            Some(revision) => history.and_then(|item| item.get(&revision)),
            None if fixed => history
                .filter(|item| item.len() == 1)
                .and_then(|item| item.values().next()),
            None => history.and_then(|item| item.last_key_value().map(|(_, body)| body)),
        };
        body.map(String::as_str).ok_or_else(|| {
            Fault::new(
                Class::Missing,
                format!("material {reference:?} not found in formation {formation:?}"),
            )
        })
    }
}

pub fn preflight(home: &Path, formation: &str, text: &str) -> Outcome<()> {
    length(text)?;
    if text.contains(PREFIX) {
        Store::read(home)?.collaboration(formation, text)?;
    }
    Ok(())
}

fn length(text: &str) -> Outcome<()> {
    if text.len() > LIMIT {
        return Err(Fault::new(
            Class::Input,
            format!(
                "collaboration text is {} UTF-8 bytes (limit {LIMIT}). Write it with `hanlin material create --formation ID --author coordinator --name notes < notes.txt` (seats use their own --author and --binding). Cite `[[material:notes@1]]` in a short message.",
                text.len()
            ),
        ));
    }
    Ok(())
}

fn name(name: &str) -> Outcome<()> {
    if name.is_empty()
        || !name
            .chars()
            .all(|ch| ch.is_alphanumeric() || "._-".contains(ch))
    {
        return Err(Fault::new(
            Class::Input,
            "material names use letters, numbers, '.', '_' or '-'; references stay in one formation",
        ));
    }
    Ok(())
}

fn number(raw: &str) -> Outcome<u64> {
    raw.parse()
        .ok()
        .filter(|&value| value > 0 && raw.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| Fault::new(Class::Input, "material revision must be a positive integer"))
}
