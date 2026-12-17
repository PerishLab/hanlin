use super::{Fixture, Outcome, Store, assign, continuity::review, dates, probe, spec, task};
use hanlin::daemon::promote;
use hanlin::engine::Request;
use hanlin::model::{Candidate, Continuation, Delivery, Duty, Tier, Vendor};
use hanlin::template::Spec;
use hanlin::view::Probe;
use serde_json::Value;
use std::fs;
use tempfile::tempdir;

fn replace(f: &mut Fixture<'_>) -> Outcome<u64> {
    f.0.revoke("f1", "author")?;
    f.0.define(Spec {
        name: "later".into(),
        tier: Some(Tier::Heavy),
        supply: vec![Candidate {
            vendor: Vendor::Codex,
            model: "fixture".into(),
            effort: None,
            healthy: true,
        }],
        ..spec()
    })?;
    f.0.bind(Request {
        worker: "later".into(),
        template: "later".into(),
        entry: "codex-app-server".into(),
        tier: Some(Tier::Heavy),
        ..assign("f1")
    })
    .map(|binding| binding.id)
}

fn filter(vendor: Vendor) -> Probe {
    Probe {
        vendor: Some(vendor),
        ..Probe::default()
    }
}

#[test]
fn continuation() -> Outcome<()> {
    let home = tempdir().unwrap();
    let original = Store::mutate(home.path(), |store| {
        let mut f = Fixture(store);
        f.fixture()?;
        f.0.verification("f1", true)?;
        let author = f.bind("author", "old")?;
        let judge = f.bind("verifier", "judge")?;
        let root = f.0.assign(task("f1"))?.id;
        f.submit(root, author)?;
        promote(f.0, "f1")?;
        let verify =
            f.0.ledger()
                .obligations
                .values()
                .find(|ob| ob.duty == Duty::Verify)
                .unwrap()
                .id;
        f.verdict(verify, Some(judge), true)?;
        f.record(author, root, (Delivery::Completed, "old", 30))?;
        let quality = f.0.report(filter(Vendor::Agy))?.quality;
        assert_eq!(quality.paths["automatic"].independent, 1);
        assert_eq!(quality.configurations["automatic"].clean, 1);
        f.0.verification("f1", false)?;
        let later = replace(&mut f)?;
        let next =
            f.0.continuation(
                task("f1"),
                None,
                Continuation {
                    predecessor: root,
                    reason: "correction".into(),
                },
            )?
            .id;
        f.submit(next, later)?;
        f.verdict(next, None, true)?;
        f.record(later, next, (Delivery::Completed, "later", 40))?;
        Ok(root)
    })?;
    let path = home.path().join("ledger.json");
    let before = dates(&path, &[(original, Some(10))], None);
    let store = Store::read(home.path())?;
    let earlier = store.report(filter(Vendor::Agy))?;
    assert_eq!(earlier.quality.paths["mixed"].clean, 1);
    assert_eq!(earlier.quality.configurations["mixed"].independent, 0);
    assert_eq!(earlier.stats.duties.implement, 1);
    assert_eq!(earlier.stats.duties.verify, 1);
    assert_eq!(earlier.stats.completed, 1);
    let later = store.report(filter(Vendor::Codex))?;
    assert_eq!(later.stats.duties.implement, 1);
    assert_eq!(later.stats.duties.verify, 0);
    assert_eq!(later.stats.completed, 1);
    assert_eq!(later.quality.settled, 0);
    let set = ["f1".to_owned()].into_iter().collect();
    assert_eq!(
        store.reconcile(filter(Vendor::Agy), set)?.quality,
        earlier.quality
    );
    for (tier, settled) in [(Tier::Standard, 1), (Tier::Heavy, 0)] {
        let scope = Probe {
            tier: Some(tier),
            ..probe(Some(10), Some(10))
        };
        let chain = store.chain(scope, original)?;
        assert_eq!(chain.quality.settled, settled);
        assert_eq!(chain.stats.duties.implement, 1);
        assert_eq!(chain.stats.completed, 1);
    }
    assert_eq!(fs::read(path).unwrap(), before);
    Ok(())
}

