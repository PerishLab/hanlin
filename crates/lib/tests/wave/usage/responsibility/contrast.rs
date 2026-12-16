use super::{Fixture, dates, probe, task};
use hanlin::board::Block;
use hanlin::model::{Delivery, Duty};
use hanlin::store::Store;
use hanlin::view::responsibility::{Actor, Outcome};
use tempfile::tempdir;

struct Seed {
    original: u64,
    review: u64,
    assistant: u64,
    blocked: u64,
    rejected: u64,
    unknown: u64,
    other: u64,
    resumed: u64,
    author: u64,
}

#[test]
fn contrast() {
    let dir = tempdir().expect("home");
    let Seed {
        original,
        review,
        assistant,
        blocked,
        rejected,
        unknown,
        other,
        resumed,
        author,
    } = Store::mutate(dir.path(), |s| {
        let mut fixture = Fixture(s);
        fixture.fixture()?;
        let author = fixture.bind("author", "author-worker")?;
        let reviewer = fixture.bind("verifier", "review-worker")?;
        let worker = fixture.bind("help", "help-worker")?;
        let original = fixture.0.assign(task("f1"))?.id;
        fixture.record(author, original, (Delivery::Started, "dispatched", 12))?;
        fixture.0.block(Block {
            obligation: original,
            binding: author,
            reason: "private block".into(),
            post: None,
        })?;
        let resumed = fixture.post("coordinator", None, false)?;
        let mut help = task("f1");
        help.seat = "help".into();
        help.against = Some(original);
        let assistant = fixture.0.assign(help)?.id;
        fixture.submit(assistant, worker)?;
        fixture.submit(original, author)?;
        fixture.verdict(assistant, None, true)?;
        let mut verify = task("f1");
        verify.seat = "verifier".into();
        verify.duty = Duty::Verify;
        verify.against = Some(original);
        let review = fixture.0.assign(verify)?.id;
        fixture.verdict(review, Some(reviewer), true)?;
        let blocked = fixture.0.assign(task("f1"))?.id;
        fixture.record(author, blocked, (Delivery::Failed, "private detail", 21))?;
        fixture.0.block(Block {
            obligation: blocked,
            binding: author,
            reason: "private hold".into(),
            post: None,
        })?;
        let rejected = fixture.0.assign(task("f1"))?.id;
        fixture.verdict(rejected, None, false)?;
        let unknown = fixture.0.assign(task("f1"))?.id;
        fixture.verdict(unknown, None, true)?;
        fixture.post("coordinator", None, true)?;
        let other = fixture
            .0
            .ledger()
            .obligations
            .values()
            .find(|ob| ob.duty == Duty::Decide)
            .expect("reply")
            .id;
        fixture.0.revoke("f1", "author")?;
        Ok(Seed {
            original,
            review,
            assistant,
            blocked,
            rejected,
            unknown,
            other,
            resumed,
            author,
        })
    })
    .expect("seed");

    dates(
        &dir.path().join("ledger.json"),
        &[
            (original, Some(10)),
            (review, Some(50)),
            (assistant, Some(15)),
            (blocked, Some(20)),
            (rejected, Some(25)),
            (unknown, None),
            (other, Some(24)),
        ],
        None,
    );
    Store::query(dir.path(), |s| {
        let view = s
            .trace(probe(Some(10), Some(25)))?
            .responsibility
            .expect("view");
        assert_eq!(view.enrolled, 3);
        assert_eq!(view.counts.original, 1);
        assert_eq!(view.counts.failed, 1);
        assert_eq!(view.counts.unsettled, 1);
        assert_eq!(view.undated, [unknown]);
        let chain = &view.chains[0];
        assert_eq!(chain.delivery.as_ref().expect("delivery").binding, author);
        assert_eq!(chain.assistants, [assistant]);
        assert_eq!(chain.actions.resumes, [resumed]);
        assert_eq!(chain.actions.correction, None);
        assert_eq!(chain.reviews, [review]);
        assert_eq!(chain.span.bound, Some(50));
        assert_eq!(chain.span.source, Some(review));
        assert_eq!(chain.span.elapsed, Some(40));
        let decision = s
            .ledger()
            .transitions
            .iter()
            .find(|e| e.obligation == review)
            .unwrap();
        assert_eq!(chain.span.verdict, Some(decision.at));
        let pending = &view.chains[1];
        assert_eq!(pending.original, blocked);
        assert_eq!(pending.outcome, Outcome::Unsettled);
        assert!(pending.span.bound.is_none());
        let reply = &view.other[0];
        assert_eq!(reply.id, other);
        assert!(reply.open);
        assert_eq!(reply.active, None);
        assert_eq!(reply.posts[0].actor, Actor::Coordinator);
        let all = s.trace(probe(None, None))?.responsibility.expect("all");
        assert_eq!(all.chains[3].outcome, Outcome::Unknown);
        assert!(all.chains[3].delivery.is_none());
        Ok(())
    })
    .expect("contrast");
}
