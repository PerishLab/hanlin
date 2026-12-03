use hanlin::board::{Submit, Task};
use hanlin::engine::{Assign, Link, Profile};
use hanlin::error::Class;
use hanlin::model::{Candidate, Duty, Policy, Tier, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn cand(vendor: Vendor, model: &str, effort: Option<&str>) -> Candidate {
    Candidate {
        vendor,
        model: model.to_owned(),
        effort: effort.map(str::to_owned),
        healthy: true,
    }
}

fn spec(name: &str, tier: Tier, supply: Vec<Candidate>, policy: Option<Policy>) -> Spec {
    Spec {
        name: name.to_owned(),
        summary: String::new(),
        tier: Some(tier),
        supply,
        charter: None,
        policy,
    }
}

fn assign(form: &str, seat: &str, worker: &str, tier: Option<Tier>) -> Assign {
    Assign {
        formation: form.to_owned(),
        seat: seat.to_owned(),
        worker: worker.to_owned(),
        role: None,
        template: "systems".to_owned(),
        tier,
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

#[test]
fn multitierpool() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        let mut first = spec(
            "systems",
            Tier::Standard,
            vec![
                cand(Vendor::Agy, "gemini-4-argon", Some("medium")),
                cand(Vendor::Codex, "gpt-6.2-sol", Some("medium")),
            ],
            Some(Policy::Inherit),
        );
        first.summary = "systems engineering".to_owned();
        s.define(first)?;
        s.define(spec(
            "systems",
            Tier::Light,
            vec![cand(Vendor::Grok, "grok-fast", Some("low"))],
            None,
        ))?;
        let tpl = s.define(spec(
            "systems",
            Tier::Heavy,
            vec![
                cand(Vendor::Grok, "grok-5", Some("high")),
                cand(Vendor::Codex, "gpt-6.2-sol", Some("xhigh")),
                cand(Vendor::Agy, "gemini-4-hydrogen", Some("high")),
            ],
            None,
        ))?;
        assert_eq!(tpl.policy, Policy::Inherit);
        assert_eq!(tpl.summary, "systems engineering");
        assert_eq!(tpl.pool(Tier::Light).len(), 1);
        assert_eq!(tpl.pool(Tier::Standard).len(), 2);
        assert_eq!(tpl.pool(Tier::Heavy).len(), 3);
        assert_eq!(tpl.supply.len(), 2);

        s.create(
            "f1",
            "ship systems",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let mut ba = assign("f1", "author", "wa", Some(Tier::Heavy));
        ba.distinct = true;
        let bound = s.bind(ba)?;
        assert_eq!(bound.snapshot.vendor, Vendor::Grok);
        assert_eq!(bound.snapshot.entry, "grok-acp");
        assert_eq!(bound.snapshot.tier, Tier::Heavy);
        assert_eq!(bound.snapshot.effort.as_deref(), Some("high"));

        let bv = s.bind(assign("f1", "verifier", "wv", Some(Tier::Heavy)))?;
        assert_eq!(bv.snapshot.vendor, Vendor::Codex);
        assert_eq!(bv.snapshot.entry, "codex-app");
        assert_eq!(bv.snapshot.effort.as_deref(), Some("xhigh"));

        let conf = s
            .bind(assign("f1", "author", "wa", Some(Tier::Light)))
            .expect_err("tier conflict");
        assert_eq!(conf.class, Class::Conflict);
        let cconf = s
            .configure(Profile {
                formation: "f1",
                seat: "author",
                template: "systems",
                tier: Some(Tier::Light),
                cwd: Path::new("."),
            })
            .expect_err("configure conflict");
        assert_eq!(cconf.class, Class::Conflict);
        Ok(())
    })
    .expect("multitierpool");
}

#[test]
fn unconfiguredandhealth() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(spec(
            "systems",
            Tier::Standard,
            vec![cand(Vendor::Agy, "m1", None)],
            Some(Policy::Autonomous),
        ))?;
        s.create(
            "f1",
            "g",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let miss = s
            .bind(assign("f1", "author", "w1", Some(Tier::Heavy)))
            .expect_err("missing tier");
        assert_eq!(miss.class, Class::Policy);
        assert!(miss.detail.contains("tier heavy not configured"));

        s.define(spec(
            "systems",
            Tier::Heavy,
            vec![
                cand(Vendor::Grok, "grok-5", Some("high")),
                cand(Vendor::Codex, "gpt-6.2-sol", Some("xhigh")),
            ],
            None,
        ))?;
        let mut ra = assign("f1", "author", "wa", Some(Tier::Heavy));
        ra.distinct = true;
        let ba = s.bind(ra)?;
        let bv = s.bind(assign("f1", "verifier", "wv", Some(Tier::Heavy)))?;
        let ob = s.assign(task("f1", "author", Duty::Implement, None))?;
        s.submit(Submit {
            obligation: ob.id,
            binding: ba.id,
            artifact: "art:1".to_owned(),
            post: None,
        })?;
        let vo = s.assign(task("f1", "verifier", Duty::Verify, Some(ob.id)))?;

        let updated = s.health("systems", Vendor::Codex, false)?;
        assert!(!updated.pool(Tier::Heavy)[1].healthy);
        let denied = s
            .flight("f1", "verifier", (bv.id, vo.id))
            .expect_err("unhealthy flight");
        assert_eq!(denied.class, Class::Policy);
        Ok(())
    })
    .expect("unconfiguredandhealth");
}

