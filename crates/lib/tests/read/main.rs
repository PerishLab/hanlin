mod boundary;
mod mount;

use hanlin::board::{Draft, Task, sequence};
use hanlin::daemon::fresh;
use hanlin::daemon::prompt::{Envelope, brief, nudge, primer};
use hanlin::engine::Request;
use hanlin::error::Class;
use hanlin::model::{Candidate, Duty, Policy, Post, Tier, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use std::collections::BTreeSet;
use std::path::Path;
use tempfile::tempdir;

fn candidate(vendor: Vendor, model: &str) -> Candidate {
    Candidate {
        vendor,
        model: model.to_owned(),
        effort: None,
        healthy: true,
    }
}

fn assign(form: &str, worker: &str) -> Request {
    Request {
        formation: form.to_owned(),
        seat: "author".to_owned(),
        worker: worker.to_owned(),
        role: None,
        template: "core".to_owned(),
        tier: None,
        pin: None,
        entry: "agy-acp".to_owned(),
        confirmed: None,
        session: None,
        cwd: None,
        distinct: false,
    }
}

#[test]
fn parse() {
    assert_eq!(sequence("2").expect("bare"), 2);
    assert_eq!(sequence("#2").expect("hash"), 2);
    assert_eq!(sequence(" #14 ").expect("trimmed"), 14);
    for bad in ["", " ", "#", "0", "#0", "-1", "+2", "##2", "2a", "abc"] {
        assert_eq!(sequence(bad).expect_err(bad).class, Class::Input);
    }
}

#[test]
fn legacy() {
    let dir = tempdir().expect("tempdir");
    let contents = r#"{
        "version": 1,
        "revision": 4,
        "counter": 11,
        "templates": {},
        "formations": {
            "f1": {
                "id": "f1",
                "goal": "legacy",
                "status": "open",
                "sequence": 2,
                "seats": {}
            }
        },
        "posts": [{
            "id": 11,
            "formation": "f1",
            "sequence": 2,
            "author": "author",
            "binding": null,
            "key": "k2",
            "body": "old ledger",
            "mentions": []
        }],
        "cursors": {},
        "obligations": {},
        "observations": []
    }"#;
    std::fs::write(dir.path().join("ledger.json"), contents).expect("write");
    let post = Store::query(dir.path(), |s| s.lookup("f1", "#2")).expect("lookup");
    assert_eq!(post.id, 11);
    assert_eq!(post.sequence, 2);
    assert_eq!(post.reference, "#2");
    assert_eq!(post.body, "old ledger");
    let inbox = Store::mutate(dir.path(), |s| s.inbox("f1", "reader", false)).expect("inbox");
    assert_eq!(inbox.revision, 4);
    assert_eq!(inbox.posts[0].reference, "#2");
}

