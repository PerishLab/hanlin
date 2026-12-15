mod upgrade;

use hanlin::board::{Draft, Review, Submit, Task};
use hanlin::engine::Request;
use hanlin::error::Class;
use hanlin::model::{
    Activity, Candidate, Delivery, Duty, Lifecycle, Observation, Policy, Tier, Vendor,
};
use hanlin::store::Store;
use hanlin::template::Spec;
use hanlin::view::wait;
use serde_json::{Value, json};
use std::fs;
use std::thread;
use std::time::Duration;
use tempfile::tempdir;

fn candidate(vendor: Vendor, model: &str) -> Candidate {
    Candidate {
        vendor,
        model: model.to_owned(),
        effort: None,
        healthy: true,
    }
}

fn spec(name: &str, summary: &str, supply: Vec<Candidate>) -> Spec {
    Spec {
        name: name.to_owned(),
        summary: summary.to_owned(),
        tier: Some(Tier::Standard),
        supply,
        charter: None,
        policy: Some(Policy::Autonomous),
    }
}

fn req(form: &str, seat: &str, worker: &str, tpl: &str) -> Request {
    Request {
        formation: form.to_owned(),
        seat: seat.to_owned(),
        worker: worker.to_owned(),
        role: None,
        template: tpl.to_owned(),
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
fn versions() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("ledger.json");
    for version in [0, 2, u64::from(u32::MAX) + 1] {
        let raw = format!("{{\n  \"version\": {version},\n  \"formations\": []\n}}\n");
        fs::write(&path, &raw).expect("write ledger");
        let read = Store::read(dir.path()).err().expect("reject read");
        assert_eq!(read.class, Class::State);
        assert!(read.detail.starts_with("unsupported ledger version"));
        let write = Store::mutate(dir.path(), |s| Ok(s.allocate())).expect_err("reject mutation");
        assert_eq!(write, read);
        assert_eq!(fs::read(&path).expect("ledger"), raw.as_bytes());
        assert!(!path.with_extension("tmp").exists());
    }
}

fn extensions(home: &std::path::Path) {
    let path = home.join("ledger.json");
    let mut raw: Value = serde_json::from_slice(&fs::read(&path).expect("ledger")).expect("json");
    let id = raw["obligations"]
        .as_object()
        .and_then(|items| items.keys().next())
        .expect("reply obligation");
    let obligation = format!("/obligations/{id}");
    let locations = [
        "",
        "/formations/f1",
        "/formations/f1/seats/author",
        "/posts/0",
        &obligation,
    ];
    let extension = json!({"values": [2, null, true]});
    for location in locations {
        raw.pointer_mut(location).expect(location)["extension"] = extension.clone();
    }
    fs::write(&path, serde_json::to_vec(&raw).expect("json")).expect("write ledger");
    Store::mutate(home, |s| Ok(s.allocate())).expect("mutate");
    let result: Value = serde_json::from_slice(&fs::read(&path).expect("ledger")).expect("json");
    assert_ne!(result["revision"], raw["revision"]);
    for location in locations {
        assert_eq!(
            result.pointer(location).expect(location)["extension"],
            extension
        );
    }
}

#[test]
fn cursors() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(spec(
            "core",
            "coding",
            vec![candidate(Vendor::Agy, "gemini-4-hydrogen-high")],
        ))?;
        s.create(
            "f1",
            "ship feature",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let mut r1 = req("f1", "author", "w1", "core");
        r1.confirmed = Some("gemini-4-hydrogen-high".to_owned());
        r1.session = Some("s1".to_owned());
        let b1 = s.bind(r1)?;
        let p1 = s.publish(Draft {
            formation: "f1".to_owned(),
            author: "author".to_owned(),
            binding: Some(b1.id),
            key: "k1".to_owned(),
            body: "slice ready".to_owned(),
            mentions: vec!["author".to_owned()],
            reply: true,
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
    extensions(dir.path());
}

#[test]
fn bindings() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(spec(
            "core",
            "coding",
            vec![
                candidate(Vendor::Agy, "gemini-4-hydrogen-high"),
                candidate(Vendor::Codex, "gpt-6.2-sol"),
            ],
        ))?;
        s.create(
            "f2",
            "race check",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        let mut ro = req("f2", "author", "agy-1", "core");
        ro.session = Some("sess-a".to_owned());
        let old = s.bind(ro)?;
        let stale = s.stale("f2", "author", old.id)?;
        assert_eq!(stale.lifecycle, Lifecycle::Stale);
        assert_eq!(stale.activity, Activity::Unknown);

        s.revoke("f2", "author")?;
        let mut rn = req("f2", "author", "codex-1", "core");
        rn.entry = "codex-app".to_owned();
        rn.confirmed = Some("gpt-6.2-sol".to_owned());
        rn.session = Some("sess-b".to_owned());
        let next = s.bind(rn)?;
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
        s.define(spec(
            "elite",
            "700-score pool",
            vec![
                candidate(Vendor::Agy, "gemini-4-hydrogen-high"),
                candidate(Vendor::Codex, "gpt-6.2-astra"),
            ],
        ))?;
        s.create(
            "f3",
            "cross review",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let mut firstreq = req("f3", "author", "worker-same", "elite");
        firstreq.confirmed = Some("gemini-4-hydrogen-high".to_owned());
        firstreq.pin = Some((Vendor::Agy, "gemini-4-hydrogen-high".to_owned(), None));
        let author = s.bind(firstreq)?;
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
            .bind(req("f3", "verifier", "worker-same", "elite"))
            .expect_err("self review");
        assert_eq!(denied.class, Class::Policy);

        let mut rv = req("f3", "verifier", "worker-other", "elite");
        rv.entry = "codex-app".to_owned();
        rv.confirmed = Some("gpt-6.2-astra".to_owned());
        let verifier = s.bind(rv)?;
        assert_eq!(verifier.snapshot.vendor, Vendor::Codex);

        s.observe(Observation {
            id: 0,
            formation: "f3".to_owned(),
            seat: "verifier".to_owned(),
            binding: verifier.id,
            obligation: Some(audit.id),
            delivery: Delivery::Unknown,
            detail: "pipe closed before turn ack".to_owned(),
            usage: None,
            elapsed: None,
            at: None,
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
