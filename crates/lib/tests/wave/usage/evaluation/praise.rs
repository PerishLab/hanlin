use super::*;

#[test]
fn successor() {
    let dir = tempfile::tempdir().expect("temporary home");
    let Case {
        root,
        initial,
        next,
        started,
    } = approve(dir.path()).expect("approved repair");
    Store::mutate(dir.path(), |s| {
        let mut praise = change((root, next), "clarity", Proof::Observation(started));
        praise.classification = Classification::Praise;
        praise.defect = None;
        praise.detail = "The worker explained a concrete constraint clearly".into();
        assert_eq!(
            s.evaluate(praise)
                .expect_err("receipt belongs to predecessor")
                .class,
            Class::Input
        );
        let mut praise = change((root, initial), "clarity", Proof::Observation(started));
        praise.classification = Classification::Praise;
        praise.defect = None;
        praise.detail = "The worker explained a concrete constraint clearly".into();
        let endorsement = s.evaluate(praise)?;
        let report = s.evaluations(Scope {
            original: Some(root),
            ..Scope::default()
        })?;
        assert_eq!(report.counts.praised, 1);
        assert_eq!(report.counts.affected, 1);
        let predecessor = report
            .samples
            .iter()
            .find(|item| item.binding == Some(initial))
            .expect("initial work");
        assert!(predecessor.assessments.contains(&endorsement));
        let replacement = report
            .samples
            .iter()
            .find(|item| item.obligation == root && item.binding == Some(next))
            .expect("replacement work");
        assert!(replacement.assessments.is_empty());
        Ok(())
    })
    .expect("praise only follows the evidenced binding");
}
