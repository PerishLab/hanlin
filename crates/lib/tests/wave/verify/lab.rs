use super::super::assign;
use hanlin::board::{Order, Review, Submit, Task};
use hanlin::error::Outcome;
use hanlin::model::{Candidate, Delivery, Duty, Observation, Policy, Relief, Tier, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;

pub(super) const SCOPE: &str = "scope-187";
pub(super) const OBJECT: &str = "object-187";

pub(super) struct Lab<'a>(pub &'a mut Store);

pub(super) struct Case {
    pub delivery: u64,
    pub review: u64,
    pub substitute: u64,
    pub verifier: u64,
}

impl Lab<'_> {
    pub(super) fn open(&mut self, form: &str) -> Outcome<()> {
        self.0.define(supply())?;
        if self.0.ledger().formations.contains_key(form) {
            return Ok(());
        }
        self.0.create(
            form,
            "goal",
            vec![
                ("author".into(), "author".into()),
                ("verifier".into(), "verifier".into()),
            ],
        )?;
        Ok(())
    }

    pub(super) fn bind(&mut self, form: &str, name: &str, worker: &str) -> Outcome<u64> {
        self.pin(form, name, worker, Vendor::Codex)
    }

    pub(super) fn pin(
        &mut self,
        form: &str,
        name: &str,
        worker: &str,
        vendor: Vendor,
    ) -> Outcome<u64> {
        let mut req = assign(form);
        req.seat = name.into();
        req.worker = worker.into();
        req.tier = Some(Tier::Standard);
        req.pin = Some((vendor, model(vendor).into(), None));
        self.0.bind(req).map(|item| item.id)
    }

    pub(super) fn watch(
        &mut self,
        binding: u64,
        obligation: u64,
        delivery: Delivery,
    ) -> Outcome<()> {
        let (form, seat) = {
            let ob = self
                .0
                .ledger()
                .obligations
                .get(&obligation)
                .expect("obligation");
            (ob.formation.clone(), ob.seat.clone())
        };
        self.0.observe(Observation {
            id: 0,
            formation: form,
            seat,
            binding,
            obligation: Some(obligation),
            delivery,
            detail: "network down".into(),
            usage: None,
            elapsed: None,
            at: None,
        })?;
        Ok(())
    }

    pub(super) fn submit(&mut self, obligation: u64, binding: u64, artifact: &str) -> Outcome<()> {
        self.0.submit(Submit {
            obligation,
            binding,
            artifact: artifact.into(),
            post: None,
        })?;
        Ok(())
    }

    pub(super) fn assign(
        &mut self,
        form: &str,
        duty: Duty,
        summary: &str,
        against: Option<u64>,
    ) -> Outcome<u64> {
        let seat = if duty == Duty::Verify {
            "verifier"
        } else {
            "author"
        };
        Ok(self
            .0
            .assign(Task {
                formation: form.into(),
                seat: seat.into(),
                duty,
                summary: summary.into(),
                post: None,
                artifact: None,
                against,
            })?
            .id)
    }

    pub(super) fn approve(&mut self, form: &str, author: &str, verifier: &str) -> Outcome<u64> {
        let author = self.bind(form, "author", author)?;
        let verifier = self.bind(form, "verifier", verifier)?;
        let item = self.assign(form, Duty::Implement, SCOPE, None)?;
        self.submit(item, author, OBJECT)?;
        let review = self.assign(form, Duty::Verify, "review", Some(item))?;
        self.0.judge(Review {
            obligation: review,
            binding: Some(verifier),
            approved: true,
            detail: "independent approval".into(),
            repair: None,
        })?;
        Ok(review)
    }

    pub(super) fn order(&mut self, obligation: u64, substitute: u64, key: &str) -> Outcome<Relief> {
        self.0.relieve(Order {
            obligation,
            substitute,
            reason: format!("checked {key}"),
            key: key.into(),
        })
    }

    pub(super) fn stalled(&mut self) -> Outcome<Case> {
        self.open("old")?;
        self.open("new")?;
        let author = self.bind("old", "author", "author-old")?;
        let verifier = self.bind("old", "verifier", "verifier-old")?;
        let item = self.assign("old", Duty::Implement, SCOPE, None)?;
        self.submit(item, author, OBJECT)?;
        let review = self.assign("old", Duty::Verify, "review", Some(item))?;
        self.watch(verifier, review, Delivery::Failed)?;
        let substitute = self.approve("new", "author-new", "verifier-new")?;
        Ok(Case {
            delivery: item,
            review,
            substitute,
            verifier,
        })
    }

    pub(super) fn decide(&self, form: &str) -> u64 {
        self.0
            .ledger()
            .obligations
            .values()
            .find(|item| item.formation == form && item.duty == Duty::Decide)
            .expect("decide")
            .id
    }
}

fn supply() -> Spec {
    Spec {
        name: "core".into(),
        summary: "coding".into(),
        tier: Some(Tier::Standard),
        supply: vec![
            candidate(Vendor::Codex, "gpt-5"),
            candidate(Vendor::Grok, "grok-4"),
        ],
        charter: None,
        policy: Some(Policy::Autonomous),
    }
}

fn candidate(vendor: Vendor, model: &str) -> Candidate {
    Candidate {
        vendor,
        model: model.into(),
        effort: None,
        healthy: true,
    }
}

fn model(vendor: Vendor) -> &'static str {
    match vendor {
        Vendor::Codex => "gpt-5",
        Vendor::Grok => "grok-4",
        Vendor::Agy => "gemini-4-hydrogen-high",
        Vendor::Claude => "claude",
        Vendor::Santi => "santi",
    }
}
