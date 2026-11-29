use hanlin::board::{Draft, Review, Submit, Task};
use hanlin::engine::Assign;
use hanlin::error::Class;
use hanlin::model::{
    Activity, Candidate, Delivery, Duty, Lifecycle, Observation, Policy, State, Vendor,
};
use hanlin::store::Store;
use hanlin::template::Spec;
use std::collections::BTreeSet;
use tempfile::tempdir;

fn cand(vendor: Vendor, model: &str) -> Candidate {
    Candidate {
        vendor,
        model: model.to_owned(),
        healthy: true,
    }
}

fn setup(store: &mut Store, form: &str) -> u64 {
    if !store.ledger().templates.contains_key("core") {
        store
            .define(Spec {
                name: "core".to_owned(),
                summary: "coding".to_owned(),
                supply: vec![
                    cand(Vendor::Agy, "gemini-4-hydrogen-high"),
                    cand(Vendor::Codex, "gpt-6.2-sol"),
                ],
                policy: Policy::Autonomous,
            })
            .expect("tpl");
    }
    store
        .create(
            form,
            "goal",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )
        .expect("create");
    store
        .bind(Assign {
            formation: form.to_owned(),
            seat: "author".to_owned(),
            worker: format!("w-{form}"),
            role: None,
            template: "core".to_owned(),
            pin: None,
            entry: "agy-acp".to_owned(),
            confirmed: None,
            session: None,
            cwd: None,
            distinct: false,
        })
        .expect("bind")
        .id
}

#[test]
fn inflight() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        let bid = setup(s, "f1");
        let o1 = s.assign(Task {
            formation: "f1".to_owned(),
            seat: "author".to_owned(),
            duty: Duty::Implement,
            summary: "build".to_owned(),
            post: None,
            artifact: None,
            against: None,
        })?;
        s.flight("f1", "author", (bid, o1.id))?;
        let pre = s.inspect("f1")?.seats[0].active.clone().expect("b");
        assert_eq!(
            (pre.activity, pre.inflight),
            (Activity::Idle, BTreeSet::from([o1.id]))
        );
        s.observe(Observation {
            id: 0,
            formation: "f1".to_owned(),
            seat: "author".to_owned(),
            binding: bid,
            obligation: Some(o1.id),
            delivery: Delivery::Started,
            detail: "dispatched".to_owned(),
        })?;
        let p = s.publish(Draft {
            formation: "f1".to_owned(),
            author: "coordinator".to_owned(),
            binding: None,
            key: "q1".to_owned(),
            body: "status?".to_owned(),
            mentions: vec!["author".to_owned()],
            reply: true,
        })?;
        let o2 = s
            .ledger()
            .obligations
            .values()
            .find(|o| o.formation == "f1" && o.post == Some(p.sequence))
            .expect("decide created even when busy")
            .clone();
        assert_eq!((o2.duty, o2.state), (Duty::Decide, State::Pending));
        s.observe(Observation {
            id: 0,
            formation: "f1".to_owned(),
            seat: "author".to_owned(),
            binding: bid,
            obligation: Some(o2.id),
            delivery: Delivery::Queued,
            detail: "busy_append".to_owned(),
        })?;
        let b = s.inspect("f1")?.seats[0].active.clone().expect("b");
        assert_eq!(b.inflight, BTreeSet::from([o1.id, o2.id]));

        s.submit(Submit {
            obligation: o1.id,
            binding: bid,
            artifact: "art:1".to_owned(),
            post: None,
        })?;
        let b = s.inspect("f1")?.seats[0].active.clone().expect("b");
        assert_eq!(b.inflight, BTreeSet::from([o2.id]));

        s.submit(Submit {
            obligation: o2.id,
            binding: bid,
            artifact: "ans:1".to_owned(),
            post: None,
        })?;
        let b = s.inspect("f1")?.seats[0].active.clone().expect("b");
        assert!(b.inflight.is_empty());

        let st = s.stale("f1", "author", bid)?;
        assert_eq!(
            (st.lifecycle, st.activity),
            (Lifecycle::Stale, Activity::Unknown)
        );
        Ok(())
    })
    .expect("inflight");
}

