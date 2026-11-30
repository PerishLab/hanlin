mod faults;
use hanlin::adaptor::caller::{attempt, bindwith, deliver, fallbacks, resolvewith};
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

    let agyfirst = bindwith(
        "auto",
        lookup(&[
            ("ANTIGRAVITY_CONVERSATION_ID", "agy-conv"),
            ("CODEX_THREAD_ID", "thread-a"),
            ("HANLIN_CODEX_ENDPOINT", "unix:///tmp/hanlin-not-used.sock"),
        ]),
    )
    .expect("agy wins");
    assert_eq!(agyfirst.caller.expect("agy").vendor, Vendor::Agy);
    assert!(agyfirst.unavailable.is_none());

    let absent = bindwith(
        "auto",
        lookup(&[
            ("CODEX_THREAD_ID", "thread-a"),
            ("CODEX_HOME", "/tmp/hanlin-no-codex-home"),
        ]),
    )
    .expect("downgrade");
    assert!(absent.caller.is_none());
    let note = absent.unavailable.expect("note");
    assert!(note.contains("thread-a") && note.contains("no addressable"));

    let blocked = bindwith(
        "auto",
        lookup(&[
            ("CODEX_THREAD_ID", "thread-a"),
            ("HANLIN_MOCK_CODEX", "/tmp/codex.py"),
            ("HOME", "/tmp/hanlin-no-home-41"),
        ]),
    )
    .expect("mock blocks auto");
    assert!(blocked.caller.is_none() && blocked.unavailable.is_none());

    let skipped = bindwith("none", lookup(&[("CODEX_THREAD_ID", "thread-a")])).expect("none");
    assert!(skipped.caller.is_none() && skipped.unavailable.is_none());

    let claude = bindwith("claude:desk", lookup(&[])).expect_err("claude");
    assert_eq!(claude.class, Class::Policy);
    let remote = bindwith("codex:wss://example|thread-a", lookup(&[])).expect_err("wss");
    assert!(remote.detail.contains("unsupported"));
    let distant = bindwith("codex:ws://10.1.1.1:9|thread-a", lookup(&[])).expect_err("remote");
    assert!(distant.detail.contains("non-loopback"));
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
            instance: None,
            held: None,
            helddigest: None,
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
            instance: None,
            held: None,
            helddigest: None,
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
            instance: None,
            held: None,
            helddigest: None,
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
        vendor: Vendor::Claude,
        target: "thread-1".to_owned(),
        cursor: 0,
        digest: None,
        error: None,
        instance: None,
        held: None,
        helddigest: None,
    };
    let err = deliver(&caller, "title", "body").expect_err("policy fault");
    assert_eq!(err.class, Class::Policy);
}
