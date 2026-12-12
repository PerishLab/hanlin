use crate::error::{Class, Fault, Outcome};
use crate::material::LIMIT;
use crate::model::{Attempt, Basis, Decision, Duty, Obligation, Selection};
use crate::store::Store;

impl Store {
    pub fn decision(&self, formation: &str) -> Outcome<Decision> {
        let selection = &self
            .ledger
            .formations
            .get(formation)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown formation"))?
            .decision;
        let reference = selection
            .name
            .as_deref()
            .map(|name| {
                self.resolve(formation, name)
                    .map(|(_, revision, _)| format!("{name}@{revision}"))
            })
            .transpose()?;
        Ok(Decision {
            generation: selection.generation,
            reference,
        })
    }

    pub fn designate(
        &mut self,
        formation: &str,
        base: u64,
        reference: Option<&str>,
    ) -> Outcome<Decision> {
        let form = self.opened(formation)?;
        if form.decision.generation != base {
            return Err(Fault::new(
                Class::Conflict,
                format!(
                    "decision generation conflict: base {base}, current {}",
                    form.decision.generation
                ),
            ));
        }
        let name = reference
            .map(|reference| {
                let (name, revision) = self.fixed(formation, reference)?;
                self.collaboration(formation, &format!("[[material:{name}@{revision}]]"))?;
                let (_, latest, _) = self.resolve(formation, name)?;
                if revision != latest {
                    return Err(Fault::new(
                        Class::Conflict,
                        format!("decision material changed: expected {name}@{revision}, current {name}@{latest}"),
                    ));
                }
                Ok(name.to_owned())
            })
            .transpose()?;
        if form.decision.name != name {
            let generation = base
                .checked_add(1)
                .ok_or_else(|| Fault::new(Class::State, "decision generation exhausted"))?;
            self.open(formation)?.decision = Selection { generation, name };
        }
        self.decision(formation)
    }

    fn fixed<'a>(&self, formation: &str, reference: &'a str) -> Outcome<(&'a str, u64)> {
        if !reference.contains('@') {
            return Err(Fault::new(Class::Input, "use a fixed NAME@REV reference"));
        }
        let (name, revision, _) = self.resolve(formation, reference)?;
        Ok((name, revision))
    }

    pub(crate) fn basis(
        &self,
        ob: &Obligation,
        declared: &[String],
        survey: bool,
    ) -> Outcome<Option<Basis>> {
        if survey || !matches!(ob.duty, Duty::Implement | Duty::Repair) {
            return if declared.is_empty() {
                Ok(None)
            } else {
                Err(Fault::new(
                    Class::Policy,
                    "only author deliveries may declare a decision basis",
                ))
            };
        }
        if declared.iter().map(|item| item.len() + 1).sum::<usize>() > LIMIT {
            return Err(Fault::new(
                Class::Input,
                "decision basis references exceed the 1024 UTF-8 byte limit",
            ));
        }
        let mut references = Vec::new();
        for item in declared {
            let (name, revision) = self.fixed(&ob.formation, item)?;
            let reference = format!("{name}@{revision}");
            if !references.contains(&reference) {
                references.push(reference);
            }
        }
        let current = self.decision(&ob.formation)?;
        Ok(
            (current.generation != 0 || !references.is_empty()).then_some(Basis {
                declared: references,
                current: current.reference,
            }),
        )
    }

    pub(crate) fn sample(
        &mut self,
        formation: &str,
        (binding, obligation): (u64, u64),
    ) -> Outcome<Decision> {
        let decision = self.decision(formation)?;
        if decision.generation != 0 {
            let id = self.allocate();
            self.ledger
                .obligations
                .get_mut(&obligation)
                .ok_or_else(|| Fault::new(Class::Missing, "unknown obligation"))?
                .attempts
                .push(Attempt {
                    id,
                    binding,
                    decision: decision.clone(),
                });
        }
        Ok(decision)
    }
}
