mod config;
mod distinct;
mod execution;
mod guards;
mod meter;
mod santi;
mod server;

use hanlin::board::{Draft, Review, Submit, Task};
use hanlin::engine::Request;
use hanlin::error::Class;
use hanlin::model::{Candidate, Duty, Policy, State, Tier, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use std::fs;
use tempfile::tempdir;

fn cand(vendor: Vendor, model: &str, healthy: bool) -> Candidate {
    Candidate {
        vendor,
        model: model.to_owned(),
        effort: None,
        healthy,
    }
}

fn spec(name: &str, summary: &str, supply: Vec<Candidate>, policy: Policy) -> Spec {
    Spec {
        name: name.to_owned(),
        summary: summary.to_owned(),
        tier: Some(Tier::Standard),
        supply,
        charter: None,
        policy: Some(policy),
    }
}

fn assign(form: &str, seat: &str, worker: &str, tpl: &str) -> Request {
    Request {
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

fn form2(store: &mut Store, id: &str, goal: &str) {
    store
        .create(
            id,
            goal,
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )
        .expect("form");
}

#[test]
fn defaults() {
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
fn settlement() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(spec(
            "solo",
            "s",
            vec![cand(Vendor::Agy, "m1", true)],
            Policy::Autonomous,
        ))?;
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

fn pools(store: &mut Store, dualpolicy: Policy) {
    store
        .define(spec(
            "mono",
            "one",
            vec![cand(Vendor::Agy, "m1", true)],
            Policy::Autonomous,
        ))
        .expect("mono");
    store
        .define(spec(
            "dual",
            "two",
            vec![
                cand(Vendor::Agy, "m1", true),
                cand(Vendor::Codex, "m2", true),
            ],
            dualpolicy,
        ))
        .expect("dual");
}

#[test]
fn distinctsupply() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        pools(s, Policy::Inherit);
        form2(s, "f1", "d");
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
fn strict() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        pools(s, Policy::Autonomous);
        s.create(
            "f1",
            "strict",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("beta".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let mut invalid = assign("f1", "verifier", "w0", "mono");
        invalid.pin = Some((Vendor::Codex, "m2".to_owned(), None));
        invalid.distinct = true;
        assert_eq!(
            s.bind(invalid).expect_err("out of tpl pin").class,
            Class::Policy
        );

        let ab = s.bind(assign("f1", "author", "w1", "mono"))?;
        s.bind(assign("f1", "verifier", "w2", "mono"))?;
        let mut idem = assign("f1", "verifier", "w2", "mono");
        idem.distinct = true;
        assert_eq!(
            s.bind(idem).expect_err("idem same vendor").class,
            Class::Policy
        );
        assert!(s.inspect("f1")?.seats[0].active.is_some());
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
        bc.pin = Some((Vendor::Codex, "m2".to_owned(), None));
        assert_eq!(
            s.bind(bc).expect_err("beta matches verifier").class,
            Class::Policy
        );

        form2(s, "f2", "reuse");
        let mut ap = assign("f2", "author", "wa", "dual");
        ap.pin = Some((Vendor::Codex, "m2".to_owned(), None));
        let ba = s.bind(ap)?;
        let ob = s.assign(task("f2", "author", Duty::Implement, None))?;
        s.submit(sub(ob.id, ba.id, "art"))?;
        let mut vp = assign("f2", "verifier", "wv", "dual");
        vp.pin = Some((Vendor::Codex, "m2".to_owned(), None));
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
