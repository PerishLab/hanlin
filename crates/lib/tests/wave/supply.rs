use super::{assign as request, candidate, corespec, task};
use hanlin::board::{Submit, Task};
use hanlin::daemon::{Config, preflight, provision};
use hanlin::engine::{Assign, Profile, Supply};
use hanlin::error::{Class, Outcome};
use hanlin::model::{Candidate, Duty, Lifecycle, Seat, Tier, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use std::path::Path;
use tempfile::tempdir;

fn populate(store: &mut Store) -> Outcome<()> {
    for tier in [Tier::Standard, Tier::Light] {
        store.define(Spec {
            name: "dual".into(),
            summary: String::new(),
            tier: Some(tier),
            charter: None,
            supply: [
                (Vendor::Agy, "first", true),
                (Vendor::Codex, "second", true),
                (Vendor::Codex, "third", true),
                (Vendor::Grok, "fourth", false),
            ]
            .into_iter()
            .map(|(vendor, model, healthy)| Candidate {
                vendor,
                model: model.into(),
                effort: None,
                healthy,
            })
            .collect(),
            policy: None,
        })?;
    }
    store.create(
        "form",
        "work",
        vec![
            ("author".into(), "author".into()),
            ("verifier".into(), "verifier".into()),
        ],
    )?;
    Ok(())
}

fn profile(home: &Path) -> Profile<'_> {
    Profile {
        formation: "form",
        seat: "author",
        template: "dual",
        tier: Some(Tier::Light),
        cwd: home,
    }
}

fn assign(seat: &str) -> Assign {
    Assign {
        formation: "form".into(),
        seat: seat.into(),
        worker: seat.into(),
        role: None,
        template: "dual".into(),
        tier: Some(Tier::Light),
        pin: None,
        entry: "default".into(),
        confirmed: None,
        session: None,
        cwd: None,
        distinct: false,
    }
}

#[test]
fn rotation() {
    let dir = tempdir().expect("temp");
    Store::mutate(dir.path(), |store| {
        populate(store)?;
        let tpl = &store.ledger().templates["dual"];
        assert_eq!(tpl.cursor, 0);
        let fault = store
            .bindwith(assign("author"), Some(Vendor::Grok))
            .expect_err("unhealthy vendor");
        assert_eq!(fault.class, Class::Policy);
        assert_eq!(fault.detail, "vendor grok not healthy in template: dual");

        store.configurewith(profile(dir.path()), Supply::Vendor(Vendor::Codex))?;
        let first = store.bind(assign("author"))?;
        assert_eq!(first.snapshot.model, "second");
        assert_eq!(store.ledger().templates["dual"].cursors[&Tier::Light], 2);
        store.release("form", "author", first.id)?;
        let second = store.bind(assign("author"))?;
        assert_eq!(second.snapshot.model, "third");
        assert_eq!(store.ledger().templates["dual"].cursors[&Tier::Light], 3);
        assert_eq!(store.ledger().templates["dual"].cursor, 0);
        store.release("form", "author", second.id)?;

        let pin = (Vendor::Codex, "second".into(), None);
        store.configurewith(profile(dir.path()), Supply::Pin(&pin))?;
        let third = store.bind(assign("author"))?;
        assert_eq!(third.snapshot.model, "second");
        assert_eq!(store.ledger().templates["dual"].cursors[&Tier::Light], 3);
        assert_eq!(store.ledger().templates["dual"].cursor, 0);
        let slot = &store.ledger().formations["form"].seats["author"];
        assert_eq!(slot.pin.as_ref(), Some(&pin));
        assert_eq!(slot.vendor, None);
        Ok(())
    })
    .expect("rotate");
}

