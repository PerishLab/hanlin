mod evidence;
mod tally;

use crate::board::evaluation::{original, subject};
use crate::error::{Class, Fault, Outcome};
use crate::model::{
    Assessment, Classification, Dispatch, Duty, Ledger, Obligation, Observation, State,
};
use crate::store::Store;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub use evidence::Evidence;
pub use tally::{Band, Counts, Slice};

pub const CRITERIA: &str = "Enroll by original obligation creation, inclusive. Read evidence through the current ledger. Count one sample per obligation and evidenced historical binding, or one unbound sample if there is no evidenced binding. Model slices require a selected candidate. Performed counts evidenced starts or finishes. Default pass requires dispatcher and finish evidence with no explicit evaluation. Explicit praise counts samples with active praise, including those with other findings. Event and defect type counts use current revisions.";

#[derive(Clone, Debug, Default, Serialize)]
pub struct Scope {
    pub formation: Option<String>,
    pub original: Option<u64>,
    pub since: Option<u64>,
    pub until: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    #[serde(flatten)]
    pub scope: Scope,
    pub criteria: &'static str,
    pub enrolled: usize,
    #[serde(rename = "unknown_enrollment")]
    pub undated: BTreeSet<u64>,
    pub counts: Counts,
    pub slices: Vec<Slice>,
    pub samples: Vec<Sample>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Sample {
    pub formation: String,
    pub original: u64,
    pub obligation: u64,
    pub seat: String,
    pub duty: Duty,
    pub state: State,
    pub binding: Option<u64>,
    pub dispatcher: Option<Dispatch>,
    pub band: Option<Band>,
    pub evidence: Evidence,
    pub result: Result,
    pub assessments: Vec<Assessment>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Result {
    #[serde(rename = "default_pass")]
    Default,
    #[serde(rename = "explicit_praise")]
    Praise,
    Findings,
    Historical,
    #[serde(rename = "not_performed")]
    Idle,
    Incomplete,
}

struct Index<'a> {
    book: &'a Ledger,
    observations: BTreeMap<u64, Vec<&'a Observation>>,
    assessments: BTreeMap<(u64, u64), Vec<&'a Assessment>>,
}

impl Store {
    pub fn evaluations(&self, scope: Scope) -> Outcome<Report> {
        scope.validate(&self.ledger)?;
        let index = Index::new(&self.ledger);
        let mut samples = Vec::new();
        let mut enrolled = BTreeSet::new();
        let mut unknown = BTreeSet::new();
        for ob in self.ledger.obligations.values() {
            let root = original(&self.ledger, ob);
            if scope
                .formation
                .as_ref()
                .is_some_and(|id| id != &ob.formation)
                || scope.original.is_some_and(|id| id != root.id)
            {
                continue;
            }
            if scope.enroll(root, &mut unknown) {
                enrolled.insert(root.id);
                index.collect(ob, root.id, &mut samples);
            }
        }
        let (counts, slices) = tally::summarize(&samples);
        Ok(Report {
            scope,
            criteria: CRITERIA,
            enrolled: enrolled.len(),
            undated: unknown,
            counts,
            slices,
            samples,
        })
    }
}

impl Scope {
    fn validate(&self, book: &Ledger) -> Outcome<()> {
        if self
            .since
            .zip(self.until)
            .is_some_and(|(since, until)| since > until)
        {
            return Err(Fault::new(Class::Input, "since must not exceed until"));
        }
        if self
            .formation
            .as_ref()
            .is_some_and(|id| !book.formations.contains_key(id))
        {
            return Err(Fault::new(Class::Missing, "unknown formation"));
        }
        if let Some(id) = self.original
            && !book.obligations.get(&id).is_some_and(|ob| {
                original(book, ob).id == id
                    && self
                        .formation
                        .as_ref()
                        .is_none_or(|form| form == &ob.formation)
            })
        {
            return Err(Fault::new(
                Class::Missing,
                "unknown original obligation in scope",
            ));
        }
        Ok(())
    }

    fn enroll(&self, root: &Obligation, unknown: &mut BTreeSet<u64>) -> bool {
        if let Some(at) = root.created {
            return self.since.is_none_or(|since| at >= since)
                && self.until.is_none_or(|until| at <= until);
        }
        if self.since.is_none() && self.until.is_none() {
            return true;
        }
        unknown.insert(root.id);
        false
    }
}

impl<'a> Index<'a> {
    fn new(book: &'a Ledger) -> Self {
        let mut index = Self {
            book,
            observations: BTreeMap::new(),
            assessments: BTreeMap::new(),
        };
        for obs in &book.observations {
            if let Some(id) = obs.obligation {
                index.observations.entry(id).or_default().push(obs);
            }
        }
        for item in &book.assessments {
            index
                .assessments
                .entry((item.obligation, item.subject))
                .or_default()
                .push(item);
        }
        index
    }

    fn collect(&self, ob: &Obligation, original: u64, output: &mut Vec<Sample>) {
        let Some(form) = self.book.formations.get(&ob.formation) else {
            return;
        };
        if ob.seat == crate::model::OBSERVER
            || form
                .seats
                .get(&ob.seat)
                .is_some_and(crate::engine::observer)
        {
            return;
        }
        let observations = self.observations.get(&ob.id).map_or(&[][..], Vec::as_slice);
        let mut bindings: BTreeSet<u64> = observations
            .iter()
            .filter(|obs| evidence::linked(ob, obs))
            .map(|obs| obs.binding)
            .chain(ob.author)
            .chain(ob.judged)
            .collect();
        bindings.retain(|&id| subject(form, ob, id).is_some());
        if bindings.is_empty() {
            output.push(Sample::new(ob, original));
        }
        for binding in bindings.into_iter().filter_map(|id| subject(form, ob, id)) {
            let mut sample = Sample::new(ob, original);
            sample.binding = Some(binding.id);
            sample.band = Band::new(ob.duty, binding);
            sample.evidence = Evidence::new(ob, binding, observations.iter().copied());
            if let Some(items) = self.assessments.get(&(ob.id, binding.id)) {
                sample.assessments = items.iter().map(|item| (*item).clone()).collect();
            }
            sample.result = sample.result();
            output.push(sample);
        }
    }
}

impl Sample {
    fn new(ob: &Obligation, original: u64) -> Self {
        Self {
            formation: ob.formation.clone(),
            original,
            obligation: ob.id,
            seat: ob.seat.clone(),
            duty: ob.duty,
            state: ob.state,
            dispatcher: ob.dispatcher,
            binding: None,
            band: None,
            evidence: Evidence::default(),
            result: if ob.dispatcher.is_none() {
                Result::Historical
            } else {
                Result::Idle
            },
            assessments: Vec::new(),
        }
    }

    fn result(&self) -> Result {
        let mut current = self.current().peekable();
        let recorded = current.peek().is_some();
        if current.any(|item| item.classification != Classification::Praise) {
            Result::Findings
        } else if recorded {
            Result::Praise
        } else if self.dispatcher.is_none() {
            Result::Historical
        } else if self.evidence.finished() {
            Result::Default
        } else if self.evidence.started() {
            Result::Incomplete
        } else {
            Result::Idle
        }
    }

    fn current(&self) -> impl Iterator<Item = &Assessment> {
        let superseded: BTreeSet<_> = self
            .assessments
            .iter()
            .filter_map(|item| item.supersedes)
            .collect();
        self.assessments
            .iter()
            .filter(move |item| !superseded.contains(&item.id))
    }
}
