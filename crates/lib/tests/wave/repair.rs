use hanlin::board::{Review, Submit, Task};
use hanlin::daemon::{Config, provision};
use hanlin::engine::Assign;
use hanlin::model::{Candidate, Duty, Policy, State, Tier, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use std::path::PathBuf;
use tempfile::tempdir;

fn cand(vendor: Vendor, model: &str) -> Candidate {
    Candidate {
        vendor,
        model: model.to_owned(),
        effort: None,
        healthy: true,
    }
}

fn dual(name: &str, tier: Tier) -> Spec {
    Spec {
        name: name.to_owned(),
        summary: "coding".to_owned(),
        tier: Some(tier),
        supply: vec![cand(Vendor::Agy, "m1"), cand(Vendor::Codex, "m2")],
        charter: None,
        policy: Some(Policy::Autonomous),
    }
}

fn assign(seat: &str, worker: &str, tpl: &str, tier: Tier) -> Assign {
    Assign {
        formation: "f1".to_owned(),
        seat: seat.to_owned(),
        worker: worker.to_owned(),
        role: None,
        template: tpl.to_owned(),
        tier: Some(tier),
        pin: None,
        entry: "resident".to_owned(),
        confirmed: None,
        session: None,
        cwd: None,
        distinct: true,
    }
}

#[test]
fn driftjudge() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(dual("old", Tier::Standard))?;
        s.define(dual("new", Tier::Light))?;
        s.create(
            "f1",
            "g",
            vec![
                ("one".to_owned(), "author".to_owned()),
                ("verifier-one".to_owned(), "verifier".to_owned()),
            ],
        )?;
        s.setdistinct("f1", true)?;
        let mut a = assign("one", "wa", "old", Tier::Standard);
        a.pin = Some((Vendor::Agy, "m1".to_owned(), None));
        let ba = s.bind(a)?;
        let bv = s.bind(assign("verifier-one", "wv", "old", Tier::Standard))?;
        assert_eq!(bv.snapshot.vendor, Vendor::Codex);
        s.health("old", Vendor::Codex, false)?;
        s.release("f1", "one", ba.id)?;
        let mut next = assign("one", "wa2", "new", Tier::Light);
        next.pin = Some((Vendor::Agy, "m1".to_owned(), None));
        let light = s.bind(next)?;
        let ob = s.assign(Task {
            formation: "f1".to_owned(),
            seat: "one".to_owned(),
            duty: Duty::Implement,
            summary: "work".to_owned(),
            post: None,
            artifact: None,
            against: None,
        })?;
        s.submit(Submit {
            obligation: ob.id,
            binding: light.id,
            artifact: "art:one".to_owned(),
            post: None,
        })?;
        let fault = provision(
            s,
            &Config {
                home: dir.path().to_path_buf(),
                formation: "f1".to_owned(),
                cwd: dir.path().to_path_buf(),
                template: "new".to_owned(),
                tier: Tier::Light,
                exe: PathBuf::from("hanlin"),
                idle: 1,
            },
        )?;
        assert!(fault.is_none());
        let view = s.inspect("f1")?;
        let vslot = view
            .seats
            .iter()
            .find(|slot| slot.seat == "verifier-one")
            .expect("vseat");
        let vb = vslot.active.as_ref().expect("vb");
        assert_eq!(vb.snapshot.template, "new");
        assert_eq!(vb.snapshot.tier, Tier::Light);
        assert_eq!(vb.snapshot.vendor, Vendor::Codex);
        let vid = view
            .waiting
            .iter()
            .find(|o| o.duty == Duty::Verify)
            .expect("verify")
            .id;
        s.judge(Review {
            obligation: vid,
            binding: Some(vb.id),
            approved: true,
            detail: "ok".to_owned(),
            repair: None,
        })?;
        let done = s.inspect("f1")?;
        assert!(done.waiting.is_empty());
        assert!(done.reviews.iter().all(|o| o.state == State::Approved));
        Ok(())
    })
    .expect("driftjudge");
}
