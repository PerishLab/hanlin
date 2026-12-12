mod authority;
mod praise;

use hanlin::board::{Evaluation, Review, Submit, Task};
use hanlin::daemon::promote;
use hanlin::engine::Request;
use hanlin::error::{Class, Outcome};
use hanlin::model::{
    Candidate, Classification, Delivery, Duty, Evaluator, Observation, Proof, Tier, Vendor,
};
use hanlin::store::Store;
use hanlin::template::Spec;
use hanlin::view::{Probe, evaluation::Scope};
use std::path::Path;

struct Fixture<'a>(&'a mut Store);

struct Case {
    root: u64,
    initial: u64,
    next: u64,
    started: u64,
}

impl Fixture<'_> {
    fn create(&mut self) -> Outcome<()> {
        self.0.define(Spec {
            name: "craft".into(),
            summary: String::new(),
            tier: None,
            charter: None,
            supply: vec![Candidate {
                vendor: Vendor::Codex,
                model: "requested".into(),
                effort: None,
                healthy: true,
            }],
            policy: None,
        })?;
        self.0.create(
            "work",
            "evaluate",
            [
                ("author", "author"),
                ("verifier", "verifier"),
                ("scout", "research"),
                ("peer", "author"),
            ]
            .into_iter()
            .map(|(seat, role)| (seat.into(), role.into()))
            .collect(),
        )?;
        Ok(())
    }

    fn bind(&mut self, seat: &str, worker: &str) -> Outcome<u64> {
        self.0
            .bind(Request {
                formation: "work".into(),
                seat: seat.into(),
                worker: worker.into(),
                role: None,
                template: "craft".into(),
                tier: Some(Tier::Standard),
                pin: None,
                entry: "codex".into(),
                confirmed: Some(worker.into()),
                session: None,
                cwd: None,
                distinct: false,
            })
            .map(|binding| binding.id)
    }

    fn observe(&mut self, binding: u64, ob: u64, delivery: Delivery) -> Outcome<u64> {
        self.0
            .observe(Observation {
                id: 0,
                formation: "work".into(),
                seat: "author".into(),
                binding,
                obligation: Some(ob),
                delivery,
                detail: "isolated receipt".into(),
                usage: None,
                elapsed: None,
                at: None,
            })
            .map(|item| item.id)
    }

    fn root(&mut self, documented: bool) -> Outcome<u64> {
        self.0
            .place(
                Task {
                    formation: "work".into(),
                    seat: "author".into(),
                    duty: Duty::Implement,
                    summary: "implement".into(),
                    post: None,
                    artifact: None,
                    against: None,
                },
                None,
                documented,
            )
            .map(|ob| ob.id)
    }

    fn submit(&mut self, obligation: u64, binding: u64) -> Outcome<()> {
        self.0.submit(Submit {
            obligation,
            binding,
            artifact: "deliverable".into(),
            post: None,
        })?;
        Ok(())
    }

    fn verify(&mut self, target: u64, binding: u64, approve: bool) -> Outcome<u64> {
        let obligation = self.follow(target, Duty::Verify);
        self.0
            .judge(Review {
                obligation,
                binding: Some(binding),
                approved: approve,
                detail: "artifact verdict".into(),
                repair: (!approve).then(|| "author".into()),
            })
            .map(|ob| ob.id)
    }

    fn follow(&mut self, target: u64, duty: Duty) -> u64 {
        promote(self.0, "work").expect("promote");
        self.0
            .ledger()
            .obligations
            .values()
            .find(|ob| ob.duty == duty && ob.against == Some(target))
            .expect("linked obligation")
            .id
    }
}

fn change(target: (u64, u64), key: &str, proof: Proof) -> Evaluation {
    Evaluation {
        obligation: target.0,
        actor: None,
        subject: target.1,
        key: key.into(),
        classification: Classification::Defect,
        defect: Some("coverage".into()),
        detail: "Omitted an explicitly required case".into(),
        proof,
        supersedes: None,
    }
}

