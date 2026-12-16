use super::super::{obs, task, tokens};
use super::{Fixture, dates, probe};
use hanlin::board::{Review, Task};
use hanlin::error::Outcome;
use hanlin::model::{Continuation, Delivery, Duty, State};
use hanlin::store::Store;
use hanlin::view::{Card, evaluation::Scope};
use serde_json::{Value, json};
use std::fs;

struct Trial {
    original: u64,
    next: u64,
    old: u64,
    new: u64,
}

fn continuation(fixture: &mut Fixture<'_>, predecessor: u64, reason: &str) -> Outcome<u64> {
    fixture
        .0
        .continuation(
            task("f1"),
            None,
            Continuation {
                predecessor,
                reason: reason.into(),
            },
        )
        .map(|ob| ob.id)
}

pub(super) fn review(
    fixture: &mut Fixture<'_>,
    target: u64,
    detail: &str,
    approve: bool,
) -> Outcome<u64> {
    let reviewer = fixture
        .0
        .inspect("f1")?
        .seats
        .into_iter()
        .find(|slot| slot.seat == "verifier")
        .unwrap()
        .active
        .unwrap()
        .id;
    let verify = fixture.0.assign(Task {
        duty: Duty::Verify,
        seat: "verifier".into(),
        against: Some(target),
        ..task("f1")
    })?;
    fixture.0.judge(Review {
        obligation: verify.id,
        binding: Some(reviewer),
        approved: approve,
        detail: detail.into(),
        repair: (!approve).then(|| "author".into()),
    })?;
    Ok(verify.id)
}

#[test]
fn correction() -> Outcome<()> {
    let home = tempfile::tempdir().unwrap();
    let Trial {
        original,
        next,
        old,
        new,
    } = Store::mutate(home.path(), |s| {
        let mut f = Fixture(s);
        f.fixture()?;
        let old = f.bind("author", "first")?;
        f.bind("verifier", "review")?;
        let original = f.0.assign(task("f1"))?.id;
        f.submit(original, old)?;
        let first = review(&mut f, original, "initial approval", true)?;
        f.0.revoke("f1", "author")?;
        let new = f.bind("author", "correction")?;
        let next = continuation(&mut f, original, "fix callback boundary")?;
        assert!(continuation(&mut f, original, "branch").is_err());
        let pending = f.0.chain(probe(None, None), original)?;
        let chain = &pending.responsibility.unwrap().chains[0];
        assert_eq!(chain.initial, Some(State::Approved));
        assert_eq!(chain.last, None);
        assert_eq!(chain.pending, vec![next]);
        assert!(chain.continuations[0].correction);
        f.submit(next, new)?;
        let second = review(&mut f, next, "correction approval", true)?;
        assert_eq!(f.0.ledger().obligations[&second].against, Some(next));
        assert_eq!(
            f.0.ledger().obligations[&first].verdict.as_deref(),
            Some("initial approval")
        );
        assert_eq!(f.0.ledger().obligations[&original].author, Some(old));
        assert_eq!(
            f.0.ledger().obligations[&original].artifact.as_deref(),
            Some("private artifact")
        );
        assert_eq!(
            f.0.ledger().obligations[&next]
                .continuation
                .as_ref()
                .unwrap()
                .reason,
            "fix callback boundary"
        );
        f.0.observe(obs(
            old,
            Some(original),
            Delivery::Completed,
            Some(tokens(10, 4, 14)),
        ))?;
        f.0.observe(obs(new, Some(next), Delivery::Completed, None))?;
        let unrelated = f.0.assign(task("f1"))?;
        f.0.observe(obs(
            new,
            Some(unrelated.id),
            Delivery::Completed,
            Some(tokens(900, 900, 1800)),
        ))?;
        Ok(Trial {
            original,
            next,
            old,
            new,
        })
    })?;
    let ledger = home.path().join("ledger.json");
    dates(&ledger, &[(original, Some(10)), (next, Some(20))], None);
    let mut snapshot: Value = serde_json::from_slice(&fs::read(&ledger).unwrap()).unwrap();
    let receipts = snapshot["observations"].as_array_mut().unwrap();
    receipts.push(receipts[0].clone());
    let before = serde_json::to_vec(&snapshot).unwrap();
    fs::write(&ledger, &before).unwrap();
    let mut scope = probe(Some(10), Some(10));
    let rates = home.path().join("sample.toml");
    fs::write(
        &rates,
        "[rates.\"agy:*\"]\ncurrency = \"USD\"\ninput = 2\noutput = 3\n",
    )
    .unwrap();
    scope.card = Card::open(home.path(), Some(&rates))?;
    Store::query(home.path(), |s| {
        let report = json!(s.chain(scope, original)?);
        assert_eq!(report["completed"], 2);
        assert_eq!(report["reported"], 1);
        assert_eq!(report["unreported"], 1);
        assert_eq!(report["tokens"]["input"], 10);
        assert_eq!(report["tokens"]["cache_write"], Value::Null);
        assert_eq!(report["by_binding"][old.to_string()]["completed"], 1);
        assert_eq!(report["by_binding"][new.to_string()]["unreported"], 1);
        assert_eq!(report["deliveries"]["first_pass"], 1);
        assert_eq!(report["deliveries"]["settled"], 1);
        let chain = &report["responsibility"]["chains"][0];
        assert_eq!(chain["final_result"], "approved");
        assert_eq!(chain["delivery"]["binding"], new);
        assert_eq!(report["by_tier"][0]["billing"], "priced");
        assert_eq!(report["by_tier"][0]["cost"], Value::Null);
        Ok(())
    })?;
    assert_eq!(fs::read(&ledger).unwrap(), before);
    Ok(())
}