#[test]
fn boundaries() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        let b1 = setup(s, "f1");
        let o1 = s.assign(Task {
            formation: "f1".to_owned(),
            seat: "author".to_owned(),
            duty: Duty::Implement,
            summary: "build".to_owned(),
            post: None,
            artifact: None,
            against: None,
        })?;
        s.submit(Submit {
            obligation: o1.id,
            binding: b1,
            artifact: "art:1".to_owned(),
            post: None,
        })?;
        let v1 = s.assign(Task {
            formation: "f1".to_owned(),
            seat: "verifier".to_owned(),
            duty: Duty::Verify,
            summary: "audit".to_owned(),
            post: None,
            artifact: None,
            against: Some(o1.id),
        })?;
        let bv1 = s
            .bind(Assign {
                formation: "f1".to_owned(),
                seat: "verifier".to_owned(),
                worker: "v-f1".to_owned(),
                role: None,
                template: "core".to_owned(),
                pin: None,
                entry: "codex-app".to_owned(),
                confirmed: None,
                session: None,
                cwd: None,
                distinct: false,
            })?
            .id;
        s.judge(Review {
            obligation: v1.id,
            binding: Some(bv1),
            approved: true,
            detail: "ok".to_owned(),
            repair: None,
        })?;
        s.close("f1")?;

        let errp = s
            .publish(Draft {
                formation: "f1".to_owned(),
                author: "coordinator".to_owned(),
                binding: None,
                key: "k-closed".to_owned(),
                body: "passive".to_owned(),
                mentions: Vec::new(),
                reply: false,
            })
            .expect_err("closed publish");
        assert_eq!(errp.class, Class::Policy);
        let erra = s
            .assign(Task {
                formation: "f1".to_owned(),
                seat: "author".to_owned(),
                duty: Duty::Implement,
                summary: "late".to_owned(),
                post: None,
                artifact: None,
                against: None,
            })
            .expect_err("closed assign");
        assert_eq!(erra.class, Class::Policy);
        s.revoke("f1", "author")?;
        let errb = s
            .bind(Assign {
                formation: "f1".to_owned(),
                seat: "author".to_owned(),
                worker: "w-new".to_owned(),
                role: None,
                template: "core".to_owned(),
                pin: None,
                entry: "agy-acp".to_owned(),
                confirmed: None,
                session: None,
                cwd: None,
                distinct: false,
            })
            .expect_err("closed bind");
        assert_eq!(errb.class, Class::Policy);
        let errs = s
            .submit(Submit {
                obligation: o1.id,
                binding: b1,
                artifact: "x".to_owned(),
                post: None,
            })
            .expect_err("closed submit");
        assert_eq!(errs.class, Class::Policy);
        let errj = s
            .judge(Review {
                obligation: v1.id,
                binding: Some(bv1),
                approved: true,
                detail: "x".to_owned(),
                repair: None,
            })
            .expect_err("closed judge");
        assert_eq!(errj.class, Class::Policy);

        assert!(s.inspect("f1")?.formation == "f1");
        assert!(s.inbox("f1", "author", false)?.posts.is_empty());

        setup(s, "f2");
        let cross = s
            .assign(Task {
                formation: "f2".to_owned(),
                seat: "verifier".to_owned(),
                duty: Duty::Verify,
                summary: "cross".to_owned(),
                post: None,
                artifact: None,
                against: Some(o1.id),
            })
            .expect_err("cross against");
        assert_eq!(cross.class, Class::Policy);
        assert!(cross.detail.contains("another formation"));
        Ok(())
    })
    .expect("boundaries");

    let jdir = tempdir().expect("tempdir");
    let raw = r#"{"version":1,"revision":1,"counter":10,"templates":{},"formations":{"f1":{"id":"f1","goal":"g","status":"open","sequence":0,"seats":{}},"f2":{"id":"f2","goal":"g","status":"open","sequence":0,"seats":{"verifier":{"name":"verifier","role":"verifier","current":null,"history":[]}}}},"posts":[],"cursors":{},"obligations":{"1":{"id":1,"formation":"f1","seat":"author","duty":"implement","state":"submitted","summary":"s","post":null,"artifact":"a","against":null,"author":null,"worker":null,"verdict":null},"2":{"id":2,"formation":"f2","seat":"verifier","duty":"verify","state":"pending","summary":"v","post":null,"artifact":"a","against":1,"author":null,"worker":null,"verdict":null}},"observations":[]}"#;
    std::fs::write(jdir.path().join("ledger.json"), raw).expect("write");
    let err = Store::mutate(jdir.path(), |s| {
        s.judge(Review {
            obligation: 2,
            binding: None,
            approved: true,
            detail: "ok".to_owned(),
            repair: None,
        })
    })
    .expect_err("cross judge");
    assert_eq!(err.class, Class::Policy);
    assert!(err.detail.contains("another formation"));
}
