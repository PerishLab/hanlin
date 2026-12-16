use super::{Fixture, Outcome, Store, continuity::review, dates, probe, task};
use hanlin::board::Block;
use hanlin::model::{Change, Delivery, Duty};
use hanlin::view::responsibility::Entry;
use serde_json::{Value, json};
use std::fs;
use tempfile::tempdir;

fn block(obligation: u64, binding: u64) -> Block {
    Block {
        obligation,
        binding,
        post: None,
        reason: "private block".into(),
    }
}

fn spans(entry: &Entry, kind: &str) -> Vec<(&'static str, Option<u64>)> {
    entry
        .timeline
        .intervals
        .iter()
        .filter(|i| i.kind == kind)
        .map(|i| (i.state, i.duration))
        .collect()
}

#[test]
fn completion() -> Outcome<()> {
    let home = tempdir().unwrap();
    let (original, verification) = Store::mutate(home.path(), |s| {
        let mut f = Fixture(s);
        f.fixture()?;
        let author = f.bind("author", "private worker")?;
        f.bind("verifier", "review")?;
        let original = f.0.assign(task("f1"))?.id;
        f.record(author, original, (Delivery::Started, "private detail", 12))?;
        f.submit(original, author)?;
        f.record(
            author,
            original,
            (Delivery::Completed, "private detail", 30),
        )?;
        let verification = review(&mut f, original, "private verdict", true)?;
        Ok((original, verification))
    })?;
    let path = home.path().join("ledger.json");
    let raw = dates(
        &path,
        &[(original, Some(10)), (verification, Some(22))],
        None,
    );
    let mut book: Value = serde_json::from_slice(&raw).unwrap();
    let events = book["transitions"].as_array_mut().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["kind"], "submitted");
    assert_eq!(events[1]["kind"], "approved");
    assert_eq!(events[1]["target"], original);
    events[0]["at"] = json!(20);
    events[1]["at"] = json!(25);
    let before = serde_json::to_vec(&book).unwrap();
    fs::write(&path, &before).unwrap();
    let current = Store::query(home.path(), |s| s.trace(probe(None, None)))?;
    let text = current.render();
    assert!(text.contains("interval=submission_to_verdict"));
    assert!(text.contains("kind=approved"));
    assert!(!text.contains("private"));
    let view = current.responsibility.unwrap();
    assert!(!json!(view).to_string().contains("private"));
    let chain = &view.chains[0];
    let root = &chain.obligations[0];
    assert_eq!(spans(root, "created_to_start"), [("computed", Some(2))]);
    assert_eq!(spans(root, "start_to_submission"), [("computed", Some(8))]);
    assert_eq!(
        spans(root, "submission_to_verdict"),
        [("computed", Some(5))]
    );
    assert_eq!(
        spans(&chain.obligations[1], "created_to_verdict"),
        [("computed", Some(3))]
    );
    assert_eq!(chain.span.delivery.duration, Some(15));
    assert_eq!(chain.span.verdict, Some(25));
    assert_eq!(current.quality.clean, 1);
    assert_eq!(current.stats.tokens.as_ref().unwrap().total, Some(5));
    assert_eq!(fs::read(&path).unwrap(), before);

    book.as_object_mut().unwrap().remove("transitions");
    let before = serde_json::to_vec(&book).unwrap();
    fs::write(&path, &before).unwrap();
    let legacy = Store::query(home.path(), |s| s.trace(probe(None, None)))?;
    assert_eq!(legacy.quality, current.quality);
    assert_eq!(legacy.stats, current.stats);
    let chain = &legacy.responsibility.unwrap().chains[0];
    assert_eq!(chain.span.verdict, None);
    assert_eq!(chain.span.delivery.state, "missing");
    let root = &chain.obligations[0];
    assert!(root.timeline.transitions.is_empty());
    assert_eq!(spans(root, "start_to_submission"), [("missing", None)]);
    assert_eq!(spans(root, "submission_to_verdict"), [("missing", None)]);
    assert_eq!(fs::read(path).unwrap(), before);
    Ok(())
}

#[test]
fn submitted() -> Outcome<()> {
    let home = tempdir().unwrap();
    Store::mutate(home.path(), |s| {
        let mut f = Fixture(s);
        f.fixture()?;
        let author = f.bind("author", "worker")?;
        let first = f.0.assign(task("f1"))?.id;
        f.submit(first, author)?;
        let second = f.0.assign(task("f1"))?.id;
        f.record(author, second, (Delivery::Started, "private detail", 12))?;
        f.submit(second, author)?;
        Ok(())
    })?;
    let view = Store::read(home.path())?
        .trace(probe(None, None))?
        .responsibility
        .unwrap();
    let work = &view.chains[0].obligations[0];
    assert!(work.open);
    assert_eq!(spans(work, "created_to_start"), [("missing", None)]);
    assert_eq!(spans(work, "submission_to_verdict"), [("open", None)]);

    let path = home.path().join("ledger.json");
    let mut book: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    book.as_object_mut().unwrap().remove("transitions");
    fs::write(path, serde_json::to_vec(&book).unwrap()).unwrap();
    let view = Store::read(home.path())?
        .trace(probe(None, None))?
        .responsibility
        .unwrap();
    let legacy = &view.chains[1].obligations[0];
    assert!(legacy.open);
    assert_eq!(spans(legacy, "created_to_submission"), [("missing", None)]);
    assert_eq!(spans(legacy, "start_to_submission"), [("missing", None)]);
    assert_eq!(spans(legacy, "submission_to_verdict"), [("missing", None)]);
    Ok(())
}