#[test]
fn legacyledger() {
    let dir = tempdir().expect("tempdir");
    let raw = r#"{"version":1,"revision":2,"counter":4,"templates":{"legacy":{"name":"legacy","summary":"old","supply":[{"vendor":"agy","model":"m1","healthy":true}],"cursor":0}},"formations":{"f1":{"id":"f1","goal":"g","status":"open","sequence":0,"seats":{"author":{"name":"author","role":"author","current":1,"history":[{"id":1,"worker":"w1","role":"author","session":null,"lifecycle":"active","activity":"idle","snapshot":{"template":"legacy","vendor":"agy","model":"m1","entry":"agy-acp","confirmed":null}}]}}}},"posts":[],"cursors":{},"obligations":{},"observations":[]}"#;
    fs::write(dir.path().join("ledger.json"), raw).expect("write");
    Store::mutate(dir.path(), |s| {
        let tpl = s.ledger().templates.get("legacy").expect("tpl");
        assert_eq!(tpl.pool(Tier::Standard).len(), 1);
        assert!(tpl.pool(Tier::Heavy).is_empty());
        assert_eq!(tpl.charter(Tier::Standard), None);
        assert_eq!(tpl.pool(Tier::Standard)[0].effort, None);
        let form = s.ledger().formations.get("f1").expect("f1");
        let seat = form.seats.get("author").expect("author");
        assert_eq!(seat.tier, None);
        assert_eq!(seat.review, None);
        let snap = &seat.history[0].snapshot;
        assert_eq!(snap.tier, Tier::Standard);
        assert_eq!(snap.effort, None);
        assert_eq!(snap.charter, None);
        let up = s.define(spec(
            "legacy",
            Tier::Leader,
            vec![cand(Vendor::Grok, "grok-5", Some("high"))],
            None,
        ))?;
        assert_eq!(up.pool(Tier::Standard).len(), 1);
        assert_eq!(up.pool(Tier::Leader).len(), 1);
        Ok(())
    })
    .expect("legacyledger");
    Store::query(dir.path(), |s| {
        let tpl = &s.ledger().templates["legacy"];
        assert_eq!(tpl.pool(Tier::Leader)[0].model, "grok-5");
        assert_eq!(tpl.pool(Tier::Standard)[0].model, "m1");
        assert_eq!(
            s.ledger().formations["f1"].seats["author"].history[0]
                .snapshot
                .tier,
            Tier::Standard
        );
        Ok(())
    })
    .expect("reopen ledger");
}

#[test]
fn repairguards() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(spec(
            "systems",
            Tier::Heavy,
            vec![cand(Vendor::Grok, "grok-5", Some("high"))],
            Some(Policy::Autonomous),
        ))?;
        s.create(
            "f1",
            "guards",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        let ba = s.bind(assign("f1", "author", "wa", Some(Tier::Heavy)))?;
        let ob = s.assign(task("f1", "author", Duty::Implement, None))?;

        let l1 = s.link(Link {
            formation: "f1".to_owned(),
            seat: "author".to_owned(),
            binding: ba.id,
            session: "g-1".to_owned(),
            confirmed: Some("grok-5".to_owned()),
        })?;
        assert_eq!(l1.snapshot.confirmed.as_deref(), Some("grok-5"));
        let l2 = s.link(Link {
            formation: "f1".to_owned(),
            seat: "author".to_owned(),
            binding: ba.id,
            session: "g-1".to_owned(),
            confirmed: None,
        })?;
        assert_eq!(l2.snapshot.confirmed, None);

        s.health("systems", Vendor::Grok, false)?;
        let mut clash = assign("f1", "author", "wa", Some(Tier::Light));
        clash.session = Some("g-1".to_owned());
        assert_eq!(
            s.bind(clash).expect_err("tier first").class,
            Class::Conflict
        );
        let mut same = assign("f1", "author", "wa", None);
        same.session = Some("g-1".to_owned());
        assert_eq!(s.bind(same).expect_err("unhealthy").class, Class::Policy);

        let f1 = s.flight("f1", "author", (ba.id, ob.id)).expect_err("unh");
        assert_eq!(f1.class, Class::Policy);
        assert!(
            s.inspect("f1")?.seats[0]
                .active
                .as_ref()
                .expect("b")
                .inflight
                .is_empty()
        );

        s.define(spec(
            "systems",
            Tier::Heavy,
            vec![cand(Vendor::Grok, "grok-5", Some("low"))],
            None,
        ))?;
        let f2 = s.flight("f1", "author", (ba.id, ob.id)).expect_err("eff");
        assert_eq!(f2.class, Class::Policy);
        Ok(())
    })
    .expect("repairguards");
}
