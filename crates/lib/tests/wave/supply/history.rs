use super::{Store, Supply, Vendor, assign, populate, profile, tempdir};
use hanlin::model::{Constraint, Exclusion, Method, Provenance};

#[test]
fn inheritance() {
    let dir = tempdir().expect("temp");
    Store::mutate(dir.path(), |store| {
        populate(store)?;
        let first = store.bind(assign("author"))?;
        let reused = store.enlist(assign("author"), Some(Vendor::Agy))?;
        assert_eq!(first.id, reused.id);
        store.release("form", "author", first.id)?;

        store.prefer(profile(dir.path()), Supply::Vendor(Vendor::Codex))?;
        let second = store.bind(assign("author"))?;
        store.release("form", "author", second.id)?;
        let mut request = assign("author");
        request.pin = Some((Vendor::Agy, "first".into(), None));
        store.bind(request)?;
        store.health("dual", Vendor::Codex, false)?;
        store.close("form")?;
        Ok(())
    })
    .expect("seed");
    let store = Store::read(dir.path()).expect("read");
    let report = store.supply("form").expect("report");
    assert_eq!(report.bindings.len(), 3);
    let summary = report.summary;
    assert_eq!(
        (summary.known, summary.unrestricted, summary.unknown),
        (3, 1, 0)
    );
    assert_eq!(summary.ratio, Some(1.0 / 3.0));
    let choice = |i: usize| report.bindings[i].selection.as_ref().expect("evidence");
    assert_eq!(choice(0).source, Provenance::Automatic);
    assert_eq!(choice(0).eligible, 3);
    assert_eq!(choice(0).excluded[&Exclusion::Unhealthy], 1);
    assert_eq!(choice(1).source, Provenance::Seat);
    assert_eq!(choice(1).route, Method::Rebind);
    assert_eq!(choice(1).previous, Some(report.bindings[0].binding));
    assert_eq!(
        choice(1).constraint,
        Some(Constraint::Vendor(Vendor::Codex))
    );
    assert_eq!(choice(1).eligible, 2);
    assert_eq!(choice(1).excluded[&Exclusion::Vendor], 1);
    assert_eq!(choice(2).source, Provenance::Request);
    assert_eq!(choice(2).eligible, 1);
    assert_eq!(choice(2).excluded[&Exclusion::Pin], 2);
}

#[test]
fn preference() {
    let dir = tempdir().expect("temp");
    Store::mutate(dir.path(), |store| {
        populate(store)?;
        store.enlist(assign("author"), Some(Vendor::Codex))?;
        let verifier = store.bind(assign("verifier"))?;
        let choice = verifier.selection.expect("preference");
        assert_eq!(choice.eligible, 1);
        assert_eq!(choice.excluded[&Exclusion::Preference], 2);
        store.release("form", "verifier", verifier.id)?;
        store.health("dual", Vendor::Agy, false)?;
        let next = store.bind(assign("verifier"))?;
        let choice = next.selection.expect("fallback");
        assert_eq!(choice.eligible, 2);
        assert_eq!(choice.excluded.len(), 1);
        assert_eq!(choice.excluded[&Exclusion::Unhealthy], 2);
        Ok(())
    })
    .expect("fallback");
}
