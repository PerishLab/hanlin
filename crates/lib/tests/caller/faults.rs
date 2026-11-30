use super::*;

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
            instance: None,
            held: None,
            helddigest: None,
        };
        let c2 = Caller {
            vendor: Vendor::Agy,
            target: "c-2".to_owned(),
            cursor: 0,
            digest: None,
            error: None,
            instance: None,
            held: None,
            helddigest: None,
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

        let codex = Caller {
            vendor: Vendor::Codex,
            target: "unix:///tmp/sock|thread-a".to_owned(),
            cursor: 0,
            digest: None,
            error: None,
            instance: None,
            held: None,
            helddigest: None,
        };
        s.attach("f1", Some(codex.clone()), true)?;
        s.holdpost("f1", &codex, 4, "state: unknown: dropped")?;
        let held = s.inspect("f1")?.caller.expect("held");
        assert_eq!(held.held.map(|held| held.event), Some(4));
        assert_eq!(held.cursor, 0);
        s.holddigest("f1", &codex, "settled", "awaiting receipt")?;
        s.stamped("f1", &codex, "settled")?;
        let after = s.inspect("f1")?.caller.unwrap();
        assert_eq!(after.held.map(|held| held.event), Some(4));
        assert_eq!(after.error.as_deref(), Some("state: unknown: dropped"));
        s.advance("f1", &codex, 4)?;
        let cleared = s.inspect("f1")?.caller.expect("cleared");
        assert_eq!(cleared.cursor, 4);
        assert!(cleared.held.is_none() && cleared.error.is_none());
        s.holddigest("f1", &codex, "dig-9", "state: unreachable: down")?;
        assert_eq!(
            s.inspect("f1")?
                .caller
                .expect("digest")
                .helddigest
                .as_ref()
                .map(|held| held.event.as_str()),
            Some("dig-9")
        );
        s.stamped("f1", &codex, "dig-9")?;
        let stamped = s.inspect("f1")?.caller.expect("stamped");
        assert!(stamped.helddigest.is_none() && stamped.error.is_none());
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