#[test]
fn recovery() -> Outcome<()> {
    let home = tempfile::tempdir().unwrap();
    Store::mutate(home.path(), |s| {
        let mut f = Fixture(s);
        f.fixture()?;
        let author = f.bind("author", "initial")?;
        f.bind("verifier", "review")?;
        let original = f.0.assign(task("f1"))?.id;
        f.submit(original, author)?;
        let first = review(&mut f, original, "first rejection", false)?;
        assert!(continuation(&mut f, original, "premature").is_err());
        let repair =
            f.0.ledger()
                .obligations
                .values()
                .find(|ob| ob.against == Some(first) && ob.duty == Duty::Repair)
                .unwrap()
                .id;
        f.submit(repair, author)?;
        let second = review(&mut f, repair, "repair rejection", false)?;
        let resumed = continuation(&mut f, original, "continue after rejected repair")?;
        assert_eq!(
            f.0.ledger().obligations[&resumed]
                .continuation
                .as_ref()
                .unwrap()
                .predecessor,
            repair
        );
        assert!(
            f.0.assign(Task {
                against: Some(repair),
                duty: Duty::Repair,
                ..task("f1")
            })
            .is_err()
        );
        f.submit(resumed, author)?;
        let third = review(&mut f, resumed, "resumed approval", true)?;
        let fixed = continuation(&mut f, resumed, "follow-up correction")?;
        f.submit(fixed, author)?;
        let fourth = review(&mut f, fixed, "correction approval", true)?;
        let result = json!(f.0.chain(probe(None, None), original)?);
        let chain = &result["responsibility"]["chains"][0];
        assert_eq!(chain["first_result"], "rejected");
        assert_eq!(chain["final_result"], "approved");
        assert_eq!(chain["delivery"]["obligation"], fixed);
        assert_eq!(
            chain["routine_reviews"],
            json!([first, second, third, fourth])
        );
        assert_eq!(
            chain["continuations"],
            json!([
                {"obligation": resumed, "predecessor": repair, "correction": false},
                {"obligation": fixed, "predecessor": resumed, "correction": true},
            ])
        );
        assert_eq!(result["deliveries"]["settled"], 1);
        assert_eq!(result["deliveries"]["first_pass"], 0);
        assert_eq!(result["deliveries"]["repairs"], 1);
        let evaluation = f.0.evaluations(Scope {
            original: Some(original),
            ..Scope::default()
        })?;
        assert_eq!(evaluation.enrolled, 1);
        assert_eq!(evaluation.samples.len(), 8);
        assert_eq!(
            f.0.ledger().obligations[&second].verdict.as_deref(),
            Some("repair rejection")
        );
        Ok(())
    })
}

#[test]
fn branches() -> Outcome<()> {
    let home = tempfile::tempdir().unwrap();
    Store::mutate(home.path(), |s| {
        let mut f = Fixture(s);
        f.fixture()?;
        let author = f.bind("author", "first")?;
        f.bind("verifier", "review")?;
        let original = f.0.assign(task("f1"))?.id;
        f.submit(original, author)?;
        f.verdict(original, None, false)?;
        for detail in ["alternative A", "alternative B"] {
            let repair = f.0.assign(Task {
                duty: Duty::Repair,
                against: Some(original),
                ..task("f1")
            })?;
            f.submit(repair.id, author)?;
            review(&mut f, repair.id, detail, true)?;
        }
        let before = f.0.ledger().obligations.len();
        let err = continuation(&mut f, original, "ambiguous source").unwrap_err();
        assert!(err.to_string().contains("unique result"));
        assert_eq!(f.0.ledger().obligations.len(), before);
        Ok(())
    })
}
