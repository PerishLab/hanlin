use hanlin::board::{Draft, Review, Submit, Task};
use hanlin::engine::Assign;
use hanlin::error::Class;
use hanlin::model::{Activity, Candidate, Delivery, Duty, Lifecycle, Observation, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use hanlin::view::wait;
use std::thread;
use std::time::Duration;
use tempfile::tempdir;

fn candidate(vendor: Vendor, model: &str) -> Candidate {
    Candidate {
        vendor,
        model: model.to_owned(),
        healthy: true,
    }
}

#[test]
fn cursors() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(Spec {
            name: "core".to_owned(),
            summary: "coding".to_owned(),
            supply: vec![candidate(Vendor::Agy, "gemini-4-hydrogen-high")],
        })?;
        s.create(
            "f1",
            "ship feature",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let b1 = s.bind(Assign {
            formation: "f1".to_owned(),
            seat: "author".to_owned(),
            worker: "w1".to_owned(),
            role: None,
            template: "core".to_owned(),
            pin: None,
            entry: "agy-acp".to_owned(),
            confirmed: Some("gemini-4-hydrogen-high".to_owned()),
            session: Some("s1".to_owned()),
            cwd: None,
        })?;
        let p1 = s.publish(Draft {
            formation: "f1".to_owned(),
            author: "author".to_owned(),
            binding: Some(b1.id),
            key: "k1".to_owned(),
            body: "slice ready".to_owned(),
            mentions: vec!["verifier".to_owned()],
            reply: false,
        })?;
        let dup = s.publish(Draft {
            formation: "f1".to_owned(),
            author: "author".to_owned(),
            binding: Some(b1.id),
            key: "k1".to_owned(),
            body: String::new(),
            mentions: vec!["verifier".to_owned()],
            reply: false,
        })?;
        assert_eq!(p1.id, dup.id);
        assert_eq!(p1.sequence, 1);

        let peek = s.inbox("f1", "verifier", false)?;
        assert_eq!(peek.cursor, 0);
        assert_eq!(peek.posts.len(), 1);
        assert_eq!(s.inbox("f1", "verifier", false)?.posts.len(), 1);
        assert_eq!(s.inbox("f1", "verifier", true)?.cursor, 1);
        assert!(s.inbox("f1", "verifier", false)?.posts.is_empty());
        Ok(())
    })
    .expect("mutate");
}

#[test]
fn bindings() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(Spec {
            name: "core".to_owned(),
            summary: "coding".to_owned(),
            supply: vec![
                candidate(Vendor::Agy, "gemini-4-hydrogen-high"),
                candidate(Vendor::Codex, "gpt-6.2-sol"),
            ],
        })?;
        s.create(
            "f2",
            "race check",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        let old = s.bind(Assign {
            formation: "f2".to_owned(),
            seat: "author".to_owned(),
            worker: "agy-1".to_owned(),
            role: None,
            template: "core".to_owned(),
            pin: None,
            entry: "agy-acp".to_owned(),
            confirmed: None,
            session: Some("sess-a".to_owned()),
            cwd: None,
        })?;
        let stale = s.stale("f2", "author", old.id)?;
        assert_eq!(stale.lifecycle, Lifecycle::Stale);
        assert_eq!(stale.activity, Activity::Unknown);

        s.revoke("f2", "author")?;
        let next = s.bind(Assign {
            formation: "f2".to_owned(),
            seat: "author".to_owned(),
            worker: "codex-1".to_owned(),
            role: None,
            template: "core".to_owned(),
            pin: None,
            entry: "codex-app".to_owned(),
            confirmed: Some("gpt-6.2-sol".to_owned()),
            session: Some("sess-b".to_owned()),
            cwd: None,
        })?;
        assert_eq!(next.snapshot.vendor, Vendor::Codex);
        assert_eq!(
            s.release("f2", "author", old.id).expect_err("old").class,
            Class::Conflict
        );
        let spoof = s
            .publish(Draft {
                formation: "f2".to_owned(),
                author: "author".to_owned(),
                binding: Some(old.id),
                key: "late-post".to_owned(),
                body: "late completion".to_owned(),
                mentions: Vec::new(),
                reply: false,
            })
            .expect_err("superseded");
        assert_eq!(spoof.class, Class::Conflict);
        assert_eq!(
            s.inspect("f2")?.seats[0].active.as_ref().map(|b| b.id),
            Some(next.id)
        );
        Ok(())
    })
    .expect("bindings");
}