#[test]
fn lookup() {
    let dir = tempdir().expect("tempdir");
    let home = dir.path();
    let (id1, id2) = Store::mutate(home, |s| {
        s.define(Spec {
            name: "core".to_owned(),
            summary: "coding".to_owned(),
            tier: Some(Tier::Standard),
            supply: vec![candidate(Vendor::Agy, "gemini-4-hydrogen-high")],
            charter: None,
            policy: Some(Policy::Autonomous),
        })?;
        s.create(
            "f1",
            "primary",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        s.create(
            "f2",
            "secondary",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        let b1 = s.bind(assign("f1", "w1"))?;
        let b2 = s.bind(assign("f2", "w2"))?;
        for idx in 0..8 {
            s.allocate();
            let _ = idx;
        }
        let a1 = s.publish(Draft {
            formation: "f1".to_owned(),
            author: "author".to_owned(),
            binding: Some(b1.id),
            key: "k1".to_owned(),
            body: "first in f1".to_owned(),
            mentions: vec!["verifier".to_owned()],
            reply: false,
        })?;
        let a2 = s.publish(Draft {
            formation: "f1".to_owned(),
            author: "author".to_owned(),
            binding: Some(b1.id),
            key: "k2".to_owned(),
            body: "second in f1".to_owned(),
            mentions: vec!["verifier".to_owned()],
            reply: false,
        })?;
        s.publish(Draft {
            formation: "f2".to_owned(),
            author: "coordinator".to_owned(),
            binding: None,
            key: "o1".to_owned(),
            body: "first in f2".to_owned(),
            mentions: Vec::new(),
            reply: false,
        })?;
        s.publish(Draft {
            formation: "f2".to_owned(),
            author: "author".to_owned(),
            binding: Some(b2.id),
            key: "o2".to_owned(),
            body: "second in f2".to_owned(),
            mentions: Vec::new(),
            reply: false,
        })?;
        assert_eq!(a2.id, 12);
        assert_eq!(a2.sequence, 2);
        assert_eq!(a2.reference, "#2");
        let peek = s.inbox("f1", "verifier", false)?;
        assert_eq!(peek.posts[1].id, 12);
        assert_eq!(peek.posts[1].sequence, 2);
        assert_eq!(peek.posts[1].reference, "#2");
        let acked = s.inbox("f1", "verifier", true)?;
        assert_eq!(acked.cursor, 2);
        assert!(s.inbox("f1", "verifier", false)?.posts.is_empty());
        Ok((a1.id, a2.id))
    })
    .expect("setup");

    let rev = Store::query(home, |s| Ok(s.ledger().revision)).expect("rev");
    let cursors = Store::query(home, |s| Ok(s.ledger().cursors.clone())).expect("cursors");

    let r1 = Store::query(home, |s| s.lookup("f1", "#1")).expect("r1");
    let r2hash = Store::query(home, |s| s.lookup("f1", "#2")).expect("r2hash");
    let r2bare = Store::query(home, |s| s.lookup("f1", "2")).expect("r2bare");
    assert_eq!((r1.id, r1.body.as_str()), (id1, "first in f1"));
    assert_eq!((r2hash.id, r2hash.reference.as_str()), (id2, "#2"));
    assert_eq!(r2hash, r2bare);
    assert_eq!(r2hash.author, "author");
    assert_eq!(r2hash.body, "second in f1");

    let f2 = Store::query(home, |s| s.lookup("f2", "#2")).expect("f2");
    assert_eq!(f2.formation, "f2");
    assert_eq!(f2.body, "second in f2");

    let after = Store::query(home, |s| {
        Ok((s.ledger().revision, s.ledger().cursors.clone()))
    })
    .expect("after");
    assert_eq!(after.0, rev);
    assert_eq!(after.1, cursors);

    let missseq = Store::query(home, |s| s.lookup("f1", "#99")).expect_err("miss seq");
    assert_eq!(missseq.class, Class::Missing);
    assert!(missseq.detail.contains("unknown post #99 in formation f1"));

    let missing = Store::query(home, |s| s.lookup("ghost", "1")).expect_err("miss form");
    assert_eq!(missing.class, Class::Missing);
    assert!(missing.detail.contains("unknown formation: ghost"));
}

#[test]
fn prompts() {
    let dir = tempdir().expect("tempdir");
    let exe = Path::new("/tmp/hanlin");
    let p = primer((exe, dir.path()), "f1", "author", None);
    assert!(p.contains("read --formation f1 --sequence <seq>"));

    let ob = Store::mutate(dir.path(), |s| {
        s.create(
            "f1",
            "prompt check",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        s.assign(Task {
            formation: "f1".to_owned(),
            seat: "author".to_owned(),
            duty: Duty::Decide,
            summary: "answer #2".to_owned(),
            post: Some(2),
            artifact: None,
            against: None,
        })
    })
    .expect("ob");
    let ctx = Envelope {
        exe,
        home: dir.path(),
        formation: "f1",
        seat: "author",
        binding: 5,
    };
    let b = brief(&ctx, &ob, None);
    assert!(b.contains("Triggering post: #2"));
    assert!(b.contains("read --formation f1 --sequence <seq>"));

    let post = Post {
        id: 11,
        formation: "f1".to_owned(),
        sequence: 2,
        reference: "#2".to_owned(),
        author: "coordinator".to_owned(),
        binding: None,
        key: "k2".to_owned(),
        body: "check diff".to_owned(),
        mentions: vec!["author".to_owned()],
        reply: true,
        review: None,
    };
    let n = nudge(&ctx, &post, Some(ob.id));
    assert!(n.contains("#2"));
    assert!(!n.contains("#11"));
    assert!(!n.contains("reply-11"));
    assert!(n.contains("records the board reply"));
    assert!(n.contains(&format!(
        "obligation submit --obligation {} --binding 5 --artifact \"<concise-answer>\"",
        ob.id
    )));
}

#[test]
fn reflexive() {
    let steered = BTreeSet::new();
    let passive = Post {
        id: 1,
        formation: "f1".to_owned(),
        sequence: 1,
        reference: "#1".to_owned(),
        author: "author".to_owned(),
        binding: Some(1),
        key: "p1".to_owned(),
        body: "note".to_owned(),
        mentions: vec!["author".to_owned(), "beta".to_owned()],
        reply: false,
        review: None,
    };
    assert!(!fresh(&passive, "author", 0, &steered));
    assert!(fresh(&passive, "beta", 0, &steered));

    let explicit = Post {
        reply: true,
        key: "p2".to_owned(),
        sequence: 2,
        reference: "#2".to_owned(),
        ..passive
    };
    assert!(fresh(&explicit, "author", 5, &steered));
    assert!(!fresh(&explicit, "author", 0, &BTreeSet::from([2])));
}
