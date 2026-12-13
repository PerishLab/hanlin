use super::{Billing, Probe, Report, Stats, format, quality, rates, reconcile, scope, tally};
use crate::model::{Delivery, Ledger, Obligation, Observation, Snapshot};
use std::collections::{BTreeMap, BTreeSet};

type Bands = BTreeMap<(String, String, String), Stats>;

pub(super) struct Focus {
    pub original: u64,
    pub members: BTreeSet<u64>,
}

struct Walk<'a> {
    book: &'a Ledger,
    probe: &'a Probe,
    report: Report,
    bands: Bands,
    hits: BTreeSet<u64>,
    clan: BTreeSet<u64>,
    selected: Option<&'a BTreeSet<String>>,
    focus: Option<&'a Focus>,
    costs: BTreeMap<(String, String, String), Option<f64>>,
}

pub(super) fn collect(
    ledger: &Ledger,
    probe: &Probe,
    selected: Option<&BTreeSet<String>>,
    focus: Option<&Focus>,
) -> Report {
    let mut walk = Walk {
        book: ledger,
        probe,
        report: blank(probe),
        bands: Bands::new(),
        hits: BTreeSet::new(),
        clan: BTreeSet::new(),
        selected,
        focus,
        costs: BTreeMap::new(),
    };
    let mut reconciliation = selected.map(|ids| reconcile::Collector::new(ledger, probe, ids));
    if let Some(ids) = selected {
        walk.report.formations = Some(
            ids.iter()
                .map(|id| (id.clone(), Stats::default()))
                .collect(),
        );
    }
    if focus.is_some() {
        walk.report.bindings = Some(BTreeMap::new());
    }
    let mut seen = BTreeSet::new();
    for obs in &ledger.observations {
        let comparison = match (reconciliation.as_mut(), focus) {
            (Some(collector), _) => {
                let Some(comparison) = collector.observe(obs) else {
                    continue;
                };
                Some(comparison)
            }
            (_, Some(focus)) => {
                let linked = scope::obligation(ledger, obs).is_some_and(|ob| {
                    focus.members.contains(&ob.id) && ob.id.max(obs.binding) < obs.id
                });
                let Some(snap) = scope::snap(ledger, obs).filter(|snap| probe.band(snap)) else {
                    continue;
                };
                if !linked || !seen.insert(obs.id) {
                    continue;
                }
                Some(walk.compare(obs, snap))
            }
            (None, None) if probe.accept(ledger, obs) => None,
            _ => continue,
        };
        if let Some(oid) = obs
            .obligation
            .filter(|_| selected.is_none() || scope::obligation(ledger, obs).is_some())
        {
            walk.hits.insert(oid);
        }
        walk.ingest(obs, comparison);
    }
    walk.clan = if focus.is_none() && probe.timed() {
        quality::clan(ledger, &walk.hits)
    } else {
        BTreeSet::new()
    };
    for ob in ledger.obligations.values() {
        if focus.is_some_and(|focus| !focus.members.contains(&ob.id)) {
            continue;
        }
        walk.role(ob);
    }
    walk.report.reconciliation = reconciliation.map(reconcile::Collector::finish);
    walk.done()
}

fn blank(probe: &Probe) -> Report {
    Report {
        formation: probe.formation.clone(),
        stats: Stats::default(),
        vendors: BTreeMap::new(),
        tiers: Vec::new(),
        roles: BTreeMap::new(),
        formations: probe.formation.is_none().then(BTreeMap::new),
        seats: probe.formation.is_some().then(BTreeMap::new),
        bindings: None,
        quality: quality::Quality::default(),
        responsibility: None,
        reconciliation: None,
        costs: BTreeMap::new(),
        priced: 0,
        subscribed: 0,
        open: 0,
    }
}

