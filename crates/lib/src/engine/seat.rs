use super::guard::matches;
use super::{Assign, Link, missing};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Activity, Binding, Lifecycle, Seat, Snapshot, Tier, Vendor};
use crate::store::Store;
use crate::template::{advance, cursorof, exhausted, rules};
use std::collections::BTreeSet;

impl Store {
    pub fn bind(&mut self, req: Assign) -> Outcome<Binding> {
        let form = self.checkopen(&req.formation)?;
        let slot = form
            .seats
            .get(&req.seat)
            .ok_or_else(|| missing("seat", &req.seat))?;
        let strict = req.distinct || form.distinct;
        let avoid = self.contrast(&req.formation, &req.seat, strict);
        if let Some(cur) = slot.current
            && let Some(existing) = slot.history.iter().find(|b| b.id == cur)
        {
            if !same(existing, &req) {
                return Err(Fault::new(Class::Conflict, "seat already occupied"));
            }
            self.guard(&req.formation, &req.seat, &req.worker)?;
            let curtier = slot.tier.unwrap_or(existing.snapshot.tier);
            if let Some(want) = req.tier
                && want != curtier
            {
                return Err(Fault::new(
                    Class::Conflict,
                    format!("existing binding uses tier {}", curtier.tag()),
                ));
            }
            self.validmember(
                &existing.snapshot.template,
                &existing.snapshot,
                req.pin.as_ref(),
            )?;
            if existing.snapshot.template != req.template {
                return Err(Fault::new(
                    Class::Conflict,
                    format!(
                        "existing binding uses template {}",
                        existing.snapshot.template
                    ),
                ));
            }
            self.validmember(&req.template, &existing.snapshot, req.pin.as_ref())?;
            if strict && avoid.contains(&existing.snapshot.vendor) {
                return Err(exhausted(&req.template));
            }
            self.reserve(&req, &existing.snapshot)?;
            let out = existing.clone();
            self.setdistinct(&req.formation, req.distinct)?;
            return Ok(out);
        }
        let tier = req.tier.or(slot.tier).unwrap_or(Tier::Standard);
        self.guard(&req.formation, &req.seat, &req.worker)?;
        let (snapshot, next) = self.select(&req, &avoid, (tier, strict))?;
        self.reserve(&req, &snapshot)?;
        if let Some(next) = next
            && let Some(tpl) = self.ledger.templates.get_mut(&req.template)
        {
            advance(tpl, tier, next);
        }
        let id = self.allocate();
        self.setdistinct(&req.formation, req.distinct)?;
        let slot = self.slot(&req.formation, &req.seat)?;
        let role = req.role.unwrap_or_else(|| slot.role.clone());
        let binding = Binding {
            id,
            worker: req.worker,
            role,
            session: req.session,
            lifecycle: Lifecycle::Active,
            activity: Activity::Idle,
            inflight: BTreeSet::new(),
            snapshot,
        };
        slot.tier = Some(tier);
        slot.current = Some(id);
        slot.history.push(binding.clone());
        Ok(binding)
    }

    pub fn link(&mut self, info: Link) -> Outcome<Binding> {
        let slot = self.holder(&info.formation, &info.seat, info.binding)?;
        let item = entry(slot, info.binding)?;
        item.session = Some(info.session);
        item.snapshot.confirmed = info.confirmed;
        Ok(item.clone())
    }

    pub fn flight(&mut self, formation: &str, seat: &str, pair: (u64, u64)) -> Outcome<()> {
        let slot = self.holder(formation, seat, pair.0)?;
        let item = entry(slot, pair.0)?;
        let worker = item.worker.clone();
        let snap = item.snapshot.clone();
        self.validmember(&snap.template, &snap, None)?;
        self.reviewguard(formation, pair.1, (pair.0, &worker))?;
        let slot = self.holder(formation, seat, pair.0)?;
        entry(slot, pair.0)?.inflight.insert(pair.1);
        Ok(())
    }

    pub fn release(&mut self, formation: &str, seat: &str, binding: u64) -> Outcome<Binding> {
        let slot = self.holder(formation, seat, binding)?;
        slot.current = None;
        let item = entry(slot, binding)?;
        item.lifecycle = Lifecycle::Released;
        item.activity = Activity::Idle;
        item.inflight.clear();
        Ok(item.clone())
    }

    pub fn stale(&mut self, formation: &str, seat: &str, binding: u64) -> Outcome<Binding> {
        let slot = self.holder(formation, seat, binding)?;
        let item = entry(slot, binding)?;
        item.lifecycle = Lifecycle::Stale;
        item.activity = Activity::Unknown;
        Ok(item.clone())
    }

    pub fn revoke(&mut self, formation: &str, seat: &str) -> Outcome<Option<Binding>> {
        let slot = self.slot(formation, seat)?;
        let Some(cur) = slot.current.take() else {
            return Ok(None);
        };
        let item = entry(slot, cur)?;
        item.lifecycle = Lifecycle::Revoked;
        item.activity = Activity::Unknown;
        item.inflight.clear();
        Ok(Some(item.clone()))
    }