#[test]
fn verification() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(Spec {
            name: "elite".to_owned(),
            summary: "700-score pool".to_owned(),
            supply: vec![
                candidate(Vendor::Agy, "gemini-4-hydrogen-high"),
                candidate(Vendor::Codex, "gpt-6.2-astra"),
            ],
        })?;
        s.create(
            "f3",
            "cross review",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let author = s.bind(Assign {
            formation: "f3".to_owned(),
            seat: "author".to_owned(),
            worker: "worker-same".to_owned(),
            role: None,
            template: "elite".to_owned(),
            pin: Some((Vendor::Agy, "gemini-4-hydrogen-high".to_owned())),
            entry: "agy-acp".to_owned(),
            confirmed: Some("gemini-4-hydrogen-high".to_owned()),
            session: None,
            cwd: None,
        })?;
        let first = s.assign(Task {
            formation: "f3".to_owned(),
            seat: "author".to_owned(),
            duty: Duty::Implement,
            summary: "implement ledger".to_owned(),
            post: None,
            artifact: None,
            against: None,
        })?;
        s.submit(Submit {
            obligation: first.id,
            binding: author.id,
            artifact: "commit:abc123".to_owned(),
            post: None,
        })?;
        let audit = s.assign(Task {
            formation: "f3".to_owned(),
            seat: "verifier".to_owned(),
            duty: Duty::Verify,
            summary: "audit commit:abc123".to_owned(),
            post: None,
            artifact: Some("commit:abc123".to_owned()),
            against: Some(first.id),
        })?;
        let denied = s
            .bind(Assign {
                formation: "f3".to_owned(),
                seat: "verifier".to_owned(),
                worker: "worker-same".to_owned(),
                role: None,
                template: "elite".to_owned(),
                pin: None,
                entry: "agy-acp".to_owned(),
                confirmed: None,
                session: None,
                cwd: None,
            })
            .expect_err("self review");
        assert_eq!(denied.class, Class::Policy);

        let verifier = s.bind(Assign {
            formation: "f3".to_owned(),
            seat: "verifier".to_owned(),
            worker: "worker-other".to_owned(),
            role: None,
            template: "elite".to_owned(),
            pin: None,
            entry: "codex-app".to_owned(),
            confirmed: Some("gpt-6.2-astra".to_owned()),
            session: None,
            cwd: None,
        })?;
        assert_eq!(verifier.snapshot.vendor, Vendor::Codex);

        s.observe(Observation {
            id: 0,
            formation: "f3".to_owned(),
            seat: "verifier".to_owned(),
            binding: verifier.id,
            obligation: Some(audit.id),
            delivery: Delivery::Unknown,
            detail: "pipe closed before turn ack".to_owned(),
        })?;
        assert_eq!(s.inspect("f3")?.unknowns.len(), 1);

        s.judge(Review {
            obligation: audit.id,
            binding: Some(verifier.id),
            approved: false,
            detail: "cursor bug on line 42".to_owned(),
            repair: Some("author".to_owned()),
        })?;
        let after = s.inspect("f3")?;
        assert_eq!(after.waiting.len(), 1);
        assert_eq!(after.waiting[0].duty, Duty::Repair);
        Ok(())
    })
    .expect("verification");
}

#[test]
fn wakeup() {
    let dir = tempdir().expect("tempdir");
    let home = dir.path().to_path_buf();
    Store::mutate(&home, |s| {
        s.create(
            "f4",
            "reactive wait",
            vec![("author".to_owned(), "author".to_owned())],
        )
    })
    .expect("init");
    let base = Store::query(&home, |s| Ok(s.ledger().revision)).expect("rev");
    let bg = home.clone();
    let handle = thread::spawn(move || {
        thread::sleep(Duration::from_millis(120));
        Store::mutate(&bg, |s| {
            s.publish(Draft {
                formation: "f4".to_owned(),
                author: "coordinator".to_owned(),
                binding: None,
                key: "wake-1".to_owned(),
                body: "deliverable landed".to_owned(),
                mentions: Vec::new(),
                reply: false,
            })
        })
        .expect("publish");
    });
    let view = wait(&home, "f4", base, 5).expect("wait");
    handle.join().expect("join");
    assert!(view.revision > base);
}
