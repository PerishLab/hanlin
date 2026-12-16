use super::{Fixture, dates, probe, task};
use hanlin::model::{Delivery, Duty};
use hanlin::store::Store;
use hanlin::view::responsibility::{Actor, Kind, Link, Outcome};
use std::fs;
use tempfile::tempdir;

struct Seed {
    original: u64,
    independent: u64,
    reply: u64,
    initial: u64,
    failed: u64,
    limited: u64,
    last: u64,
    late: u64,
    unreported: u64,
}

#[test]
fn replacement() {
    let dir = tempdir().expect("home");
    let Seed {
        original,
        independent,
        reply,
        initial,
        failed,
        limited,
        last,
        late,
        unreported,
    } = Store::mutate(dir.path(), |s| {
        let mut fixture = Fixture(s);
        fixture.fixture()?;
        let original = fixture.0.assign(task("f1"))?.id;
        let initial = fixture.bind("author", "initial-worker")?;
        fixture.record(initial, original, (Delivery::Queued, "dispatched", 20))?;
        fixture.record(initial, original, (Delivery::Started, "private detail", 21))?;
        fixture.record(
            initial,
            original,
            (Delivery::Completed, "private detail", 30),
        )?;
        fixture.record(initial, original, (Delivery::Queued, "reminder", 31))?;
        fixture.0.release("f1", "author", initial)?;
        let idle = fixture.bind("author", "idle-worker")?;
        fixture.0.release("f1", "author", idle)?;
        let failed = fixture.bind("author", "failed-worker")?;
        fixture.record(failed, original, (Delivery::Failed, "private detail", 32))?;
        fixture.0.release("f1", "author", failed)?;
        let limited = fixture.bind("author", "limited-worker")?;
        fixture.record(limited, original, (Delivery::Started, "dispatched", 33))?;
        fixture.record(limited, original, (Delivery::Limited, "private detail", 34))?;
        fixture.post("coordinator", None, true)?;
        let reply = fixture
            .0
            .ledger()
            .obligations
            .values()
            .find(|ob| ob.duty == Duty::Decide)
            .expect("reply")
            .id;
        fixture.record(limited, reply, (Delivery::Queued, "busy_append", 35))?;
        fixture.0.release("f1", "author", limited)?;
        let independent = fixture.0.assign(task("f1"))?.id;
        let last = fixture.bind("author", "final-worker")?;
        fixture.record(last, original, (Delivery::Started, "dispatched", 40))?;
        fixture.submit(original, last)?;
        fixture.verdict(original, None, true)?;
        let unreported =
            fixture.record(last, original, (Delivery::Completed, "private detail", 45))?;
        fixture.submit(reply, last)?;
        fixture.verdict(reply, None, true)?;
        fixture.submit(independent, last)?;
        fixture.verdict(independent, None, true)?;
        let late = fixture.record(initial, original, (Delivery::Failed, "private detail", 99))?;
        fixture.0.release("f1", "author", last)?;
        Ok(Seed {
            original,
            independent,
            reply,
            initial,
            failed,
            limited,
            last,
            late,
            unreported,
        })
    })
    .expect("seed");

    let path = dir.path().join("ledger.json");
    let before = dates(
        &path,
        &[
            (original, Some(10)),
            (reply, Some(34)),
            (independent, Some(37)),
        ],
        Some(unreported),
    );
    Store::query(dir.path(), |s| {
        let report = s.trace(probe(None, None))?;
        assert_eq!(
            (
                report.quality.settled,
                report.quality.clean,
                report.quality.repairs
            ),
            (2, 2, 0)
        );
        assert_eq!((report.stats.reported, report.stats.unreported), (1, 1));
        assert_eq!(
            report.stats.tokens.as_ref().expect("tokens").reasoning,
            None
        );
        let view = report.responsibility.expect("responsibility");
        assert_eq!(view.enrolled, 2);
        assert_eq!((view.counts.original, view.counts.replacement), (0, 1));
        let chain = &view.chains[0];
        assert_eq!(chain.original, original);
        assert_eq!(chain.outcome, Outcome::Replacement);
        assert_eq!(chain.binding, Some(initial));
        assert_eq!(chain.delivery.as_ref().expect("delivery").binding, last);
        assert_eq!(chain.transfers, 3);
        assert_eq!(chain.span.dispatch.as_ref().expect("dispatch").at, Some(20));
        assert_eq!(chain.span.start.as_ref().expect("start").at, Some(21));
        let decision = s
            .ledger()
            .transitions
            .iter()
            .rev()
            .find(|e| e.obligation == original)
            .unwrap();
        assert_eq!(chain.span.verdict, Some(decision.at));
        let work = &chain.obligations[0];
        assert_eq!(work.active, None);
        assert_eq!(
            work.attempts.iter().map(|a| a.binding).collect::<Vec<_>>(),
            [initial, failed, limited, last]
        );
        assert_eq!(work.attempts[0].observations[3].kind, Kind::Reminder);
        assert_eq!(work.attempts[0].observations.last().expect("late").id, late);
        assert_eq!(
            work.attempts[3]
                .observations
                .last()
                .expect("legacy time")
                .at,
            None
        );
        let decide = &view.other[0];
        assert_eq!(decide.id, reply);
        assert!(!decide.open);
        assert_eq!(decide.attempts[0].observations[0].kind, Kind::Append);
        assert_eq!(
            (decide.posts[0].actor, decide.posts[0].link),
            (Actor::Coordinator, Link::Request)
        );
        assert_eq!(view.chains[1].original, independent);
        assert_eq!(
            view.chains[1].delivery.as_ref().expect("delivery").binding,
            last
        );
        assert_eq!(view.chains[1].outcome, Outcome::Unknown);
        assert!(
            !serde_json::to_string(&view)
                .expect("JSON")
                .contains("private")
        );
        let cohort = s.trace(probe(Some(10), Some(10)))?;
        assert_eq!(cohort.stats.completed, 0);
        let cohort = cohort.responsibility.expect("cohort");
        assert_eq!(cohort.enrolled, 1);
        assert_eq!(cohort.chains[0], *chain);
        assert!(cohort.other.is_empty());
        Ok(())
    })
    .expect("projection");
    assert_eq!(fs::read(path).expect("ledger unchanged"), before);
}