#[test]
fn drift() {
    let dir = tempdir().expect("temp");
    let home = dir.path();
    let past = Store::mutate(home, |store| {
        populate(store)?;
        let pin = (Vendor::Codex, "third".into(), None);
        store.configurewith(profile(home), Supply::Pin(&pin))?;
        let binding = store.bindwith(assign("author"), Some(Vendor::Agy))?;
        assert_eq!(binding.snapshot.vendor, Vendor::Agy);
        store.assign(Task {
            formation: "form".into(),
            seat: "author".into(),
            duty: Duty::Implement,
            summary: "realign".into(),
            post: None,
            artifact: None,
            against: None,
        })?;
        Ok(binding.id)
    })
    .expect("set drift");

    Store::mutate(home, |store| {
        let before = store.ledger().clone();
        preflight(store, &profile(home))?;
        assert_eq!(store.ledger(), &before);
        let fault = provision(
            store,
            &Config {
                home: home.to_owned(),
                formation: "form".into(),
                cwd: home.to_owned(),
                template: "dual".into(),
                tier: Tier::Light,
                exe: home.join("hanlin"),
                idle: 1,
            },
        )?;
        assert_eq!(fault, None);
        let slot = &store.ledger().formations["form"].seats["author"];
        assert_eq!(slot.history[0].id, past);
        assert_eq!(slot.history[0].lifecycle, Lifecycle::Released);
        let live = &slot.history[1];
        assert_eq!(slot.current, Some(live.id));
        assert_eq!(live.snapshot.vendor, Vendor::Codex);
        assert_eq!(live.snapshot.model, "third");
        assert_eq!(store.ledger().templates["dual"].cursors[&Tier::Light], 1);
        Ok(())
    })
    .expect("realign");
}

#[test]
fn contrast() {
    let dir = tempdir().expect("temp");
    Store::mutate(dir.path(), |store| {
        populate(store)?;
        store.setdistinct("form", true)?;
        store.bindwith(assign("author"), Some(Vendor::Codex))?;
        let req = assign("verifier");
        let fault = store
            .bindwith(req, Some(Vendor::Codex))
            .expect_err("blocked vendor");
        assert_eq!(fault.class, Class::Policy);
        assert!(
            fault
                .detail
                .contains("no distinct-vendor healthy candidate")
        );
        let mut req = assign("verifier");
        req.pin = Some((Vendor::Codex, "third".into(), None));
        let fault = store.bind(req).expect_err("blocked pin");
        assert_eq!(fault.class, Class::Policy);
        assert!(
            fault
                .detail
                .contains("no distinct-vendor healthy candidate")
        );
        assert_eq!(store.ledger().templates["dual"].cursors[&Tier::Light], 2);
        assert_eq!(store.bind(assign("verifier"))?.snapshot.vendor, Vendor::Agy);
        Ok(())
    })
    .expect("contrast");
}

#[test]
fn legacy() {
    let old =
        serde_json::json!({"name": "author", "role": "author", "current": null, "history": []});
    let slot: Seat = serde_json::from_value(old).expect("legacy seat");
    assert_eq!((slot.vendor, &slot.pin), (None, &None));
    let saved = serde_json::to_value(slot).expect("serialized seat");
    assert!(saved.get("vendor").is_none());
    assert!(saved.get("pin").is_none());
}

#[test]
fn reserve() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        let mut spec = corespec();
        spec.supply.push(candidate(Vendor::Codex, "codex"));
        s.define(spec)?;
        for form in ["released", "revoked"] {
            s.create(
                form,
                "review",
                vec![("author".to_owned(), "author".to_owned())],
            )?;
            s.ensure(form, "verifier", "verifier")?;
            let mut first = request(form);
            first.pin = Some((Vendor::Agy, "gemini-4-hydrogen-high".to_owned(), None));
            let binding = s.bind(first)?;
            let item = s.assign(task(form))?;
            s.submit(Submit {
                obligation: item.id,
                binding: binding.id,
                artifact: "artifact".to_owned(),
                post: None,
            })?;
            if form == "released" {
                s.release(form, "author", binding.id)?;
            } else {
                s.revoke(form, "author")?;
            }
            let mut req = request(form);
            req.distinct = true;
            let fault = s
                .bindwith(req, Some(Vendor::Codex))
                .expect_err("vendor exhausts reserve");
            assert_eq!(fault.class, Class::Policy);
            assert!(
                fault
                    .detail
                    .contains("no distinct-vendor healthy candidate")
            );

            let mut req = request(form);
            req.distinct = true;
            req.pin = Some((Vendor::Codex, "codex".to_owned(), None));
            let fault = s.bind(req).expect_err("pin exhausts reserve");
            assert_eq!(fault.class, Class::Policy);
            assert!(
                fault
                    .detail
                    .contains("no distinct-vendor healthy candidate")
            );
        }
        Ok(())
    })
    .expect("reserve");
}
