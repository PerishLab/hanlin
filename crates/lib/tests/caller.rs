use hanlin::adaptor::caller::{attempt, deliver, fallbacks, resolvewith};
use hanlin::error::Class;
use hanlin::model::{Caller, Vendor};
use hanlin::store::Store;
use std::collections::BTreeMap;
use tempfile::tempdir;

fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: BTreeMap<String, String> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    move |key| map.get(key).cloned()
}

#[test]
fn resolveguard() {
    assert_eq!(resolvewith("none", lookup(&[])).expect("none"), None);
    let explicit = resolvewith("agy:conv-99", lookup(&[]))
        .expect("explicit")
        .expect("caller");
    assert_eq!(explicit.vendor, Vendor::Agy);
    assert_eq!(explicit.target, "conv-99");
    assert_eq!(explicit.cursor, 0);
    assert_eq!(explicit.digest, None);

    let guarded = resolvewith(
        "auto",
        lookup(&[
            ("ANTIGRAVITY_CONVERSATION_ID", "real-conv"),
            ("HANLIN_MOCK_AGY", "/tmp/agy.py"),
        ]),
    )
    .expect("guarded");
    assert_eq!(guarded, None);

    let mockcaller = resolvewith(
        "auto",
        lookup(&[
            ("ANTIGRAVITY_CONVERSATION_ID", "test-conv"),
            ("HANLIN_MOCK_AGY", "/tmp/agy.py"),
            ("HANLIN_MOCK_CALLER", "/tmp/caller.py"),
        ]),
    )
    .expect("mockcaller")
    .expect("caller");
    assert_eq!(mockcaller.target, "test-conv");

    let clean = resolvewith(
        "auto",
        lookup(&[("ANTIGRAVITY_CONVERSATION_ID", "live-conv")]),
    )
    .expect("clean")
    .expect("caller");
    assert_eq!(clean.target, "live-conv");

    let envoverride = resolvewith(
        "auto",
        lookup(&[
            ("HANLIN_CALLER", "agy:from-env"),
            ("ANTIGRAVITY_CONVERSATION_ID", "ignored"),
        ]),
    )
    .expect("envoverride")
    .expect("caller");
    assert_eq!(envoverride.target, "from-env");

    let envnone = resolvewith(
        "auto",
        lookup(&[
            ("HANLIN_CALLER", "none"),
            ("ANTIGRAVITY_CONVERSATION_ID", "ignored"),
        ]),
    )
    .expect("envnone");
    assert_eq!(envnone, None);
}

#[test]
fn attachpreserve() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.create(
            "f1",
            "caller binding",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        let first = Caller {
            vendor: Vendor::Agy,
            target: "conv-1".to_owned(),
            cursor: 0,
            digest: None,
            error: None,
        };
        s.attach("f1", Some(first.clone()), false)?;
        s.advance("f1", &first, 4)?;
        s.stamped("f1", &first, "d1")?;

        let same = Caller {
            vendor: Vendor::Agy,
            target: "conv-1".to_owned(),
            cursor: 0,
            digest: None,
            error: None,
        };
        let kept = s.attach("f1", Some(same), true)?.caller.expect("caller");
        assert_eq!(kept.cursor, 4);
        assert_eq!(kept.digest.as_deref(), Some("d1"));

        let other = Caller {
            vendor: Vendor::Agy,
            target: "conv-2".to_owned(),
            cursor: 0,
            digest: None,
            error: None,
        };
        let implicit = s
            .attach("f1", Some(other.clone()), false)?
            .caller
            .expect("c");
        assert_eq!(implicit.target, "conv-1");

        let replaced = s.attach("f1", Some(other), true)?.caller.expect("c");
        assert_eq!(replaced.target, "conv-2");
        assert_eq!(replaced.cursor, 0);
        assert_eq!(replaced.digest, None);

        s.advance("f1", &first, 9)?;
        s.stamped("f1", &first, "stale-digest")?;
        let guarded = s.inspect("f1")?.caller.expect("caller");
        assert_eq!(guarded.cursor, 0);
        assert_eq!(guarded.digest, None);

        let preserved = s.attach("f1", None, false)?.caller.expect("preserved");
        assert_eq!(preserved.target, "conv-2");
        let cleared = s.attach("f1", None, true)?.caller;
        assert_eq!(cleared, None);
        Ok(())
    })
    .expect("attach");
}

