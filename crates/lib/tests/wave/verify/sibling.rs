use super::lab::{Lab, OBJECT, SCOPE};
use hanlin::error::Outcome;
use hanlin::model::{Delivery, Duty, State};
use hanlin::store::Store;
use tempfile::tempdir;

#[test]
fn sibling() -> Outcome<()> {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |store| {
        let mut lab = Lab(store);
        let case = lab.stalled()?;
        let pending = lab.assign("old", Duty::Implement, "other", None)?;
        lab.order(case.review, case.substitute, "review")?;
        lab.order(case.delivery, case.substitute, "delivery")?;
        let blocked = lab.0.close("old").expect_err("sibling remains");
        assert_eq!(blocked.detail, "unresolved obligations block close");
        assert_eq!(lab.0.ledger().obligations[&pending].state, State::Pending);
        lab.open("live")?;
        let author = lab.bind("live", "author", "author-live")?;
        let verifier = lab.bind("live", "verifier", "verifier-live")?;
        let item = lab.assign("live", Duty::Implement, SCOPE, None)?;
        lab.submit(item, author, OBJECT)?;
        let review = lab.assign("live", Duty::Verify, "review", Some(item))?;
        lab.watch(verifier, review, Delivery::Started)?;
        let busy = lab
            .order(review, case.substitute, "live")
            .expect_err("running review");
        assert_eq!(busy.detail, "obligation still in flight");
        let skipped = lab
            .order(item, case.substitute, "skip")
            .expect_err("healthy review missing relief");
        assert_eq!(skipped.detail, "required review still open");
        Ok(())
    })?;
    Ok(())
}
