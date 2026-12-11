use super::{assign, spec, task};
use hanlin::board::{Review, Submit};
use hanlin::daemon::promote;
use hanlin::model::{Delivery, Observation, State, Window};
use hanlin::store::Store;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tempfile::tempdir;

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn observation(binding: u64, obligation: u64, delivery: Delivery) -> Observation {
    Observation {
        id: 0,
        formation: "f".into(),
        seat: "author".into(),
        binding,
        obligation: Some(obligation),
        delivery,
        detail: "dispatch".into(),
        usage: None,
        elapsed: None,
        at: None,
    }
}

fn setup(s: &mut Store) -> u64 {
    s.create("f", "delivery", vec![("author".into(), "author".into())])
        .unwrap();
    s.define(spec()).unwrap();
    s.bind(assign("f")).unwrap().id
}

#[test]
fn thresholds() {
    for (window, seconds) in [(Window::Short, 900), (Window::Medium, 2700)] {
        let dir = tempdir().unwrap();
        let home = dir.path();
        let start = 5000;
        let id = Store::mutate(home, |s| {
            let binding = setup(s);
            let id = s.schedule(task("f"), Some(window))?.id;
            for delivery in [Delivery::Queued, Delivery::Accepted] {
                s.timestamp(observation(binding, id, delivery), at(1))?;
            }
            s.overdue("f", at(start))?;
            assert!(s.ledger().posts.is_empty());
            s.timestamp(observation(binding, id, Delivery::Started), at(start))?;
            s.timestamp(observation(binding, id, Delivery::Started), at(start + 10))?;
            Ok(id)
        })
        .unwrap();
        Store::mutate(home, |s| {
            s.overdue("f", at(start + seconds - 1))?;
            assert!(s.ledger().posts.is_empty());
            s.overdue("f", at(start + seconds))?;
            let post = &s.ledger().posts[0];
            assert_eq!(post.mentions, ["coordinator"]);
            assert!(!post.reply);
            let ob = &s.ledger().obligations[&id];
            assert_eq!(ob.state, State::Pending);
            assert_eq!(ob.timing.unwrap().notice, Some(post.sequence));
            assert_eq!(ob.timing.unwrap().started, Some(at(start)));
            Ok(())
        })
        .unwrap();
        Store::mutate(home, |s| {
            s.overdue("f", at(start + seconds * 2))?;
            assert_eq!(s.ledger().posts.len(), 1);
            Ok(())
        })
        .unwrap();
    }
}

#[test]
fn handoff() {
    let dir = tempdir().unwrap();
    Store::mutate(dir.path(), |s| {
        let binding = setup(s);
        s.ensure("f", "verifier", "verifier")?;
        let mut req = assign("f");
        req.seat = "verifier".into();
        req.worker = "other".into();
        let verifier = s.bind(req)?.id;
        let work = s.schedule(task("f"), Some(Window::Short))?.id;
        s.timestamp(observation(binding, work, Delivery::Started), at(1))?;
        s.submit(Submit {
            binding,
            obligation: work,
            artifact: "result".into(),
            post: None,
        })?;
        promote(s, "f")?;
        let review = s.inspect("f")?.waiting.remove(0);
        assert_eq!(review.timing.unwrap().started, None);
        assert_eq!(review.timing.unwrap().window, Window::Short);
        s.overdue("f", at(1000))?;
        let mut started = observation(verifier, review.id, Delivery::Started);
        started.seat = "verifier".into();
        s.timestamp(started, at(1000))?;
        s.overdue("f", at(1899))?;
        s.judge(Review {
            obligation: review.id,
            binding: Some(verifier),
            approved: false,
            detail: "fix".into(),
            repair: Some("author".into()),
        })?;
        let repair = s.inspect("f")?.waiting.remove(0);
        assert_eq!(repair.timing, review.timing);
        s.overdue("f", at(5000))?;
        assert!(s.ledger().posts.is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn legacy() {
    let dir = tempdir().unwrap();
    let home = dir.path();
    let id = Store::mutate(home, |s| {
        setup(s);
        Ok(s.assign(task("f"))?.id)
    })
    .unwrap();
    let raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.join("ledger.json")).unwrap()).unwrap();
    assert!(raw["obligations"][id.to_string()].get("timing").is_none());
    Store::mutate(home, |s| {
        s.overdue("f", at(10000))?;
        assert_eq!(s.inspect("f")?.waiting[0].timing, None);
        assert!(s.ledger().posts.is_empty());
        Ok(())
    })
    .unwrap();
}
