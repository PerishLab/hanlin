use super::{Fixture, Outcome, Store, continuity::review, probe, task};
use hanlin::board::Task;
use hanlin::model::{Delivery, Duty};
use hanlin::view::Probe;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use tempfile::tempdir;

struct Cycle {
    verify: u64,
    event: u64,
    repair: u64,
}

fn seed(home: &Path, count: usize) -> Outcome<(u64, Vec<Cycle>)> {
    Store::mutate(home, |store| {
        let mut f = Fixture(store);
        f.fixture()?;
        f.0.limit("f1", count)?;
        let author = f.bind("author", "work")?;
        f.bind("verifier", "review")?;
        let original = f.0.assign(task("f1"))?.id;
        f.record(
            author,
            original,
            (Delivery::Completed, "private detail", 30),
        )?;
        let mut target = original;
        let mut cycles = Vec::new();
        for _ in 0..count {
            f.submit(target, author)?;
            let verify = review(&mut f, target, "private rejection", false)?;
            let event = f.0.ledger().transitions.last().unwrap().id;
            let repair =
                f.0.ledger()
                    .obligations
                    .values()
                    .find(|ob| ob.against == Some(verify))
                    .unwrap()
                    .id;
            cycles.push(Cycle {
                verify,
                event,
                repair,
            });
            target = repair;
        }
        Ok((original, cycles))
    })
}

fn stamp(book: &mut Value, cycle: &Cycle, created: Option<u64>) {
    let events = book["transitions"].as_array_mut().unwrap();
    let verdict = events
        .iter_mut()
        .find(|event| event["id"] == cycle.event)
        .unwrap();
    verdict["at"] = json!(100);
    book["obligations"][cycle.repair.to_string()]["created"] = json!(created);
}

#[test]
fn distribution() -> Outcome<()> {
    let home = tempdir().unwrap();
    let (original, cycles) = seed(home.path(), 10)?;
    Store::mutate(home.path(), |store| {
        store.assign(Task {
            duty: Duty::Repair,
            against: Some(cycles[0].verify),
            ..task("f1")
        })?;
        store.assign(Task {
            duty: Duty::Repair,
            against: Some(original),
            ..task("f1")
        })?;
        Ok(())
    })?;
    let path = home.path().join("ledger.json");
    let mut book: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    book["obligations"][original.to_string()]["created"] = json!(10);
    let delays = [0, 0, 27818392, 9918, 6752, 1, 2, 3, 4, 5];
    for (cycle, duration) in cycles.iter().zip(delays) {
        stamp(&mut book, cycle, Some(100 + duration));
    }
    let before = serde_json::to_vec(&book).unwrap();
    fs::write(&path, &before).unwrap();
    let store = Store::read(home.path())?;
    let scope = probe(Some(10), Some(10));
    let report = store.chain(scope.clone(), original)?;
    assert_eq!(report.stats.tokens.as_ref().unwrap().total, Some(5));
    let summary = &report.delays;
    assert_eq!(store.trace(scope.clone())?.delays, *summary);
    assert_eq!(store.report(scope)?.delays, *summary);
    assert_eq!(summary.rejected, 10);
    assert_eq!(summary.computed, 10);
    assert_eq!(summary.coverage, Some(1.0));
    assert_eq!(summary.median, Some(3));
    assert_eq!(summary.upper, Some(9918));
    assert_eq!(summary.maximum, Some(27818392));
    let rows = &summary.intervals;
    assert_eq!(rows[0].original, original);
    assert_eq!(rows[0].verify, cycles[2].verify);
    assert_eq!(rows[0].interval.start.unwrap().id, cycles[2].event);
    assert_eq!(rows[0].interval.end.unwrap().id, cycles[2].repair);
    assert_eq!(rows[8].interval.end.unwrap().id, cycles[0].repair);
    assert_eq!(rows[8].interval.duration, Some(0));
    assert_eq!(rows[9].interval.duration, Some(0));
    let empty = store.chain(probe(Some(11), None), original)?.delays;
    assert_eq!(empty.rejected, 0);
    assert_eq!(empty.coverage, None);
    assert_eq!(empty.median, None);
    assert!(empty.intervals.is_empty());
    assert_eq!(fs::read(path).unwrap(), before);
    Ok(())
}

#[test]
fn incomplete() -> Outcome<()> {
    let home = tempdir().unwrap();
    let (original, cycles) = seed(home.path(), 3)?;
    Store::mutate(home.path(), |store| {
        store.create("f2", "goal", vec![("author".into(), "author".into())])?;
        Ok(())
    })?;
    let path = home.path().join("ledger.json");
    let mut book: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    stamp(&mut book, &cycles[0], None);
    stamp(&mut book, &cycles[1], Some(99));
    book["obligations"][cycles[2].repair.to_string()]["formation"] = json!("f2");
    book["obligations"][original.to_string()]["created"] = Value::Null;
    fs::write(&path, serde_json::to_vec(&book).unwrap()).unwrap();
    let store = Store::read(home.path())?;
    let report = store.report(Probe::default())?;
    let summary = &report.delays;
    assert_eq!(summary.rejected, 3);
    assert_eq!(summary.computed, 0);
    assert_eq!(summary.coverage, Some(0.0));
    assert_eq!(summary.maximum, None);
    assert_eq!(summary.upper, None);
    assert_eq!(
        (summary.missing, summary.reversed, summary.unpaired),
        (1, 1, 1)
    );
    assert_eq!(summary.intervals[0].interval.state, "missing");
    assert_eq!(summary.intervals[1].interval.state, "clock_regression");
    assert_eq!(summary.intervals[2].interval.state, "unpaired");
    assert_eq!(summary.intervals[2].interval.end, None);
    let timed = store.chain(probe(Some(0), None), original)?.delays;
    assert_eq!(timed.undated, [original]);
    assert_eq!(timed.rejected, 0);
    book.as_object_mut().unwrap().remove("transitions");
    let before = serde_json::to_vec(&book).unwrap();
    fs::write(&path, &before).unwrap();
    let legacy = Store::read(home.path())?.report(Probe::default())?;
    assert_eq!(legacy.quality, report.quality);
    assert_eq!(legacy.stats, report.stats);
    assert_eq!(legacy.delays.missing, 2);
    assert_eq!(legacy.delays.unpaired, 1);
    assert_eq!(legacy.delays.intervals[1].interval.start, None);
    assert_eq!(
        legacy.delays.intervals[1].interval.end.unwrap().at,
        Some(99)
    );
    assert_eq!(fs::read(path).unwrap(), before);
    Ok(())
}
