use super::{Offer, Request, Supply, snapshot};
use crate::engine::quota;
use crate::error::{Fault, Outcome};
use crate::model::{Candidate, Census, Exclusion, Method, Provenance, Snapshot, Template, Tier};
use crate::store::Store;

pub(super) struct Scan<'a> {
    req: &'a Request,
    template: &'a Template,
    tier: Tier,
    supply: Supply<'a>,
    at: u64,
    skipped: Vec<String>,
    captured: Option<Fault>,
}

impl<'a> Scan<'a> {
    pub(super) fn new(
        req: &'a Request,
        template: &'a Template,
        tier: Tier,
        supply: Supply<'a>,
    ) -> Self {
        Self {
            req,
            template,
            tier,
            supply,
            at: quota::now(),
            skipped: Vec::new(),
            captured: None,
        }
    }

    pub(super) fn round(
        &mut self,
        store: &Store,
        start: usize,
        lineages: (&[String], Option<&str>),
        strict: bool,
    ) -> Option<Offer> {
        let pool = self.template.pool(self.tier);
        let mut selection = Census {
            route: Method::Initial,
            previous: None,
            source: if self.supply.restricted() {
                Provenance::Seat
            } else {
                Provenance::Automatic
            },
            constraint: self.supply.constraint(),
            relaxed: None,
            distinct: strict,
            eligible: 0,
            excluded: Default::default(),
        };
        let mut first = None;
        for offset in 0..pool.len() {
            let index = (start + offset) % pool.len();
            let candidate = &pool[index];
            if let Some(reason) = self.exclude(candidate, lineages, strict) {
                *selection.excluded.entry(reason).or_default() += 1;
                continue;
            }
            let snap = snapshot(self.req, self.template, self.tier, candidate);
            match self.assess(store, &snap) {
                Ok(()) => {
                    selection.eligible += 1;
                    first.get_or_insert((index, snap));
                }
                Err((reason, fault)) => {
                    *selection.excluded.entry(reason).or_default() += 1;
                    if first.is_none() {
                        self.capture(fault);
                    }
                }
            }
        }
        let (index, snapshot) = first?;
        Some(Offer {
            snapshot,
            selection,
            next: (!matches!(self.supply, Supply::Pin(_))).then_some((index + 1) % pool.len()),
            skipped: std::mem::take(&mut self.skipped),
            at: self.at,
        })
    }

    fn exclude(
        &self,
        cand: &Candidate,
        (blocked, failed): (&[String], Option<&str>),
        strict: bool,
    ) -> Option<Exclusion> {
        if !cand.healthy {
            return Some(Exclusion::Unhealthy);
        }
        if !self.supply.allows(cand) {
            return Some(if self.supply.soft() {
                Exclusion::Vendor
            } else {
                Exclusion::Pin
            });
        }
        let family = cand.lineage();
        if failed == Some(&family) {
            return Some(Exclusion::Failed);
        }
        blocked.contains(&family).then_some(if strict {
            Exclusion::Distinct
        } else {
            Exclusion::Preference
        })
    }

    fn assess(&self, store: &Store, snap: &Snapshot) -> Result<(), (Exclusion, Fault)> {
        if let Some(cause) = store.cooldown(snap, self.at, None) {
            return Err((Exclusion::Quota, quota::blocked(&cause)));
        }
        store.reserve(self.req, snap).map_err(|fault| {
            let fault = match quota::reason(&fault) {
                Some(cause) => quota::blocked(&format!(
                    "{}:{} has no eligible distinct verifier: {cause}",
                    snap.vendor.tag(),
                    snap.model
                )),
                None => fault,
            };
            (Exclusion::Verifier, fault)
        })
    }

    fn capture(&mut self, fault: Fault) {
        match quota::reason(&fault) {
            Some(cause) if !self.skipped.iter().any(|known| known == cause) => {
                self.skipped.push(cause.to_owned());
            }
            Some(_) => (),
            None => {
                self.captured.get_or_insert(fault);
            }
        }
    }

    pub(super) fn failure(self) -> Outcome<()> {
        if !self.skipped.is_empty() {
            return Err(quota::blocked(&self.skipped.join("; ")));
        }
        self.captured.map_or(Ok(()), Err)
    }
}
