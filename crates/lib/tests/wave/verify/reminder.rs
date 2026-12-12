use super::lab::Lab;
use hanlin::board::{Block, Draft};
use hanlin::error::Outcome;
use hanlin::model::{Delivery, Duty, State, Vendor};
use hanlin::store::Store;
use hanlin::view::{Waiter, block, settled};
use tempfile::tempdir;

#[test]
fn reminder() -> Outcome<()> {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |store| {
        let mut lab = Lab(store);
        lab.open("ask")?;
        lab.open("answered")?;
        let asker = lab.bind("ask", "author", "author-ask")?;
        let answerer = lab.bind("answered", "author", "author-answer")?;
        lab.0.publish(Draft {
            formation: "ask".into(),
            author: "coordinator".into(),
            binding: None,
            key: "ask".into(),
            body: "same question".into(),
            mentions: vec!["author".into()],
            reply: true,
        })?;
        lab.0.publish(Draft {
            formation: "answered".into(),
            author: "coordinator".into(),
            binding: None,
            key: "ask".into(),
            body: "same question".into(),
            mentions: vec!["author".into()],
            reply: true,
        })?;
        lab.0.publish(Draft {
            formation: "ask".into(),
            author: "coordinator".into(),
            binding: None,
            key: "other".into(),
            body: "different question".into(),
            mentions: vec!["author".into()],
            reply: true,
        })?;
        let pending = lab.decide("ask");
        let answered = lab.decide("answered");
        let extra = lab
            .0
            .ledger()
            .obligations
            .values()
            .filter(|item| {
                item.formation == "ask" && item.duty == Duty::Decide && item.id != pending
            })
            .map(|item| item.id)
            .next()
            .expect("second reminder");
        lab.submit(answered, answerer, "already answered")?;
        let differed = lab
            .order(extra, answered, "different")
            .expect_err("subject");
        assert_eq!(differed.detail, "reminder subject differs");
        lab.0.block(Block {
            obligation: pending,
            binding: asker,
            reason: "paused".into(),
            post: None,
        })?;
        lab.watch(asker, pending, Delivery::Started)?;
        let busy = lab
            .order(pending, answered, "ask")
            .expect_err("running reminder");
        assert_eq!(busy.detail, "obligation still in flight");
        lab.watch(asker, pending, Delivery::Completed)?;
        let saved = lab.order(pending, answered, "ask")?;
        assert_eq!(lab.0.ledger().obligations[&pending].state, State::Relieved);
        assert_eq!(
            lab.0.ledger().obligations[&pending].verdict.as_deref(),
            Some("paused")
        );
        let repeated = lab.order(pending, answered, "ask")?;
        assert_eq!(repeated.id, saved.id);
        let blocked = lab.0.close("ask").expect_err("second reminder remains");
        assert_eq!(blocked.detail, "unresolved obligations block close");
        assert_eq!(lab.0.ledger().obligations[&extra].state, State::Pending);

        lab.open("again")?;
        lab.open("reply")?;
        let asker = lab.bind("again", "author", "author-again")?;
        let answerer = lab.bind("reply", "author", "author-reply")?;
        lab.0.publish(Draft {
            formation: "again".into(),
            author: "coordinator".into(),
            binding: None,
            key: "again".into(),
            body: "same question".into(),
            mentions: vec!["author".into()],
            reply: true,
        })?;
        lab.0.publish(Draft {
            formation: "reply".into(),
            author: "coordinator".into(),
            binding: None,
            key: "reply".into(),
            body: "same question".into(),
            mentions: vec!["author".into()],
            reply: true,
        })?;
        let follow = lab.decide("again");
        let answer = lab.decide("reply");
        lab.submit(answer, answerer, "already answered")?;
        lab.watch(asker, follow, Delivery::Failed)?;
        lab.0.release("again", "author", asker)?;
        let next = lab.pin("again", "author", "author-next", Vendor::Grok)?;
        lab.watch(next, follow, Delivery::Unknown)?;
        let skipped = lab.order(follow, answer, "again").expect_err("reminder");
        assert_eq!(skipped.detail, "obligation still in flight");
        assert_eq!(lab.0.ledger().obligations[&follow].state, State::Pending);
        Ok(())
    })?;
    let view = block(&Waiter {
        home: dir.path(),
        formation: "answered",
        since: 0,
        timeout: 2,
        settled: true,
    })?;
    assert!(settled(&view));
    assert!(view.unknowns.is_empty());
    Ok(())
}
