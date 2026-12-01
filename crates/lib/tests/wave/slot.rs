use hanlin::board::{Submit, Task};
use hanlin::daemon::{lift, promote};
use hanlin::engine::{Assign, reservedseat, verifierseat, verifierslot};
use hanlin::model::{Candidate, Duty, Policy, State, Tier, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use tempfile::tempdir;

fn cand(vendor: Vendor, model: &str) -> Candidate {
    Candidate {
        vendor,
        model: model.to_owned(),
        effort: None,
        healthy: true,
    }
}

fn spec() -> Spec {
    Spec {
        name: "core".to_owned(),
        summary: "coding".to_owned(),
        tier: Some(Tier::Standard),
        supply: vec![cand(Vendor::Agy, "m1"), cand(Vendor::Codex, "m2")],
        charter: None,
        policy: Some(Policy::Autonomous),
    }
}

fn assign(form: &str, seat: &str, worker: &str) -> Assign {
    Assign {
        formation: form.to_owned(),
        seat: seat.to_owned(),
        worker: worker.to_owned(),
        role: None,
        template: "core".to_owned(),
        tier: None,
        pin: None,
        entry: "resident".to_owned(),
        confirmed: None,
        session: None,
        cwd: None,
        distinct: true,
    }
}

fn task(form: &str, seat: &str) -> Task {
    Task {
        formation: form.to_owned(),
        seat: seat.to_owned(),
        duty: Duty::Implement,
        summary: "work".to_owned(),
        post: None,
        artifact: None,
        against: None,
    }
}

#[test]
fn naming() {
    assert_eq!(verifierseat("author"), "verifier");
    assert_eq!(verifierseat("alpha"), "verifier-alpha");
    assert!(reservedseat("verifier") && reservedseat("verifier-alpha"));
    assert!(!reservedseat("author") && !reservedseat("alpha"));
}

#[test]
fn slotmap() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.create(
            "f1",
            "g",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("alpha".to_owned(), "author".to_owned()),
                ("legacy".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
                ("verifier-alpha".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let form = s.ledger().formations.get("f1").expect("form");
        assert_eq!(verifierslot(form, "author"), Some("verifier"));
        assert_eq!(verifierslot(form, "alpha"), Some("verifier-alpha"));
        assert_eq!(verifierslot(form, "legacy"), Some("verifier"));
        assert_eq!(verifierslot(form, "verifier"), None);
        assert_eq!(verifierslot(form, "verifier-alpha"), None);
        Ok(())
    })
    .expect("slotmap");
}

#[test]
fn promoteone() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(spec())?;
        s.create(
            "f1",
            "g",
            vec![
                ("alpha".to_owned(), "author".to_owned()),
                ("beta".to_owned(), "author".to_owned()),
                ("verifier-alpha".to_owned(), "verifier".to_owned()),
                ("verifier-beta".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let ba = s.bind(assign("f1", "alpha", "wa"))?;
        s.bind(assign("f1", "beta", "wb"))?;
        let oa = s.assign(task("f1", "alpha"))?;
        s.assign(task("f1", "beta"))?;
        s.submit(Submit {
            obligation: oa.id,
            binding: ba.id,
            artifact: "art:a".to_owned(),
            post: None,
        })?;
        promote(s, "f1")?;
        let view = s.inspect("f1")?;
        let waiting = &view.waiting;
        assert!(
            waiting
                .iter()
                .any(|o| o.seat == "verifier-alpha" && o.duty == Duty::Verify)
        );
        assert!(
            waiting
                .iter()
                .any(|o| o.seat == "beta" && o.state == State::Pending)
        );
        assert!(!waiting.iter().any(|o| o.seat == "verifier-beta"));
        Ok(())
    })
    .expect("promoteone");
}

#[test]
fn distinctpair() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(spec())?;
        s.create(
            "f1",
            "g",
            vec![
                ("alpha".to_owned(), "author".to_owned()),
                ("beta".to_owned(), "author".to_owned()),
                ("verifier-alpha".to_owned(), "verifier".to_owned()),
                ("verifier-beta".to_owned(), "verifier".to_owned()),
            ],
        )?;
        s.setdistinct("f1", true)?;
        let mut a = assign("f1", "alpha", "wa");
        a.pin = Some((Vendor::Agy, "m1".to_owned(), None));
        s.bind(a)?;
        let mut b = assign("f1", "beta", "wb");
        b.pin = Some((Vendor::Codex, "m2".to_owned(), None));
        s.bind(b)?;
        let va = s.bind(assign("f1", "verifier-alpha", "va"))?;
        let vb = s.bind(assign("f1", "verifier-beta", "vb"))?;
        assert_eq!(va.snapshot.vendor, Vendor::Codex);
        assert_eq!(vb.snapshot.vendor, Vendor::Agy);
        Ok(())
    })
    .expect("distinctpair");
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

