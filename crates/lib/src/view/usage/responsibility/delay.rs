use super::super::scope;
use super::{Endpoint, Interval, Probe, enroll, grouped};
use crate::model::{Change, Duty, Ledger, Obligation, State};
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Delay {
    pub formation: String,
    pub original: u64,
    pub verify: u64,
    #[serde(flatten)]
    pub interval: Interval,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Delays {
    pub since: Option<u64>,
    pub until: Option<u64>,
    pub enrolled: usize,
    #[serde(rename = "unknown_enrollment")]
    pub undated: Vec<u64>,
    #[serde(rename = "rejected_verifies")]
    pub rejected: usize,
    pub computed: usize,
    pub coverage: Option<f64>,
    pub missing: usize,
    pub unpaired: usize,
    #[serde(rename = "clock_regression")]
    pub reversed: usize,
    #[serde(rename = "p50_ms")]
    pub median: Option<u64>,
    #[serde(rename = "p90_ms")]
    pub upper: Option<u64>,
    #[serde(rename = "max_ms")]
    pub maximum: Option<u64>,
    pub intervals: Vec<Delay>,
}

impl Delays {
    pub(in crate::view::usage) fn collect(
        book: &Ledger,
        probe: &Probe,
        selected: Option<&BTreeSet<String>>,
        original: Option<u64>,
    ) -> Self {
        let mut report = Self {
            since: probe.since,
            until: probe.until,
            ..Self::default()
        };
        let items = book
            .obligations
            .values()
            .filter(|ob| scope::covers(probe, selected, &ob.formation));
        let (groups, _) = grouped(items);
        let verdicts = rejections(book);
        for (root, members) in groups {
            if original.is_some_and(|id| id != root)
                || !enroll(members[0], probe, &mut report.undated)
            {
                continue;
            }
            report.enrolled += 1;
            report.record(root, &members, &verdicts);
        }
        report.finish();
        report
    }

    fn record(&mut self, root: u64, members: &[&Obligation], verdicts: &BTreeMap<u64, Endpoint>) {
        let mut first = BTreeMap::new();
        for ob in members {
            if ob.duty == Duty::Repair
                && let Some(id) = ob.against
            {
                first.entry(id).or_insert(Endpoint {
                    id: ob.id,
                    at: ob.created,
                });
            }
        }
        for ob in members {
            if ob.duty != Duty::Verify {
                continue;
            }
            let start = verdicts.get(&ob.id).copied();
            if start.is_none() && ob.rejection.is_none() && ob.state != State::Rejected {
                continue;
            }
            let end = first.get(&ob.id).copied();
            let mut interval = Interval::new("rejection_to_repair", start, end, false);
            if end.is_none() {
                interval.state = "unpaired";
                self.unpaired += 1;
            } else if interval.duration.is_some() {
                self.computed += 1;
            } else if interval.state == "clock_regression" {
                self.reversed += 1;
            } else {
                self.missing += 1;
            }
            self.intervals.push(Delay {
                formation: ob.formation.clone(),
                original: root,
                verify: ob.id,
                interval,
            });
        }
    }

    fn finish(&mut self) {
        self.rejected = self.intervals.len();
        if self.rejected == 0 {
            return;
        }
        self.coverage = Some(self.computed as f64 / self.rejected as f64);
        self.intervals
            .sort_unstable_by_key(|row| (Reverse(row.interval.duration), row.verify));
        if self.computed > 0 {
            self.median = self.intervals[self.computed / 2].interval.duration;
            self.upper = self.intervals[self.computed / 10].interval.duration;
            self.maximum = self.intervals[0].interval.duration;
        }
    }
}

fn rejections(book: &Ledger) -> BTreeMap<u64, Endpoint> {
    let mut verdicts = BTreeMap::new();
    for event in &book.transitions {
        if let Change::Rejected { target } = event.change
            && let Some(ob) = book.obligations.get(&event.obligation)
            && ob.duty == Duty::Verify
            && ob.against == target
        {
            verdicts.insert(ob.id, (*event).into());
        }
    }
    verdicts
}
