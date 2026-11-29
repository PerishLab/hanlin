use hanlin::board::{Draft, Review, Submit, Task};
use hanlin::engine::Assign;
use hanlin::error::Class;
use hanlin::model::{Candidate, Duty, Policy, State, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use std::fs;
use tempfile::tempdir;

fn cand(vendor: Vendor, model: &str, healthy: bool) -> Candidate {
    Candidate {
        vendor,
        model: model.to_owned(),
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
        pin: None,
        entry: "resident".to_owned(),
        confirmed: None,
        session: None,
        cwd: None,
        distinct: false,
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

fn sub(oid: u64, bid: u64, art: &str) -> Submit {
    Submit {
        obligation: oid,
        binding: bid,
        artifact: art.to_owned(),
        post: None,
    }
}

#[test]
fn legacydefaults() {
    let dir = tempdir().expect("tempdir");
    let raw = r#"{"version":1,"revision":3,"counter":5,"templates":{"legacy":{"name":"legacy","summary":"old","supply":[{"vendor":"agy","model":"m1","healthy":true}],"cursor":0}},"formations":{"f1":{"id":"f1","goal":"g","status":"open","sequence":0,"caller":{"vendor":"agy","target":"c1","cursor":0,"digest":null},"seats":{"author":{"name":"author","role":"author","current":1,"history":[{"id":1,"worker":"w1","role":"author","session":null,"lifecycle":"active","activity":"idle","snapshot":{"template":"legacy","vendor":"agy","model":"m1","entry":"agy-acp","confirmed":null}}]}}}},"posts":[],"cursors":{},"obligations":{},"observations":[]}"#;
    fs::write(dir.path().join("ledger.json"), raw).expect("write");
    Store::query(dir.path(), |s| {
        let tpl = s.ledger().templates.get("legacy").expect("tpl");
        assert_eq!(tpl.policy, Policy::Autonomous);
        let v = s.inspect("f1")?;
        let snap = &v.seats[0].active.as_ref().expect("b").snapshot;
        assert_eq!(snap.policy, Policy::Autonomous);
        assert_eq!(v.caller.as_ref().expect("c").error, None);
        assert!(v.closable && v.awaiting.is_empty());
        Ok(())
    })
    .expect("query");
}

#[test]
fn closableanddecide() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(Spec {
            name: "solo".to_owned(),
            summary: "s".to_owned(),
            supply: vec![cand(Vendor::Agy, "m1", true)],
            policy: Policy::Autonomous,
        })?;
        s.create(
            "f1",
            "goal",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        let b = s.bind(assign("f1", "author", "w1", "solo"))?;
        let o1 = s.assign(task("f1", "author", Duty::Implement, None))?;
        s.submit(sub(o1.id, b.id, "art:1"))?;
        let v = s.inspect("f1")?;
        assert!(!v.closable && v.awaiting == vec![o1.id]);
        assert_eq!(
            s.close("f1").expect_err("submitted blocks").class,
            Class::Policy
        );

        s.judge(Review {
            obligation: o1.id,
            binding: None,
            approved: true,
            detail: "ok".to_owned(),
            repair: None,
        })?;
        let post = s.publish(Draft {
            formation: "f1".to_owned(),
            author: "coordinator".to_owned(),
            binding: None,
            key: "q1".to_owned(),
            body: "why?".to_owned(),
            mentions: vec!["author".to_owned()],
            reply: true,
        })?;
        let dec = s
            .ledger()
            .obligations
            .values()
            .find(|o| o.post == Some(post.sequence))
            .expect("decide")
            .clone();
        assert!(!s.inspect("f1")?.closable);
        s.submit(sub(dec.id, b.id, "ans:1"))?;
        let ready = s.inspect("f1")?;
        assert!(ready.closable && ready.awaiting.is_empty());
        let saved = ready.reviews.iter().find(|o| o.id == dec.id).expect("d");
        assert_eq!(saved.state, State::Submitted);
        s.close("f1")?;
        Ok(())
    })
    .expect("closable");
}

#[test]
fn distinctsupply() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(Spec {
            name: "mono".to_owned(),
            summary: "one".to_owned(),
            supply: vec![cand(Vendor::Agy, "m1", true)],
            policy: Policy::Autonomous,
        })?;
        s.define(Spec {
            name: "dual".to_owned(),
            summary: "two".to_owned(),
            supply: vec![
                cand(Vendor::Agy, "m1", true),
                cand(Vendor::Codex, "m2", true),
            ],
            policy: Policy::Inherit,
        })?;
        s.create(
            "f1",
            "d",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let ab = s.bind(assign("f1", "author", "w1", "mono"))?;
        let ob = s.assign(task("f1", "author", Duty::Implement, None))?;
        s.submit(sub(ob.id, ab.id, "a"))?;
        s.assign(task("f1", "verifier", Duty::Verify, Some(ob.id)))?;
        let mut req = assign("f1", "verifier", "w2", "mono");
        req.distinct = true;
        let err = s.bind(req).expect_err("distinct mono");
        assert_eq!(err.class, Class::Policy);
        assert!(err.detail.contains("no distinct-vendor healthy candidate"));

        let same = s.bind(assign("f1", "verifier", "w2", "mono"))?;
        assert_eq!(same.snapshot.vendor, Vendor::Agy);
        s.revoke("f1", "verifier")?;

        let mut dreq = assign("f1", "verifier", "w3", "dual");
        dreq.distinct = true;
        let diff = s.bind(dreq)?;
        assert_eq!(diff.snapshot.vendor, Vendor::Codex);
        assert_eq!(diff.snapshot.policy, Policy::Inherit);
        Ok(())
    })
    .expect("distinct");
}