fn pinned(seat: &str, worker: &str, pin: (Vendor, &str, Tier)) -> Assign {
    let mut req = assign("f1", seat, worker);
    req.template = if pin.2 == Tier::Light {
        "new".to_owned()
    } else {
        "old".to_owned()
    };
    req.tier = Some(pin.2);
    req.pin = Some((pin.0, pin.1.to_owned(), None));
    req
}

#[test]
fn tiermigrate() {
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
        let ba = s.bind(pinned("one", "wa", (Vendor::Agy, "m1", Tier::Standard)))?;
        let mut vreq = assign("f1", "verifier-one", "wv");
        vreq.template = "old".to_owned();
        vreq.tier = Some(Tier::Standard);
        let bv = s.bind(vreq)?;
        assert_eq!(bv.snapshot.vendor, Vendor::Codex);
        s.release("f1", "one", ba.id)?;
        let mut next = assign("f1", "one", "wa2");
        next.template = "new".to_owned();
        next.tier = Some(Tier::Light);
        next.pin = Some((Vendor::Agy, "m1".to_owned(), None));
        let light = s.bind(next)?;
        assert_eq!(light.snapshot.tier, Tier::Light);
        assert_eq!(light.snapshot.template, "new");
        Ok(())
    })
    .expect("tiermigrate");
}

#[test]
fn promotefail() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(spec())?;
        s.create(
            "f1",
            "g",
            vec![
                ("alpha".to_owned(), "author".to_owned()),
                ("zeta".to_owned(), "author".to_owned()),
                ("verifier-alpha".to_owned(), "verifier".to_owned()),
                ("verifier-zeta".to_owned(), "verifier".to_owned()),
            ],
        )?;
        s.setdistinct("f1", true)?;
        let ba = s.bind(assign("f1", "alpha", "wa"))?;
        s.bind(assign("f1", "verifier-alpha", "va"))?;
        let bz = s.bind(assign("f1", "zeta", "wz"))?;
        s.bind(assign("f1", "verifier-zeta", "wz"))?;
        let oa = s.assign(task("f1", "alpha"))?;
        let oz = s.assign(task("f1", "zeta"))?;
        s.submit(Submit {
            obligation: oa.id,
            binding: ba.id,
            artifact: "art:a".to_owned(),
            post: None,
        })?;
        s.submit(Submit {
            obligation: oz.id,
            binding: bz.id,
            artifact: "art:z".to_owned(),
            post: None,
        })?;
        let err = lift(s, "f1").expect_err("blocked");
        assert_eq!(err.0, "verifier-zeta");
        assert!(err.1.detail.contains("verifier matches artifact author"));
        let waiting = s.inspect("f1")?.waiting;
        assert!(
            waiting
                .iter()
                .any(|o| o.seat == "verifier-alpha" && o.duty == Duty::Verify)
        );
        assert!(!waiting.iter().any(|o| o.seat == "verifier-zeta"));
        Ok(())
    })
    .expect("promotefail");
}