#[test]
fn repair() -> Outcome<()> {
    let home = tempdir().unwrap();
    Store::mutate(home.path(), |store| {
        let mut f = Fixture(store);
        f.fixture()?;
        let author = f.bind("author", "first")?;
        f.bind("verifier", "review")?;
        let root = f.0.assign(task("f1"))?.id;
        f.submit(root, author)?;
        review(&mut f, root, "repair", false)?;
        let repair =
            f.0.ledger()
                .obligations
                .values()
                .find(|ob| ob.duty == Duty::Repair)
                .unwrap()
                .id;
        let later = replace(&mut f)?;
        f.submit(repair, later)?;
        review(&mut f, repair, "approved", true)?;
        let old = f.0.report(filter(Vendor::Agy))?;
        let group = &old.quality.paths["manual"];
        assert_eq!((group.settled, group.clean, group.repairs), (1, 0, 1));
        assert_eq!(group.independent, 1);
        assert_eq!(old.stats.duties.repair, 0);
        let new = f.0.chain(filter(Vendor::Codex), root)?;
        assert_eq!(new.stats.duties.repair, 1);
        assert_eq!(new.quality.settled, 0);
        Ok(())
    })
}

#[test]
fn missing() -> Outcome<()> {
    let home = tempdir().unwrap();
    let (root, verify) = Store::mutate(home.path(), |store| {
        let mut f = Fixture(store);
        f.fixture()?;
        let author = f.bind("author", "first")?;
        f.bind("verifier", "review")?;
        let root = f.0.assign(task("f1"))?.id;
        f.submit(root, author)?;
        let verify = review(&mut f, root, "approved", true)?;
        replace(&mut f)?;
        Ok((root, verify))
    })?;
    let path = home.path().join("ledger.json");
    let mut book: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    book.as_object_mut().unwrap().remove("transitions");
    let items = &mut book["obligations"];
    items[root.to_string()]["author"] = Value::Null;
    items[root.to_string()]
        .as_object_mut()
        .unwrap()
        .remove("verification");
    items[verify.to_string()]
        .as_object_mut()
        .unwrap()
        .remove("judged");
    items[verify.to_string()]
        .as_object_mut()
        .unwrap()
        .remove("dispatcher");
    let before = serde_json::to_vec(&book).unwrap();
    fs::write(&path, &before).unwrap();
    let store = Store::read(home.path())?;
    let all = store.usage(None)?;
    assert_eq!(all.quality.unattributed, 1);
    assert_eq!(all.quality.paths["unknown"].independent, 0);
    assert_eq!(all.quality.configurations["unknown"].clean, 1);
    assert_eq!(all.stats.duties.verify, 1);
    for vendor in [Vendor::Agy, Vendor::Codex] {
        let scoped = store.report(filter(vendor))?;
        assert_eq!(scoped.quality.settled, 0);
        assert_eq!(scoped.stats.duties.implement, 0);
        assert_eq!(scoped.stats.duties.verify, 0);
    }
    assert_eq!(fs::read(path).unwrap(), before);
    Ok(())
}

#[test]
fn retry() -> Outcome<()> {
    let home = tempdir().unwrap();
    Store::mutate(home.path(), |store| {
        let mut f = Fixture(store);
        f.fixture()?;
        let first = f.bind("author", "first")?;
        let root = f.0.assign(task("f1"))?.id;
        f.record(first, root, (Delivery::Failed, "failed", 10))?;
        let later = replace(&mut f)?;
        f.record(later, root, (Delivery::Completed, "completed", 30))?;
        f.submit(root, later)?;
        f.verdict(root, None, true)?;
        f.0.revoke("f1", "author")?;
        f.0.bind(Request {
            worker: "third".into(),
            tier: Some(Tier::Standard),
            ..assign("f1")
        })?;
        let old = f.0.report(filter(Vendor::Agy))?;
        assert_eq!(old.stats.failed, 1);
        assert_eq!(old.stats.duties.implement, 0);
        assert_eq!(old.quality.settled, 0);
        let mut scope = filter(Vendor::Codex);
        scope.since = Some(30);
        scope.until = Some(30);
        let new = f.0.report(scope.clone())?;
        assert_eq!(new.stats.completed, 1);
        assert_eq!(new.stats.duties.implement, 1);
        assert_eq!(new.quality.paths["direct"].clean, 1);
        assert_eq!(new.quality.independent, 0);
        scope.until = Some(31);
        scope.since = Some(31);
        assert_eq!(f.0.report(scope)?.quality.settled, 0);
        Ok(())
    })
}
