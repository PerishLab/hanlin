use super::*;
use hanlin::board::Draft;

#[test]
fn authority() {
    let dir = tempfile::tempdir().expect("temporary home");
    Store::mutate(dir.path(), |s| {
        let mut f = Fixture(s);
        f.create()?;
        let author = f.bind("author", "author-model")?;
        let scout = f.bind("scout", "scout-model")?;
        let peer = f.bind("peer", "peer-model")?;
        f.0.publish(Draft {
            formation: "work".into(),
            author: "peer".into(),
            binding: Some(peer),
            key: "hint".into(),
            body: "Read-only help".into(),
            mentions: vec!["author".into()],
            reply: false,
        })?;
        f.0.publish(Draft {
            formation: "work".into(),
            author: "author".into(),
            binding: Some(author),
            key: "survey".into(),
            body: "Check the boundary".into(),
            mentions: vec!["scout".into()],
            reply: true,
        })?;
        let research =
            f.0.ledger()
                .obligations
                .values()
                .find(|item| item.duty == Duty::Decide)
                .expect("research obligation")
                .id;
        f.submit(research, scout)?;
        for actor in [None, Some(peer), Some(scout)] {
            let mut req = change((research, scout), "survey", Proof::Submission);
            req.actor = actor;
            assert_eq!(
                f.0.evaluate(req).expect_err("unrelated actor").class,
                Class::Policy
            );
        }
        let mut req = change((research, scout), "survey", Proof::Submission);
        req.actor = Some(author);
        req.classification = Classification::Unattributed;
        req.defect = None;
        f.0.evaluate(req)?;
        let report = f.0.evaluations(Scope::default())?;
        assert_eq!(report.counts.samples, 1);
        assert_eq!(report.counts.uncertain, 1);
        assert_eq!(report.samples[0].obligation, research);
        f.0.release("work", "author", author)?;
        let successor = f.bind("author", "successor-model")?;
        for actor in [author, successor] {
            let mut req = change((research, scout), "other", Proof::Submission);
            req.actor = Some(actor);
            assert_eq!(
                f.0.evaluate(req)
                    .expect_err("stale or replacement dispatcher")
                    .class,
                Class::Policy
            );
        }
        Ok(())
    })
    .expect("research authority");
}
