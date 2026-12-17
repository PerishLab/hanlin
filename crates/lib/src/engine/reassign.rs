mod delivery;
mod workspace;

use super::profile::required;
use super::supply::Offer;
use super::{Profile, Request, Supply, verifier};
use crate::error::{Class, Fault, Outcome};
use crate::model::{
    Change, Constraint, Obligation, Observation, Plan, Reassignment, Seat, Snapshot, State,
};
use crate::store::Store;
use crate::view::hash::digest256;
use delivery::confirmed;
use serde::Serialize;

pub struct Reassign {
    pub obligation: u64,
    pub binding: u64,
    pub supply: Constraint,
}

struct Prepared {
    plan: Plan,
    request: Request,
    offer: Offer,
}

#[derive(Serialize)]
struct Evidence<'a> {
    version: &'a str,
    obligation: &'a Obligation,
    source: Option<&'a Obligation>,
    seat: &'a Seat,
    distinct: bool,
    sequence: u64,
    revisions: Vec<(&'a str, u64)>,
    observations: Vec<&'a Observation>,
    supply: &'a Constraint,
    candidate: &'a Snapshot,
    workspace: String,
}

impl Store {
    pub fn preview(&self, request: &Reassign) -> Outcome<Plan> {
        self.prepare(request).map(|ready| ready.plan)
    }

    pub fn reassign(&mut self, request: &Reassign, confirmation: &str) -> Outcome<Reassignment> {
        if let Some(receipt) = self.ledger.reassignments.get(confirmation) {
            let plan = &receipt.plan;
            if (plan.obligation, plan.previous, &plan.requested)
                == (request.obligation, request.binding, &request.supply)
            {
                return Ok(receipt.clone());
            }
            return Err(conflict("confirmation belongs to a different request"));
        }
        let Prepared {
            plan,
            request,
            mut offer,
        } = self.prepare(request)?;
        if plan.confirmation != confirmation {
            return Err(conflict("reassignment preview is out of date"));
        }
        self.revoke(&plan.formation, &plan.seat)?;
        offer.selection.source = crate::model::Provenance::Reassignment;
        offer.selection.route = crate::model::Method::Reassign;
        let pin = plan.candidate.clone();
        let binding = self.install(request, offer, Some(Constraint::Pin(pin.clone())))?;
        let seat = self.slot(&plan.formation, &plan.seat)?;
        seat.vendor = None;
        seat.pin = Some(pin);
        seat.template = Some(plan.template.clone());
        seat.cwd = Some(plan.cwd.clone());
        if let Some(ob) = self.ledger.obligations.get_mut(&plan.obligation)
            && ob.state == State::Blocked
            && ob.refusal.is_some()
        {
            ob.state = State::Pending;
            ob.verdict = None;
            ob.refusal = None;
            let block = ob.blocks.keys().next_back().copied();
            self.transition(
                plan.obligation,
                Some(binding.id),
                Change::Resumed { block, post: None },
            )?;
        }
        let receipt = Reassignment {
            plan,
            binding: binding.id,
        };
        self.ledger
            .reassignments
            .insert(confirmation.to_owned(), receipt.clone());
        Ok(receipt)
    }