#[test]
fn reply() -> Outcome<()> {
    let home = tempdir().unwrap();
    Store::mutate(home.path(), |s| {
        let mut f = Fixture(s);
        f.fixture()?;
        let author = f.bind("author", "worker")?;
        f.post("coordinator", None, true)?;
        let id =
            f.0.ledger()
                .obligations
                .values()
                .find(|ob| ob.duty == Duty::Decide)
                .unwrap()
                .id;
        f.submit(id, author)?;
        let view = f.0.trace(probe(None, None))?.responsibility.unwrap();
        let reply = &view.other[0];
        assert!(!reply.open);
        assert!(spans(reply, "submission_to_verdict").is_empty());
        assert!(reply.timeline.intervals.iter().all(|i| i.state != "open"));
        f.verdict(id, None, true)?;
        let judged = f.0.trace(probe(None, None))?.responsibility.unwrap();
        let intervals = spans(&judged.other[0], "submission_to_verdict");
        assert!(matches!(intervals.as_slice(), [("computed", Some(_))]));
        Ok(())
    })
}

#[test]
fn rollback() -> Outcome<()> {
    let home = tempdir().unwrap();
    let (id, binding) = Store::mutate(home.path(), |s| {
        let mut f = Fixture(s);
        f.fixture()?;
        let binding = f.bind("author", "worker")?;
        let id = f.0.assign(task("f1"))?.id;
        f.0.block(block(id, binding))?;
        Ok((id, binding))
    })?;
    let path = home.path().join("ledger.json");
    let mut book: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    book.as_object_mut().unwrap().remove("transitions");
    let before = serde_json::to_vec(&book).unwrap();
    fs::write(&path, &before).unwrap();
    let failed = Store::mutate(home.path(), |s| {
        let mut f = Fixture(s);
        f.post("coordinator", None, false)?;
        f.submit(id, binding)?;
        f.submit(id, binding)
    });
    assert!(failed.is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    Store::mutate(home.path(), |s| Fixture(s).post("coordinator", None, false))?;
    let store = Store::read(home.path())?;
    assert_eq!(store.ledger().transitions.len(), 1);
    let view = store.trace(probe(None, None))?.responsibility.unwrap();
    let work = &view.chains[0].obligations[0];
    assert_eq!(spans(work, "blocked"), [("missing", None)]);
    assert_eq!(spans(work, "created_to_submission"), [("open", None)]);
    Ok(())
}

#[test]
fn episodes() -> Outcome<()> {
    let home = tempdir().unwrap();
    let (repair, author, reviewer) = Store::mutate(home.path(), |s| {
        let mut f = Fixture(s);
        f.fixture()?;
        let author = f.bind("author", "first")?;
        let reviewer = f.bind("verifier", "review")?;
        let original = f.0.assign(task("f1"))?.id;
        f.submit(original, author)?;
        assert!(f.submit(original, author).is_err());
        let refusal = review(&mut f, original, "private rejection", false)?;
        assert!(f.verdict(refusal, Some(reviewer), true).is_err());
        let repair =
            f.0.ledger()
                .obligations
                .values()
                .find(|ob| ob.duty == Duty::Repair)
                .unwrap()
                .id;
        assert!(f.0.block(block(repair, reviewer)).is_err());
        f.0.block(block(repair, author))?;
        assert!(f.0.block(block(repair, author)).is_err());
        assert!(f.submit(repair, author).is_err());
        assert!(f.verdict(repair, None, true).is_err());
        Ok((repair, author, reviewer))
    })?;
    Store::mutate(home.path(), |s| {
        let mut f = Fixture(s);
        let report = f.0.trace(probe(None, None))?;
        let chain = &report.responsibility.unwrap().chains[0];
        assert_eq!(chain.span.delivery.state, "open");
        assert_eq!(spans(&chain.obligations[2], "blocked"), [("open", None)]);
        f.post("coordinator", None, false)?;
        f.post("verifier", Some(reviewer), false)?;
        f.0.block(block(repair, author))?;
        f.post("coordinator", None, false)?;
        assert_eq!(f.0.ledger().transitions.len(), 5);
        f.post("coordinator", None, true)?;
        f.submit(repair, author)?;
        review(&mut f, repair, "private approval", true)?;
        Ok(())
    })?;
    let path = home.path().join("ledger.json");
    let mut book: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let events = book["transitions"].as_array_mut().unwrap();
    assert_eq!(events.len(), 8);
    assert_eq!(events[1]["kind"], "rejected");
    assert!(events[1]["id"].as_u64().unwrap() < repair);
    for (event, at) in events.iter_mut().zip([10, 40, 50, 50, 60, 55, 70, 35]) {
        event["at"] = json!(at);
    }
    fs::write(&path, serde_json::to_vec(&book).unwrap()).unwrap();
    let report = Store::read(home.path())?.trace(probe(None, None))?;
    assert_eq!((report.quality.clean, report.quality.repairs), (0, 1));
    assert!(report.render().contains("state=clock_regression"));
    let view = report.responsibility.unwrap();
    assert!(!json!(view).to_string().contains("private"));
    let chain = &view.chains[0];
    assert_eq!(chain.span.verdict, Some(35));
    let work = &chain.obligations[2];
    let events = &work.timeline.transitions;
    assert_eq!(events.len(), 5);
    assert!(events.windows(2).all(|pair| pair[0].id < pair[1].id));
    for pair in events.chunks_exact(2) {
        assert_eq!(pair[0].change, Change::Blocked);
        assert!(
            matches!(pair[1].change, Change::Resumed { block: Some(id), post: Some(_) } if id == pair[0].id)
        );
    }
    assert_eq!(
        spans(work, "blocked"),
        [("computed", Some(0)), ("clock_regression", None)]
    );
    Ok(())
}
