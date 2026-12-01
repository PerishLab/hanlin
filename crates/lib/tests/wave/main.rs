mod repair;
mod slot;
use hanlin::board::{Draft, Submit, Task};
use hanlin::engine::Assign;
use hanlin::error::Class;
use hanlin::model::{
    Activity, Candidate, Delivery, Duty, Observation, Policy, State, Tier, Vendor,
};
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
        effort: None,
        healthy: true,
    }
}

fn corespec() -> Spec {
    Spec {
        name: "core".to_owned(),
        summary: "coding".to_owned(),
        tier: Some(Tier::Standard),
        supply: vec![candidate(Vendor::Agy, "gemini-4-hydrogen-high")],
        charter: None,
        policy: Some(Policy::Autonomous),
    }
}

fn assign(form: &str) -> Assign {
    Assign {
        formation: form.to_owned(),
        seat: "author".to_owned(),
        worker: "w1".to_owned(),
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

fn task(form: &str) -> Task {
    Task {
        formation: form.to_owned(),
        seat: "author".to_owned(),
        duty: Duty::Implement,
        summary: "work".to_owned(),
        post: None,
        artifact: None,
        against: None,
    }
}

#[test]
fn unknowns() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(corespec())?;
        s.create(
            "f1",
            "unknown separation",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        let b1 = s.bind(assign("f1"))?;
        let ob = s.assign(task("f1"))?;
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
        s.define(corespec())?;
        s.create(
            "f2",
            "since barrier",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        let b1 = s.bind(assign("f2"))?;
        let ob = s.assign(task("f2"))?;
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
        s.define(corespec())?;
        s.create(
            "f4",
            "quiesce",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        let b1 = s.bind(assign("f4"))?;
        let ob = s.assign(task("f4"))?;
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
            let mut first = assign(form);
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
            let mut req = assign(form);
            req.distinct = true;
            req.pin = Some((Vendor::Codex, "codex".to_owned(), None));
            let err = s
                .bind(req)
                .expect_err("submitted author still needs review");
            assert_eq!(err.class, Class::Policy);
            assert!(err.detail.contains("no distinct-vendor healthy candidate"));
        }
        Ok(())
    })
    .expect("reserve");
}