    fn prepare(&self, change: &Reassign) -> Outcome<Prepared> {
        let ob = self
            .ledger
            .obligations
            .get(&change.obligation)
            .ok_or_else(|| {
                Fault::new(Class::Missing, "unknown obligation; check formation status")
            })?;
        if !eligible(ob) {
            return Err(Fault::new(
                Class::Conflict,
                "obligation is not pending and unfulfilled; inspect its state and resolve any hold first",
            ));
        }
        let form = self.opened(&ob.formation)?;
        if self.ledger.obligations.values().any(|other| {
            other.id != ob.id
                && (&other.formation, &other.seat) == (&ob.formation, &ob.seat)
                && matches!(other.state, State::Pending | State::Blocked)
        }) {
            return Err(Fault::new(
                Class::Conflict,
                "seat holds other open obligations; resolve them before moving this obligation",
            ));
        }
        let slot = form
            .seats
            .get(&ob.seat)
            .ok_or_else(|| conflict("seat is missing"))?;
        let old = slot
            .current
            .and_then(|cur| slot.history.iter().find(|binding| binding.id == cur))
            .or_else(|| slot.history.last().filter(|_| slot.current.is_none()))
            .filter(|binding| binding.id == change.binding)
            .ok_or_else(|| conflict("seat binding changed"))?;
        if old.survey || old.depth != 1 || old.sponsor.is_some() {
            return Err(Fault::new(
                Class::Policy,
                "scout bindings cannot be reassigned; inspect the scout obligation or use formation assist --takeover to assume sponsorship",
            ));
        }
        if self.owed(&ob.formation, old.id) {
            return Err(Fault::new(
                Class::Conflict,
                "binding sponsors open scout obligations; resolve or take them over before reassignment",
            ));
        }
        let observations: Vec<_> = self
            .ledger
            .observations
            .iter()
            .filter(|o| {
                o.formation == ob.formation
                    && o.seat == ob.seat
                    && o.obligation.is_none_or(|id| id == ob.id)
            })
            .collect();
        let latest = confirmed(&slot.history, &observations, ob.id, old)?;
        let snap = &old.snapshot;
        let cwd = snap
            .cwd
            .as_ref()
            .or(slot.cwd.as_ref())
            .ok_or_else(|| conflict("original worktree is unknown"))?;
        if slot.cwd.as_ref().is_some_and(|saved| saved != cwd)
            || slot.template.as_ref().is_some_and(|t| t != &snap.template)
            || slot.tier.is_some_and(|tier| tier != snap.tier)
        {
            return Err(conflict("binding differs from the deployed seat profile"));
        }
        if slot.role != old.role {
            return Err(conflict("binding differs from the deployed seat role"));
        }
        if verifier(slot) {
            let profile = Profile {
                formation: &ob.formation,
                seat: &ob.seat,
                template: &snap.template,
                tier: Some(snap.tier),
                cwd,
            };
            let (template, tier, worktree) = required(self, &profile, &ob.seat, slot);
            if template != snap.template || tier != snap.tier || &worktree != cwd {
                return Err(conflict(
                    "binding differs from the verifier's required profile",
                ));
            }
        }
        let request = Request {
            formation: ob.formation.clone(),
            seat: ob.seat.clone(),
            worker: format!("{}-{}", ob.seat, self.ledger.counter.saturating_add(1)),
            role: Some(old.role.clone()),
            template: snap.template.clone(),
            tier: Some(snap.tier),
            pin: None,
            entry: "resident".to_owned(),
            confirmed: None,
            session: None,
            cwd: Some(cwd.clone()),
            distinct: form.distinct,
        };
        self.guard(&ob.formation, &ob.seat, &request.worker)?;
        let source = ob
            .against
            .map(|id| self.origin(&ob.formation, id))
            .transpose()?;
        let avoid = self.contrast(&ob.formation, &ob.seat, form.distinct);
        let offer = self
            .select(
                &request,
                Supply::from(&change.supply),
                (&avoid, None),
                (snap.tier, form.distinct),
            )
            .map_err(|err| {
                Fault::new(
                    err.class,
                    format!("{}; inspect template, lineage and quota, then preview an eligible candidate", err.detail),
                )
            })?;
        let revisions = self
            .ledger
            .materials
            .get(&ob.formation)
            .into_iter()
            .flatten()
            .filter_map(|(name, versions)| {
                versions
                    .last_key_value()
                    .map(|(rev, _)| (name.as_str(), *rev))
            })
            .collect();
        let delivery = latest.map(|item| item.delivery);
        let observation = latest.map(|item| item.id);
        let proof = serde_json::to_vec(&Evidence {
            version: "reassign/v1",
            obligation: ob,
            source,
            seat: slot,
            distinct: form.distinct,
            sequence: form.sequence,
            revisions,
            observations,
            supply: &change.supply,
            candidate: &offer.snapshot,
            workspace: workspace::seal(cwd)?,
        })
        .map_err(|err| Fault::new(Class::State, err.to_string()))?;
        let plan = Plan {
            confirmation: digest256(&proof),
            obligation: ob.id,
            formation: ob.formation.clone(),
            seat: ob.seat.clone(),
            duty: ob.duty,
            role: old.role.clone(),
            template: snap.template.clone(),
            tier: snap.tier,
            cwd: cwd.clone(),
            distinct: form.distinct,
            previous: old.id,
            deployment: slot.supply().constraint(),
            prior: Some((snap.vendor, snap.model.clone(), snap.effort.clone())),
            delivery,
            observation,
            requested: change.supply.clone(),
            candidate: (
                offer.snapshot.vendor,
                offer.snapshot.model.clone(),
                offer.snapshot.effort.clone(),
            ),
        };
        Ok(Prepared {
            plan,
            request,
            offer,
        })
    }
}

fn eligible(ob: &Obligation) -> bool {
    if ob.author.is_some() {
        return false;
    }
    match ob.state {
        State::Pending => ob.verdict.is_none(),
        State::Blocked => ob.refusal.is_some(),
        _ => false,
    }
}

fn conflict(detail: &str) -> Fault {
    Fault::new(
        Class::Conflict,
        format!("{detail}; inspect formation status and preview again"),
    )
}
