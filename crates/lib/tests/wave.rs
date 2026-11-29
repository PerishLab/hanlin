use hanlin::board::{Draft, Submit, Task};
use hanlin::engine::Assign;
use hanlin::error::Class;
use hanlin::model::{Activity, Candidate, Delivery, Duty, Observation, Policy, State, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use hanlin::view::{Waiter, block};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::tempdir;

fn candidate(vendor: Vendor, model: &str) -> Candidate {
    Candidate {
        vendor,
        model: model.to_owned(),
        healthy: true,
    }
}

#[test]
fn unknowns() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(Spec {
            name: "core".to_owned(),
            summary: "coding".to_owned(),
            supply: vec![candidate(Vendor::Agy, "gemini-4-hydrogen-high")],
            policy: Policy::Autonomous,
        })?;
        s.create(
            "f1",
            "unknown separation",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        let b1 = s.bind(Assign {
            formation: "f1".to_owned(),
            seat: "author".to_owned(),
            worker: "w1".to_owned(),
            role: None,
            template: "core".to_owned(),
            pin: None,
            entry: "agy-acp".to_owned(),
            confirmed: None,
            session: None,
            cwd: None,
            distinct: false,
        })?;
        let ob = s.assign(Task {
            formation: "f1".to_owned(),
            seat: "author".to_owned(),
            duty: Duty::Implement,
            summary: "work".to_owned(),
            post: None,
            artifact: None,
            against: None,
        })?;
        s.observe(Observation {
            id: 0,
            formation: "f1".to_owned(),
            seat: "author".to_owned(),
            binding: b1.id,
            obligation: Some(ob.id),
            delivery: Delivery::Failed,
            detail: "handshake boom".to_owned(),
        })?;
        s.observe(Observation {
            id: 0,
            formation: "f1".to_owned(),
            seat: "author".to_owned(),
            binding: b1.id,
            obligation: None,
            delivery: Delivery::Unknown,
            detail: "pipe closed".to_owned(),
        })?;
        assert_eq!(s.inspect("f1")?.unknowns.len(), 2);

        s.submit(Submit {
            obligation: ob.id,
            binding: b1.id,
            artifact: "art:1".to_owned(),
            post: None,
        })?;
        assert_eq!(s.inspect("f1")?.unknowns.len(), 1);

        s.revoke("f1", "author")?;
        let view = s.inspect("f1")?;
        assert!(view.unknowns.is_empty());
        assert_eq!(s.ledger().observations.len(), 2);
        Ok(())
    })
    .expect("unknowns");
}

#[test]
fn since() {
    let dir = tempdir().expect("tempdir");
    let home = dir.path().to_path_buf();
    let rev = Store::mutate(&home, |s| {
        s.define(Spec {
            name: "core".to_owned(),
            summary: "coding".to_owned(),
            supply: vec![candidate(Vendor::Agy, "gemini-4-hydrogen-high")],
            policy: Policy::Autonomous,
        })?;
        s.create(
            "f2",
            "since barrier",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        let b1 = s.bind(Assign {
            formation: "f2".to_owned(),
            seat: "author".to_owned(),
            worker: "w1".to_owned(),
            role: None,
            template: "core".to_owned(),
            pin: None,
            entry: "agy-acp".to_owned(),
            confirmed: None,
            session: None,
            cwd: None,
            distinct: false,
        })?;
        let ob = s.assign(Task {
            formation: "f2".to_owned(),
            seat: "author".to_owned(),
            duty: Duty::Implement,
            summary: "work".to_owned(),
            post: None,
            artifact: None,
            against: None,
        })?;
        s.submit(Submit {
            obligation: ob.id,
            binding: b1.id,
            artifact: "art:1".to_owned(),
            post: None,
        })?;
        Ok(())
    })
    .and_then(|()| Store::query(&home, |s| Ok(s.ledger().revision)))
    .expect("setup");

    let bg = home.clone();
    let handle = thread::spawn(move || {
        thread::sleep(Duration::from_millis(180));
        Store::mutate(&bg, |s| {
            s.publish(Draft {
                formation: "f2".to_owned(),
                author: "coordinator".to_owned(),
                binding: None,
                key: "bump".to_owned(),
                body: "advance revision".to_owned(),
                mentions: Vec::new(),
                reply: false,
            })
        })
        .expect("publish");
    });

    let start = Instant::now();
    let view = block(&Waiter {
        home: &home,
        formation: "f2",
        since: rev,
        timeout: 5,
        settled: true,
    })
    .expect("block");
    handle.join().expect("join");
    assert!(start.elapsed() >= Duration::from_millis(150));
    assert!(view.revision > rev);
    assert!(view.unknowns.is_empty());
}

#[test]
fn ensure() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.create(
            "f3",
            "multi seat",
            vec![("alpha".to_owned(), "author".to_owned())],
        )?;
        s.ensure("f3", "beta", "author")?;
        s.ensure("f3", "beta", "author")?;
        s.ensure("f3", "verifier", "verifier")?;
        let view = s.inspect("f3")?;
        assert_eq!(view.seats.len(), 3);
        s.close("f3")?;
        let err = s.ensure("f3", "gamma", "author").expect_err("closed");
        assert_eq!(err.class, Class::Policy);
        Ok(())
    })
    .expect("ensure");
}

#[test]
fn quiesce() {
    let dir = tempdir().expect("tempdir");
    let home = dir.path().to_path_buf();
    let bid = Store::mutate(&home, |s| {
        s.define(Spec {
            name: "core".to_owned(),
            summary: "coding".to_owned(),
            supply: vec![candidate(Vendor::Agy, "gemini-4-hydrogen-high")],
            policy: Policy::Autonomous,
        })?;
        s.create(
            "f4",
            "quiesce",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        let b1 = s.bind(Assign {
            formation: "f4".to_owned(),
            seat: "author".to_owned(),
            worker: "w1".to_owned(),
            role: None,
            template: "core".to_owned(),
            pin: None,
            entry: "agy-acp".to_owned(),
            confirmed: None,
            session: None,
            cwd: None,
            distinct: false,
        })?;
        let ob = s.assign(Task {
            formation: "f4".to_owned(),
            seat: "author".to_owned(),
            duty: Duty::Implement,
            summary: "work".to_owned(),
            post: None,
            artifact: None,
            against: None,
        })?;
        s.observe(Observation {
            id: 0,
            formation: "f4".to_owned(),
            seat: "author".to_owned(),
            binding: b1.id,
            obligation: Some(ob.id),
            delivery: Delivery::Started,
            detail: "dispatched".to_owned(),
        })?;
        s.submit(Submit {
            obligation: ob.id,
            binding: b1.id,
            artifact: "art:1".to_owned(),
            post: None,
        })?;
        Ok(b1.id)
    })
    .expect("setup");

    let bg = home.clone();
    let handle = thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        Store::mutate(&bg, |s| {
            s.observe(Observation {
                id: 0,
                formation: "f4".to_owned(),
                seat: "author".to_owned(),
                binding: bid,
                obligation: None,
                delivery: Delivery::Completed,
                detail: "turn completed".to_owned(),
            })
        })
        .expect("complete");
    });

    let start = Instant::now();
    let view = block(&Waiter {
        home: &home,
        formation: "f4",
        since: 0,
        timeout: 5,
        settled: true,
    })
    .expect("block");
    handle.join().expect("join");
    assert!(start.elapsed() >= Duration::from_millis(160));
    assert_eq!(view.reviews[0].state, State::Submitted);
    assert_eq!(
        view.seats[0].active.as_ref().map(|b| b.activity),
        Some(Activity::Idle)
    );
}