fn approve(home: &Path) -> Outcome<Case> {
    Store::mutate(home, |s| {
        let mut f = Fixture(s);
        f.create()?;
        let first = f.bind("author", "initial-model")?;
        let verifier = f.bind("verifier", "review-model")?;
        let root = f.root(true)?;
        let started = f.observe(first, root, Delivery::Started)?;
        f.0.evaluate(change(
            (root, first),
            "coverage",
            Proof::Observation(started),
        ))?;
        f.0.release("work", "author", first)?;
        let next = f.bind("author", "replacement-model")?;
        f.submit(root, next)?;
        let rejected = f.verify(root, verifier, false)?;
        let repair = f.follow(rejected, Duty::Repair);
        f.submit(repair, next)?;
        let approved = f.verify(repair, verifier, true)?;
        let mut peer = change((repair, next), "followup", Proof::Submission);
        assert_eq!(
            f.0.evaluate(peer).expect_err("root is upstream").class,
            Class::Policy
        );
        peer = change((repair, next), "followup", Proof::Submission);
        peer.actor = Some(verifier);
        peer.classification = Classification::Exploration;
        peer.defect = None;
        assert_eq!(f.0.evaluate(peer)?.evaluator, Evaluator::Binding(verifier));
        let mut reviewed = change((approved, verifier), "review", Proof::Judgment);
        reviewed.classification = Classification::Exploration;
        reviewed.defect = None;
        assert_eq!(f.0.evaluate(reviewed)?.evaluator, Evaluator::Coordinator);
        Ok(Case {
            root,
            initial: first,
            next,
            started,
        })
    })
}

#[test]
fn lineage() {
    let dir = tempfile::tempdir().expect("temporary home");
    let Case {
        root,
        initial: first,
        next,
        started,
    } = approve(dir.path()).expect("approved repair");
    Store::mutate(dir.path(), |s| {
        let late = Fixture(s).observe(first, root, Delivery::Completed)?;
        let coverage = s.evaluate(change(
            (root, first),
            "coverage",
            Proof::Observation(started),
        ))?;
        let mut timeout = change((root, first), "timeout", Proof::Observation(late));
        timeout.detail = "Retry loop exceeded the agreed time budget".into();
        timeout.defect = Some("execution".into());
        let second = s.evaluate(timeout)?;
        assert_eq!(coverage.proof, Proof::Observation(started));
        assert_ne!(coverage.id, second.id);
        let report = s.evaluations(Scope {
            original: Some(root),
            ..Scope::default()
        })?;
        assert_eq!(report.enrolled, 1);
        assert_eq!(report.counts.affected, 1);
        assert_eq!(report.counts.events[&Classification::Defect], 2);
        assert_eq!(
            report.counts.defects,
            [("coverage".into(), 1), ("execution".into(), 1)].into()
        );
        assert!(
            report
                .samples
                .iter()
                .filter(|sample| sample.binding == Some(next))
                .all(|sample| sample
                    .assessments
                    .iter()
                    .all(|item| item.classification != Classification::Defect))
        );
        let mut fix = change((root, first), "timeout", Proof::Observation(late));
        fix.supersedes = Some(second.id);
        fix.classification = Classification::Runtime;
        fix.defect = None;
        fix.detail = "Review identified the timeout as a runtime fault".into();
        let corrected = s.evaluate(fix)?;
        assert_eq!(corrected.supersedes, Some(second.id));
        let report = s.evaluations(Scope::default())?;
        assert_eq!(report.counts.affected, 1);
        assert_eq!(report.counts.events[&Classification::Defect], 1);
        assert_eq!(report.counts.events[&Classification::Runtime], 1);
        assert_eq!(report.counts.defects, [("coverage".into(), 1)].into());
        let prior = report
            .samples
            .iter()
            .find(|item| item.binding == Some(first))
            .expect("historical subject");
        assert_eq!(
            prior.band.as_ref().and_then(|band| band.actual.as_deref()),
            Some("initial-model")
        );
        assert!(prior.assessments.contains(&second));
        assert!(prior.assessments.contains(&corrected));
        assert_eq!(
            s.trace(Probe {
                formation: Some("work".into()),
                ..Probe::default()
            })?
            .responsibility
            .expect("responsibility")
            .counts
            .replacement,
            1
        );
        Ok(())
    })
    .expect("late record and correction");
}
