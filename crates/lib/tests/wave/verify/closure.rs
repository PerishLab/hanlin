use super::lab::{Lab, OBJECT};
use hanlin::board::Submit;
use hanlin::error::{Class, Outcome};
use hanlin::model::{Delivery, Duty, State, Status};
use hanlin::store::Store;
use hanlin::view::responsibility::Outcome as Chain;
use hanlin::view::{Probe, Waiter, block, settled};
use tempfile::tempdir;

#[test]
fn closure() -> Outcome<()> {
    let dir = tempdir().expect("tempdir");
    let case = Store::mutate(dir.path(), |store| {
        let mut lab = Lab(store);
        let case = lab.stalled()?;
        let quiet = lab.0.inspect("old")?;
        assert!(!quiet.closable);
        assert!(settled(&quiet));
        assert_eq!(quiet.unknowns.len(), 1);
        let foreign = lab
            .0
            .ledger()
            .obligations
            .get(&case.substitute)
            .and_then(|item| item.against)
            .expect("substitute subject");
        let crossed = lab
            .assign("old", Duty::Verify, "review", Some(foreign))
            .expect_err("against stays in one formation");
        assert_eq!(
            crossed.detail,
            "target obligation belongs to another formation"
        );
        let early = lab
            .order(case.delivery, case.substitute, "delivery")
            .expect_err("local review still open");
        assert_eq!(early.detail, "required review still open");
        let saved = lab.order(case.review, case.substitute, "review")?;
        let again = lab.order(case.review, case.substitute, "review")?;
        assert_eq!(again.id, saved.id);
        assert_eq!(lab.0.ledger().reliefs.len(), 1);
        lab.order(case.delivery, case.substitute, "delivery")?;
        let original = &lab.0.ledger().obligations[&case.delivery];
        let local = &lab.0.ledger().obligations[&case.review];
        assert_eq!(
            (original.state, local.state),
            (State::Relieved, State::Relieved)
        );
        assert!(original.verdict.is_none() && local.verdict.is_none());
        assert_eq!(original.artifact.as_deref(), Some(OBJECT));
        assert!(original.author.is_some());
        assert_eq!(local.against, Some(case.delivery));
        assert_eq!(saved.other, "new");
        let report = lab.0.usage(Some("old"))?;
        assert_eq!(
            (
                report.quality.settled,
                report.quality.approved,
                report.quality.clean
            ),
            (0, 0, 0)
        );
        assert_eq!(report.stats.failed, 1);
        let other = lab.0.usage(Some("new"))?;
        assert_eq!((other.quality.approved, other.quality.clean), (1, 1));
        let traced = lab.0.trace(Probe {
            formation: Some("old".into()),
            ..Probe::default()
        })?;
        let text = traced.render();
        let chain = traced
            .responsibility
            .as_ref()
            .expect("responsibility")
            .chains
            .first()
            .expect("chain");
        assert_eq!(chain.outcome, Chain::Unknown);
        assert!(chain.delivery.is_none());
        assert!(text.contains("state=relieved"));
        assert!(text.contains("reason=\"checked review\""));
        assert!(text.contains("执行失败(failed)"));
        let late = lab
            .0
            .submit(Submit {
                obligation: case.review,
                binding: case.verifier,
                artifact: "late".into(),
                post: None,
            })
            .expect_err("late submit");
        assert_eq!(late.class, Class::Conflict);
        let judged = lab
            .0
            .judge(hanlin::board::Review {
                obligation: case.review,
                binding: Some(case.verifier),
                approved: true,
                detail: "forged".into(),
                repair: None,
            })
            .expect_err("late judge");
        assert_eq!(judged.detail, "obligation already settled");
        lab.0.close("old")?;
        Ok(case)
    })?;
    let loaded = Store::read(dir.path())?;
    assert_eq!(loaded.ledger().reliefs.len(), 2);
    assert_eq!(loaded.ledger().formations["old"].status, Status::Closed);
    assert!(
        loaded
            .ledger()
            .observations
            .iter()
            .any(|item| item.delivery == Delivery::Failed)
    );
    let closed = Store::mutate(dir.path(), |store| {
        Lab(store).order(case.review, case.substitute, "review")
    })
    .expect_err("closed formation");
    assert!(closed.detail.contains("formation is closed"));
    let view = block(&Waiter {
        home: dir.path(),
        formation: "old",
        since: 0,
        timeout: 2,
        settled: true,
    })?;
    assert!(settled(&view));
    assert!(view.unknowns.is_empty());
    Ok(())
}