impl Walk<'_> {
    fn compare(&mut self, obs: &Observation, snap: &Snapshot) -> reconcile::accounting::Comparable {
        let Some(snap) = snap.selected() else {
            return Default::default();
        };
        let rule = self.probe.card.pick(snap.vendor, &snap.model);
        if obs.delivery == Delivery::Completed {
            let cost = rule.and_then(|rule| rule.quote(snap.vendor, obs.usage.as_ref()?));
            let total = self.costs.entry(scope::key(snap)).or_insert(Some(0.0));
            *total = total.zip(cost).map(|(a, b)| a + b);
        }
        let layout = reconcile::accounting::Layout::new(snap.vendor, rule);
        obs.usage
            .as_ref()
            .map(|usage| layout.compare(usage))
            .unwrap_or_default()
    }

    fn ingest(&mut self, obs: &Observation, comparison: Option<reconcile::accounting::Comparable>) {
        tally::turn(&mut self.report.stats, obs, comparison);
        if let Some(map) = self.report.bindings.as_mut() {
            tally::turn(map.entry(obs.binding).or_default(), obs, comparison);
        }
        if let Some(map) = self.report.formations.as_mut() {
            tally::turn(
                map.entry(obs.formation.clone()).or_default(),
                obs,
                comparison,
            );
        }
        if let Some(map) = self.report.seats.as_mut() {
            tally::turn(map.entry(obs.seat.clone()).or_default(), obs, comparison);
        }
        let linked = if self.selected.is_some() {
            scope::obligation(self.book, obs)
        } else {
            obs.obligation.and_then(|id| self.book.obligations.get(&id))
        };
        if linked.is_some() || self.selected.is_some() {
            let duty = linked.map_or("unknown", |ob| format::duty(ob.duty));
            tally::turn(
                self.report.roles.entry(duty.to_owned()).or_default(),
                obs,
                comparison,
            );
        }
        let binding = scope::snap(self.book, obs);
        let Some(snap) = binding.and_then(Snapshot::selected) else {
            if binding.is_some() || self.selected.is_some() {
                tally::turn(
                    self.report.vendors.entry("unknown".to_owned()).or_default(),
                    obs,
                    comparison,
                );
            }
            self.bill(obs, None);
            return;
        };
        tally::turn(
            self.report
                .vendors
                .entry(snap.vendor.tag().to_owned())
                .or_default(),
            obs,
            comparison,
        );
        tally::turn(
            self.bands.entry(scope::key(snap)).or_default(),
            obs,
            comparison,
        );
        self.bill(obs, Some(snap));
    }

    fn bill(&mut self, obs: &Observation, snap: Option<&Snapshot>) {
        if obs.delivery != Delivery::Completed {
            return;
        }
        let rule = snap.and_then(|s| self.probe.card.pick(s.vendor, &s.model));
        match rule.map(rates::Rule::billing) {
            Some(Billing::Priced) => self.report.priced = self.report.priced.saturating_add(1),
            Some(Billing::Subscription) => {
                self.report.subscribed = self.report.subscribed.saturating_add(1)
            }
            _ => self.report.open = self.report.open.saturating_add(1),
        }
    }

    fn role(&mut self, ob: &Obligation) {
        if !scope::covers(self.probe, self.selected, &ob.formation) {
            return;
        }
        if self.focus.is_none() && self.probe.timed() && !self.clan.contains(&ob.id) {
            return;
        }
        if self.focus.is_none() && self.probe.narrow() {
            let Some(snap) = scope::live(self.book, &ob.formation, &ob.seat) else {
                return;
            };
            if !self.probe.band(snap) {
                return;
            }
        }
        let kind = ob.duty;
        tally::bump(&mut self.report.stats.duties, kind);
        tally::bump(
            &mut self
                .report
                .roles
                .entry(format::duty(kind).to_owned())
                .or_default()
                .duties,
            kind,
        );
        if let Some(map) = self.report.formations.as_mut() {
            tally::bump(
                &mut map.entry(ob.formation.clone()).or_default().duties,
                kind,
            );
        }
        if let Some(map) = self.report.seats.as_mut() {
            tally::bump(&mut map.entry(ob.seat.clone()).or_default().duties, kind);
        }
        if self.focus.is_some() {
            return;
        }
        let Some(snap) =
            scope::live(self.book, &ob.formation, &ob.seat).and_then(Snapshot::selected)
        else {
            return;
        };
        tally::bump(
            &mut self
                .report
                .vendors
                .entry(snap.vendor.tag().to_owned())
                .or_default()
                .duties,
            kind,
        );
        tally::bump(
            &mut self.bands.entry(scope::key(snap)).or_default().duties,
            kind,
        );
    }

    fn done(mut self) -> Report {
        let card = &self.probe.card;
        self.report.tiers = self
            .bands
            .into_iter()
            .map(|(band, mut stats)| {
                let cost = self.costs.get(&band).copied().flatten();
                let mut row = tally::slice(
                    card,
                    band,
                    &mut stats,
                    self.selected.is_none() && self.focus.is_none(),
                );
                if self.focus.is_some() {
                    row.cost = cost.filter(|_| row.currency.is_some());
                }
                row
            })
            .collect();
        for row in &self.report.tiers {
            if let (Some(cur), Some(cost)) = (&row.currency, row.cost) {
                *self.report.costs.entry(cur.clone()).or_insert(0.0) += cost;
            }
        }
        tally::finish(&mut self.report);
        let original = self
            .focus
            .filter(|focus| !focus.members.is_empty())
            .map(|focus| focus.original);
        if self.focus.is_none() || original.is_some() {
            self.report.quality = quality::tally(quality::Gate {
                book: self.book,
                probe: self.probe,
                selected: self.selected,
                hits: &self.hits,
                original,
            });
        }
        self.report
    }
}
