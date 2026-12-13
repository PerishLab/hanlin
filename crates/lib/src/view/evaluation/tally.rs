use super::{Result, Sample};
use crate::model::{Binding, Classification, Duty, Tier, Vendor};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Band {
    pub template: String,
    pub duty: Duty,
    pub role: String,
    pub tier: Tier,
    pub vendor: Vendor,
    #[serde(rename = "requested_model")]
    pub requested: String,
    #[serde(rename = "actual_model")]
    pub actual: Option<String>,
    pub effort: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Counts {
    pub samples: usize,
    pub performed: usize,
    #[serde(rename = "default_pass")]
    pub defaults: usize,
    #[serde(rename = "explicit_praise")]
    pub praised: usize,
    pub findings: usize,
    pub historical: usize,
    #[serde(rename = "not_performed")]
    pub idle: usize,
    pub incomplete: usize,
    #[serde(rename = "affected_by_defects")]
    pub affected: usize,
    #[serde(rename = "uncertain_attribution")]
    pub uncertain: usize,
    pub events: BTreeMap<Classification, usize>,
    #[serde(rename = "defect_types")]
    pub defects: BTreeMap<String, usize>,
    #[serde(rename = "untyped_defects")]
    pub untyped: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct Slice {
    pub band: Band,
    pub counts: Counts,
}

impl Band {
    pub(super) fn new(duty: Duty, binding: &Binding) -> Option<Self> {
        let snapshot = binding.snapshot.selected()?;
        Some(Self {
            template: snapshot.template.clone(),
            duty,
            role: binding.role.clone(),
            tier: snapshot.tier,
            vendor: snapshot.vendor,
            requested: snapshot.model.clone(),
            actual: snapshot.confirmed.clone(),
            effort: snapshot.effort.clone(),
        })
    }
}

impl Counts {
    fn add(&mut self, sample: &Sample) {
        self.samples += 1;
        self.performed += usize::from(sample.evidence.started());
        match sample.result {
            Result::Default => self.defaults += 1,
            Result::Praise => {}
            Result::Findings => self.findings += 1,
            Result::Historical => self.historical += 1,
            Result::Idle => self.idle += 1,
            Result::Incomplete => self.incomplete += 1,
        }
        let mut kinds = BTreeSet::new();
        for item in sample.current() {
            *self.events.entry(item.classification).or_default() += 1;
            kinds.insert(item.classification);
            if item.classification == Classification::Defect {
                if let Some(kind) = &item.defect {
                    *self.defects.entry(kind.clone()).or_default() += 1;
                } else {
                    self.untyped += 1;
                }
            }
        }
        self.praised += usize::from(kinds.contains(&Classification::Praise));
        self.affected += usize::from(kinds.contains(&Classification::Defect));
        self.uncertain += usize::from(kinds.contains(&Classification::Unattributed));
    }
}

pub(super) fn summarize(samples: &[Sample]) -> (Counts, Vec<Slice>) {
    let mut total = Counts::default();
    let mut bands = BTreeMap::<Band, Counts>::new();
    for sample in samples {
        total.add(sample);
        if let Some(band) = &sample.band {
            bands.entry(band.clone()).or_default().add(sample);
        }
    }
    let slices = bands
        .into_iter()
        .map(|(band, counts)| Slice { band, counts })
        .collect();
    (total, slices)
}
