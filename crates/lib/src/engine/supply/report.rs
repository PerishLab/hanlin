use crate::engine::missing;
use crate::error::Outcome;
use crate::model::{Binding, Census, Constraint, Snapshot, Tier, Vendor};
use crate::store::Store;
use serde::Serialize;

#[derive(Serialize)]
pub struct Report {
    pub formation: String,
    pub summary: Summary,
    pub bindings: Vec<Record>,
}

#[derive(Default, Serialize)]
pub struct Summary {
    pub unrestricted: usize,
    pub known: usize,
    pub unknown: usize,
    pub unselected: usize,
    pub ratio: Option<f64>,
}

#[derive(Serialize)]
pub struct Record {
    pub binding: u64,
    pub seat: String,
    pub role: String,
    pub template: String,
    pub tier: Tier,
    pub candidate: Option<Choice>,
    pub recorded: Option<Constraint>,
    pub selection: Option<Census>,
}

#[derive(Serialize)]
pub struct Choice {
    pub vendor: Vendor,
    pub family: String,
    pub model: String,
    pub effort: Option<String>,
}

impl Store {
    pub fn supply(&self, formation: &str) -> Outcome<Report> {
        let form = self
            .ledger
            .formations
            .get(formation)
            .ok_or_else(|| missing("formation", formation))?;
        let mut bindings = Vec::new();
        for (seat, slot) in &form.seats {
            for binding in &slot.history {
                bindings.push(Record::new(seat, binding));
            }
        }
        bindings.sort_by_key(|row| row.binding);
        Ok(Report {
            formation: formation.to_owned(),
            summary: Summary::count(&bindings),
            bindings,
        })
    }
}

impl Record {
    fn new(seat: &str, binding: &Binding) -> Self {
        let snap = &binding.snapshot;
        let selected = snap.selected();
        Self {
            binding: binding.id,
            seat: seat.to_owned(),
            role: binding.role.clone(),
            template: snap.template.clone(),
            tier: snap.tier,
            candidate: selected.map(Choice::from),
            recorded: binding.constraint.clone(),
            selection: selected.and(binding.selection.clone()),
        }
    }
}

impl From<&Snapshot> for Choice {
    fn from(snap: &Snapshot) -> Self {
        Self {
            vendor: snap.vendor,
            family: snap.lineage(),
            model: snap.model.clone(),
            effort: snap.effort.clone(),
        }
    }
}

impl Summary {
    fn count(bindings: &[Record]) -> Self {
        let mut summary = Self::default();
        for row in bindings {
            if row.candidate.is_none() {
                summary.unselected += 1;
            } else if let Some(selection) = &row.selection {
                summary.known += 1;
                summary.unrestricted += usize::from(selection.constraint.is_none());
            } else {
                summary.unknown += 1;
            }
        }
        if summary.known > 0 {
            summary.ratio = Some(summary.unrestricted as f64 / summary.known as f64);
        }
        summary
    }
}