#[test]
fn strictregressions() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(Spec {
            name: "mono".to_owned(),
            summary: "one".to_owned(),
            supply: vec![cand(Vendor::Agy, "m1", true)],
            policy: Policy::Autonomous,
        })?;
        s.define(Spec {
            name: "dual".to_owned(),
            summary: "two".to_owned(),
            supply: vec![
                cand(Vendor::Agy, "m1", true),
                cand(Vendor::Codex, "m2", true),
            ],
            policy: Policy::Autonomous,
        })?;
        s.create(
            "f1",
            "strict",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("beta".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let mut badpin = assign("f1", "verifier", "w0", "mono");
        badpin.pin = Some((Vendor::Codex, "m2".to_owned()));
        badpin.distinct = true;
        assert_eq!(
            s.bind(badpin).expect_err("out of tpl pin").class,
            Class::Policy
        );

        let ab = s.bind(assign("f1", "author", "w1", "mono"))?;
        let vb = s.bind(assign("f1", "verifier", "w2", "mono"))?;
        let mut idem = assign("f1", "verifier", "w2", "mono");
        idem.distinct = true;
        assert_eq!(
            s.bind(idem).expect_err("idem same vendor").class,
            Class::Policy
        );
        assert!(s.inspect("f1")?.seats[0].active.is_some());
        let _ = vb;
        s.revoke("f1", "verifier")?;

        let mut dreq = assign("f1", "verifier", "w3", "dual");
        dreq.distinct = true;
        let dv = s.bind(dreq)?;
        assert_eq!(dv.snapshot.vendor, Vendor::Codex);
        assert!(s.ledger().formations.get("f1").expect("f1").distinct);
        s.revoke("f1", "verifier")?;
        assert_eq!(
            s.bind(assign("f1", "verifier", "w4", "mono"))
                .expect_err("persisted distinct")
                .class,
            Class::Policy
        );
        let dv2 = s.bind(assign("f1", "verifier", "w5", "dual"))?;
        assert_eq!(dv2.snapshot.vendor, Vendor::Codex);
        let mut bc = assign("f1", "beta", "w6", "dual");
        bc.pin = Some((Vendor::Codex, "m2".to_owned()));
        assert_eq!(
            s.bind(bc).expect_err("beta matches verifier").class,
            Class::Policy
        );

        s.create(
            "f2",
            "reuse",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let mut ap = assign("f2", "author", "wa", "dual");
        ap.pin = Some((Vendor::Codex, "m2".to_owned()));
        let ba = s.bind(ap)?;
        let ob = s.assign(task("f2", "author", Duty::Implement, None))?;
        s.submit(sub(ob.id, ba.id, "art"))?;
        let mut vp = assign("f2", "verifier", "wv", "dual");
        vp.pin = Some((Vendor::Codex, "m2".to_owned()));
        let bv = s.bind(vp)?;
        let vo = s.assign(task("f2", "verifier", Duty::Verify, Some(ob.id)))?;
        s.setdistinct("f2", true)?;
        assert_eq!(
            s.judge(Review {
                obligation: vo.id,
                binding: Some(bv.id),
                approved: true,
                detail: "ok".to_owned(),
                repair: None
            })
            .expect_err("same judge")
            .class,
            Class::Policy
        );
        let ob2 = s.assign(task("f2", "author", Duty::Implement, None))?;
        s.submit(sub(ob2.id, ba.id, "art2"))?;
        assert_eq!(
            s.assign(task("f2", "verifier", Duty::Verify, Some(ob2.id)))
                .expect_err("reused assign")
                .class,
            Class::Policy
        );
        let _ = ab;
        Ok(())
    })
    .expect("strictregressions");
}
