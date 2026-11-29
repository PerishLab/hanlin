use hanlin::board::{Review, Submit, Task};
use hanlin::engine::Assign;
use hanlin::error::Class;
use hanlin::model::{Candidate, Duty, Policy, Tier, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use tempfile::tempdir;

fn cand(vendor: Vendor, model: &str, healthy: bool) -> Candidate {
    Candidate {
        vendor,
        model: model.to_owned(),
        effort: None,
        healthy,
    }
}

fn assign(form: &str, seat: &str, worker: &str, tpl: &str) -> Assign {
    Assign {
        formation: form.to_owned(),
        seat: seat.to_owned(),
        worker: worker.to_owned(),
        role: None,
        template: tpl.to_owned(),
        tier: None,
        pin: None,
        entry: "resident".to_owned(),
        confirmed: None,
        session: None,
        cwd: None,
        distinct: true,
    }
}

fn task(form: &str, seat: &str, duty: Duty, against: Option<u64>) -> Task {
    Task {
        formation: form.to_owned(),
        seat: seat.to_owned(),
        duty,
        summary: "work".to_owned(),
        post: None,
        artifact: None,
        against,
    }
}

#[test]
fn unhealthyreuse() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        for name in ["dual", "dual2"] {
            s.define(Spec {
                name: name.to_owned(),
                summary: "two".to_owned(),
                tier: Tier::Standard,
                supply: vec![
                    cand(Vendor::Agy, "m1", true),
                    cand(Vendor::Codex, "m2", true),
                ],
                policy: Some(Policy::Autonomous),
            })?;
        }
        s.create(
            "f1",
            "reuse",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let ba = s.bind(assign("f1", "author", "wa", "dual"))?;
        let bv = s.bind(assign("f1", "verifier", "wv", "dual"))?;
        assert_eq!(
            (ba.snapshot.vendor, bv.snapshot.vendor),
            (Vendor::Agy, Vendor::Codex)
        );
        assert_eq!(
            s.bind(assign("f1", "verifier", "wv", "dual2"))
                .expect_err("different template")
                .class,
            Class::Conflict
        );

        s.health("dual", Vendor::Codex, false)?;
        let eidem = s
            .bind(assign("f1", "verifier", "wv", "dual2"))
            .expect_err("unhealthy original");
        assert_eq!(eidem.class, Class::Policy);

        let ob = s.assign(task("f1", "author", Duty::Implement, None))?;
        s.submit(Submit {
            obligation: ob.id,
            binding: ba.id,
            artifact: "art:1".to_owned(),
            post: None,
        })?;
        let ev = s
            .assign(task("f1", "verifier", Duty::Verify, Some(ob.id)))
            .expect_err("unhealthy verify assign");
        assert_eq!(ev.class, Class::Policy);

        s.health("dual", Vendor::Codex, true)?;
        s.create(
            "f2",
            "judge",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let ba2 = s.bind(assign("f2", "author", "wa2", "dual"))?;
        let bv2 = s.bind(assign("f2", "verifier", "wv2", "dual"))?;
        let ob2 = s.assign(task("f2", "author", Duty::Implement, None))?;
        s.submit(Submit {
            obligation: ob2.id,
            binding: ba2.id,
            artifact: "art:2".to_owned(),
            post: None,
        })?;
        let vo = s.assign(task("f2", "verifier", Duty::Verify, Some(ob2.id)))?;
        s.health("dual", Vendor::Codex, false)?;
        let ef = s
            .flight("f2", "verifier", (bv2.id, vo.id))
            .expect_err("unhealthy verify flight");
        assert_eq!(ef.class, Class::Policy);
        assert!(
            s.inspect("f2")?
                .seats
                .into_iter()
                .find(|x| x.seat == "verifier")
                .and_then(|x| x.active)
                .expect("active")
                .inflight
                .is_empty()
        );
        let ej = s
            .judge(Review {
                obligation: vo.id,
                binding: Some(bv2.id),
                approved: true,
                detail: "ok".to_owned(),
                repair: None,
            })
            .expect_err("unhealthy verify judge");
        assert_eq!(ej.class, Class::Policy);
        Ok(())
    })
    .expect("unhealthyreuse");
}
