use super::{assign, obs, spec, task, tokens};
use hanlin::board::{Review, Submit, Task};
use hanlin::error::Outcome;
use hanlin::model::{Delivery, Duty, Observation};
use hanlin::store::Store;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use tempfile::tempdir;

mod reassignment;

struct Fixture<'a>(&'a mut Store);

#[derive(Clone, Copy)]
struct Work<'a> {
    seat: &'a str,
    binding: u64,
    obligation: u64,
}

const AUTHOR: &str = "author";
const REVIEWER: &str = "verifier";

impl Fixture<'_> {
    fn start(&mut self) -> Outcome<()> {
        self.0.define(spec())?;
        self.0.create(
            "f1",
            "contrast",
            vec![
                (AUTHOR.into(), AUTHOR.into()),
                (REVIEWER.into(), REVIEWER.into()),
            ],
        )?;
        Ok(())
    }

    fn bind(&mut self, seat: &str, worker: &str) -> Outcome<u64> {
        let mut request = assign("f1");
        request.seat = seat.into();
        request.worker = worker.into();
        self.0.bind(request).map(|binding| binding.id)
    }

    fn review(&mut self, parent: Work<'_>, binding: u64) -> Outcome<Work<'static>> {
        let obligation = self
            .0
            .assign(Task {
                duty: Duty::Verify,
                seat: REVIEWER.into(),
                against: Some(parent.obligation),
                ..task("f1")
            })?
            .id;
        Ok(Work {
            seat: REVIEWER,
            binding,
            obligation,
        })
    }

    fn submit(&mut self, work: Work<'_>, artifact: &str) -> Outcome<()> {
        self.0.submit(Submit {
            obligation: work.obligation,
            binding: work.binding,
            artifact: artifact.into(),
            post: None,
        })?;
        Ok(())
    }

    fn judge(&mut self, work: Work<'_>, approved: bool) -> Outcome<()> {
        self.0.judge(Review {
            obligation: work.obligation,
            binding: Some(work.binding),
            approved,
            detail: "review result".into(),
            repair: (!approved).then(|| AUTHOR.into()),
        })?;
        Ok(())
    }

    fn repair(&self, parent: Work<'_>, binding: u64) -> Work<'static> {
        let ob = self
            .0
            .ledger()
            .obligations
            .values()
            .find(|ob| ob.duty == Duty::Repair && ob.against == Some(parent.obligation))
            .expect("repair");
        Work {
            seat: AUTHOR,
            binding,
            obligation: ob.id,
        }
    }

    fn record(&mut self, work: Work<'_>, event: (Delivery, &str, u64)) -> Outcome<u64> {
        let (delivery, detail, at) = event;
        let mut item = item(work, delivery, at);
        item.detail = detail.into();
        self.0.observe(item).map(|obs| obs.id)
    }

    fn begin(&mut self, work: Work<'_>, at: u64, detail: &str) -> Outcome<()> {
        self.record(work, (Delivery::Queued, detail, at))?;
        self.record(work, (Delivery::Started, "turn started", at + 4))?;
        Ok(())
    }

    fn finish(&mut self, work: Work<'_>, at: u64, elapsed: u64, total: u64) -> Outcome<u64> {
        let mut item = item(work, Delivery::Completed, at + 4 + elapsed);
        item.elapsed = Some(elapsed);
        item.usage = Some(tokens(0, total, total));
        self.0.observe(item).map(|obs| obs.id)
    }

    fn turn(&mut self, work: Work<'_>, at: u64, elapsed: u64, total: u64) -> Outcome<u64> {
        self.begin(work, at, "dispatched")?;
        self.finish(work, at, elapsed, total)
    }
}

fn item(work: Work<'_>, delivery: Delivery, at: u64) -> Observation {
    let mut item = obs(work.binding, Some(work.obligation), delivery, None);
    item.seat = work.seat.into();
    item.at = Some(at);
    item
}

fn metric<'a>(row: &'a Value, field: &str) -> &'a Value {
    row["metrics"]
        .as_array()
        .expect("metrics")
        .iter()
        .find(|metric| metric["field"] == field)
        .expect("field")
}

fn read(home: &Path) -> Value {
    Store::query(home, |s| s.evidence("f1", None)).expect("review evidence")
}

fn row<'a>(evidence: &'a Value, kind: &str) -> &'a Value {
    evidence["comparisons"]
        .as_array()
        .expect("comparisons")
        .iter()
        .find(|row| row["kind"] == kind)
        .expect("comparison")
}

struct Sample {
    initial: Work<'static>,
    review: Work<'static>,
    repair: Work<'static>,
    last: Work<'static>,
    before: u64,
    after: u64,
}