    fn holder(&mut self, formation: &str, seat: &str, binding: u64) -> Outcome<&mut Seat> {
        let slot = self.slot(formation, seat)?;
        if slot.current != Some(binding) {
            return Err(Fault::new(Class::Conflict, "binding is not active holder"));
        }
        Ok(slot)
    }

    fn select(
        &self,
        req: &Assign,
        avoid: &[Vendor],
        opt: (Tier, bool),
    ) -> Outcome<(Snapshot, Option<usize>)> {
        let (tier, distinct) = opt;
        let Some((v, m, e)) = &req.pin else {
            let (snapshot, next) = self.browse(req, avoid, (tier, distinct))?;
            return Ok((snapshot, Some(next)));
        };
        let tpl = self
            .ledger
            .templates
            .get(&req.template)
            .ok_or_else(|| missing("template", &req.template))?;
        let pool = tpl.pool(tier);
        if pool.is_empty() {
            return Err(Fault::new(
                Class::Policy,
                format!(
                    "tier {} not configured in template: {}",
                    tier.tag(),
                    req.template
                ),
            ));
        }
        let member = pool.iter().any(|c| matches(c, *v, m, e.as_deref()));
        if !member {
            return Err(Fault::new(
                Class::Policy,
                format!("pinned candidate not healthy in template: {}", req.template),
            ));
        }
        if distinct && avoid.contains(v) {
            return Err(exhausted(&req.template));
        }
        let vendor = *v;
        let snapshot = Snapshot {
            template: req.template.clone(),
            tier,
            vendor,
            model: m.clone(),
            effort: e.clone(),
            entry: label(&req.entry, vendor),
            confirmed: req.confirmed.clone(),
            cwd: req.cwd.clone(),
            policy: tpl.policy,
            charter: tpl.charter(tier),
        };
        Ok((snapshot, None))
    }

    fn browse(
        &self,
        req: &Assign,
        avoid: &[Vendor],
        opt: (Tier, bool),
    ) -> Outcome<(Snapshot, usize)> {
        let (tier, distinct) = opt;
        let name;
        let policy;
        let charter;
        let pool;
        let start;
        {
            let tpl = self
                .ledger
                .templates
                .get(&req.template)
                .ok_or_else(|| missing("template", &req.template))?;
            let rows = tpl.pool(tier);
            if rows.is_empty() {
                return Err(Fault::new(
                    Class::Policy,
                    format!(
                        "tier {} not configured in template: {}",
                        tier.tag(),
                        req.template
                    ),
                ));
            }
            start = cursorof(tpl, tier) % rows.len();
            name = tpl.name.clone();
            policy = tpl.policy;
            charter = tpl.charter(tier);
            pool = rows.to_vec();
        }
        let total = pool.len();
        let mut captured = None;
        for blocked in rules(avoid, distinct) {
            for offset in 0..total {
                let idx = (start + offset) % total;
                let cand = &pool[idx];
                if !cand.healthy || blocked.contains(&cand.vendor) {
                    continue;
                }
                let snapshot = Snapshot {
                    template: req.template.clone(),
                    tier,
                    vendor: cand.vendor,
                    model: cand.model.clone(),
                    effort: cand.effort.clone(),
                    entry: label(&req.entry, cand.vendor),
                    confirmed: req.confirmed.clone(),
                    cwd: req.cwd.clone(),
                    policy,
                    charter: charter.clone(),
                };
                match self.reserve(req, &snapshot) {
                    Ok(()) => return Ok((snapshot, (idx + 1) % total)),
                    Err(fault) => captured = captured.or(Some(fault)),
                }
            }
        }
        if let Some(fault) = captured {
            return Err(fault);
        }
        if distinct && !avoid.is_empty() {
            return Err(exhausted(&name));
        }
        Err(Fault::new(
            Class::Policy,
            "no healthy candidate in template",
        ))
    }
}

fn label(raw: &str, vendor: Vendor) -> String {
    if raw == "resident" || raw == "default" || raw.trim().is_empty() {
        return match vendor {
            Vendor::Agy => "agy-acp",
            Vendor::Codex => "codex-app",
            Vendor::Claude => "claude-stream",
            Vendor::Grok => "grok-acp",
        }
        .to_owned();
    }
    raw.to_owned()
}

fn entry(slot: &mut Seat, id: u64) -> Outcome<&mut Binding> {
    slot.history
        .iter_mut()
        .find(|b| b.id == id)
        .ok_or_else(|| Fault::new(Class::Missing, "unknown binding"))
}

fn same(existing: &Binding, req: &Assign) -> bool {
    if existing.lifecycle != Lifecycle::Active {
        return false;
    }
    existing.worker == req.worker && existing.session == req.session
}