#[test]
fn unsupportedvendor() {
    let caller = Caller {
        vendor: Vendor::Codex,
        target: "thread-1".to_owned(),
        cursor: 0,
        digest: None,
        error: None,
    };
    let err = deliver(&caller, "title", "body").expect_err("policy fault");
    assert_eq!(err.class, Class::Policy);
}

#[test]
fn callererrorguard() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.create(
            "f1",
            "caller error",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        let c1 = Caller {
            vendor: Vendor::Agy,
            target: "c-1".to_owned(),
            cursor: 0,
            digest: None,
            error: None,
        };
        let c2 = Caller {
            vendor: Vendor::Agy,
            target: "c-2".to_owned(),
            cursor: 0,
            digest: None,
            error: None,
        };
        s.attach("f1", Some(c1.clone()), true)?;
        s.callererr("f1", &c1, "boom-1")?;
        assert_eq!(
            s.inspect("f1")?.caller.expect("c").error.as_deref(),
            Some("boom-1")
        );
        s.attach("f1", Some(c2.clone()), true)?;
        s.callererr("f1", &c1, "stale-boom")?;
        assert_eq!(s.inspect("f1")?.caller.expect("c").error, None);
        s.callererr("f1", &c2, "boom-2")?;
        assert_eq!(
            s.inspect("f1")?.caller.expect("c").error.as_deref(),
            Some("boom-2")
        );
        s.advance("f1", &c2, 1)?;
        assert_eq!(s.inspect("f1")?.caller.expect("c").error, None);
        s.callererr("f1", &c2, "boom-3")?;
        s.stamped("f1", &c2, "dig-1")?;
        assert_eq!(s.inspect("f1")?.caller.expect("c").error, None);
        Ok(())
    })
    .expect("callererr");
}

#[test]
fn stale() {
    let list = fallbacks(lookup(&[
        ("ANTIGRAVITY_AGENTAPI_EXE", "/missing/stale/agy"),
        ("HOME", "/home/perish"),
    ]));
    assert_eq!(list.len(), 4);
    assert_eq!(list[0].1, "/missing/stale/agy");
    assert!(list[0].2);
    assert_eq!(list[1].1, "agentapi");
    assert!(!list[1].2);
    assert_eq!(list[2].1, "agy");
    assert!(list[2].2);
    assert!(list[3].1.contains(".local"));
    assert!(list[3].2);

    let cargo = env!("CARGO").to_owned();
    let ok = [
        (
            "agy agentapi",
            "/missing/stale/agy".to_owned(),
            &["agentapi"][..],
        ),
        (
            "agentapi",
            "/missing/stale/agentapi".to_owned(),
            &["send"][..],
        ),
        ("cargo", cargo.clone(), &["--version"][..]),
    ];
    attempt(&ok).expect("fallback after NotFound");

    let bad = [
        (
            "agy agentapi",
            "/missing/stale/agy".to_owned(),
            &["agentapi"][..],
        ),
        ("cargo", cargo.clone(), &["--definitely-invalid-flag"][..]),
        ("cargo", cargo, &["--version"][..]),
    ];
    let err = attempt(&bad).expect_err("real exit error preserved");
    assert_eq!(err.class, Class::State);
    assert!(err.detail.contains("cargo"));

    let none = [(
        "agy agentapi",
        "/missing/stale/agy".to_owned(),
        &["agentapi"][..],
    )];
    let missing = attempt(&none).expect_err("all missing");
    assert!(missing.detail.contains("executable not found"));
}