#[test]
fn reverification() {
    let dir = tempdir().expect("home");
    let home = dir.path();
    let Sample {
        initial,
        review,
        repair,
        last,
        before: baseline,
        after,
    } = Store::mutate(home, |s| {
        let mut fx = Fixture(s);
        fx.start()?;
        let author = fx.bind(AUTHOR, "author-worker")?;
        let reviewer = fx.bind(REVIEWER, "verifier-worker")?;
        let initial = Work {
            seat: AUTHOR,
            binding: author,
            obligation: fx.0.assign(task("f1"))?.id,
        };
        fx.turn(initial, 10, 20, 100)?;
        fx.submit(initial, "review delivery covers 15 files")?;
        let review = fx.review(initial, reviewer)?;
        let before = fx.turn(review, 50, 206390, 412871)?;
        fx.judge(review, false)?;
        let repair = fx.repair(review, author);
        fx.turn(repair, 100, 20, 50)?;
        fx.submit(repair, "repair covers 2 files")?;
        let last = fx.review(repair, reviewer)?;
        let after = fx.turn(last, 300_000, 43706, 414222)?;
        fx.judge(last, true)?;
        Ok(Sample {
            initial,
            review,
            repair,
            last,
            before,
            after,
        })
    })
    .expect("seed");

    let path = home.join("ledger.json");
    let mut book: Value = serde_json::from_slice(&fs::read(&path).expect("ledger")).expect("JSON");
    let observations = book["observations"].as_array_mut().expect("observations");
    let receipt = observations
        .iter()
        .find(|item| item["id"] == baseline)
        .expect("review")
        .clone();
    observations.push(receipt);
    let before = serde_json::to_vec(&book).expect("serialize");
    fs::write(&path, &before).expect("fixture");

    let evidence = read(home);
    assert_eq!(evidence["observations"], book["observations"]);
    let difference = row(&evidence, "reverification");
    assert_eq!(difference["original"], initial.obligation);
    assert_eq!(difference["via"], repair.obligation);
    assert_eq!(difference["scope"], "linked_deliveries");
    for (side, work, terminal) in [("before", review, baseline), ("after", last, after)] {
        assert_eq!(difference[side]["obligation"], work.obligation);
        assert_eq!(difference[side]["binding"], work.binding);
        assert_eq!(difference[side]["observations"][2], terminal);
        assert_eq!(difference[side]["completed_turns"], 1);
    }
    let elapsed = metric(difference, "elapsed_ms");
    assert_eq!(elapsed["before"]["value"], 206390);
    assert_eq!(elapsed["after"]["value"], 43706);
    assert_eq!(elapsed["unit"], "ms");
    assert_eq!(elapsed["change"]["direction"], "decrease");
    assert_eq!(elapsed["change"]["amount"], 162684);
    let total = metric(difference, "total");
    assert_eq!(total["before"]["value"], 412871);
    assert_eq!(total["after"]["value"], 414222);
    assert_eq!(total["change"]["direction"], "increase");
    assert_eq!(total["change"]["amount"], 1351);
    let wait = metric(difference, "dispatch_wait_ms");
    assert_eq!(wait["before"]["value"], 4);
    assert_eq!(wait["after"]["value"], 4);
    let zero = metric(difference, "input");
    assert_eq!(
        zero["change"],
        json!({"direction":"unchanged","amount":0,"percent":null})
    );
    assert!(metric(difference, "cached")["change"].is_null());
    let delivery = row(&evidence, "repair");
    assert_eq!(delivery["before"]["obligation"], initial.obligation);
    assert_eq!(delivery["after"]["obligation"], repair.obligation);
    assert_eq!(delivery["via"], review.obligation);
    assert_eq!(
        metric(delivery, "elapsed_ms")["change"]["direction"],
        "unchanged"
    );
    assert!(Store::query(home, |s| s.evidence("f1", Some(review.binding))).is_err());
    assert_eq!(fs::read(path).expect("read-only ledger"), before);
}

#[test]
fn repeat() {
    let dir = tempdir().expect("home");
    let home = dir.path();
    let (pair, roots, conflict) = Store::mutate(home, |s| {
        let mut fx = Fixture(s);
        fx.start()?;
        let binding = fx.bind(AUTHOR, "author-worker")?;
        let original = Work {
            seat: AUTHOR,
            binding,
            obligation: fx.0.assign(task("f1"))?.id,
        };
        let independent = Work {
            obligation: fx.0.assign(task("f1"))?.id,
            ..original
        };
        let first = fx.turn(original, 10, 0, 0)?;
        fx.begin(original, 20, "reminder")?;
        let second = fx.finish(original, 20, 8, 10)?;
        fx.begin(original, 30, "reminder")?;
        fx.record(independent, (Delivery::Queued, "busy_append", 35))?;
        fx.finish(original, 30, 10, 1000)?;
        fx.finish(independent, 40, 10, 1000)?;
        fx.turn(independent, 70, 10, 1000)?;
        let conflict = fx.turn(independent, 90, 12, 1500)?;
        Ok((
            (first, second),
            (original.obligation, independent.obligation),
            conflict,
        ))
    })
    .expect("seed");
    let path = home.join("ledger.json");
    let mut book: Value = serde_json::from_slice(&fs::read(&path).expect("ledger")).expect("JSON");
    let observations = book["observations"].as_array_mut().expect("observations");
    let mut alias = observations
        .iter()
        .find(|obs| obs["id"] == conflict)
        .expect("receipt")
        .clone();
    alias["obligation"] = roots.0.into();
    observations.push(alias);
    fs::write(path, serde_json::to_vec(&book).expect("serialize")).expect("fixture");
    let evidence = read(home);
    assert_eq!(evidence["comparisons"].as_array().unwrap().len(), 1);
    let comparison = row(&evidence, "repeat");
    assert_eq!(comparison["original"], roots.0);
    assert_eq!(comparison["before"]["observations"][2], pair.0);
    assert_eq!(comparison["after"]["observations"][2], pair.1);
    assert_eq!(
        metric(comparison, "total")["change"],
        json!({"direction":"increase","amount":10,"percent":null})
    );
}
