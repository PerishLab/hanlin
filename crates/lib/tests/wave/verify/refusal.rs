use super::lab::{Lab, OBJECT, SCOPE};
use hanlin::board::Review;
use hanlin::error::Outcome;
use hanlin::model::{Duty, Vendor};
use hanlin::store::Store;
use tempfile::tempdir;

#[test]
fn refusal() -> Outcome<()> {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |store| {
        let mut lab = Lab(store);
        let case = lab.stalled()?;
        lab.open("weak")?;
        let same = lab.approve("weak", "author-weak", "author-old")?;
        let matched = lab
            .order(case.review, same, "same")
            .expect_err("same author");
        assert_eq!(
            matched.detail,
            "substitute verifier matches artifact author"
        );
        lab.open("object")?;
        let author = lab.bind("object", "author", "author-object")?;
        let verifier = lab.bind("object", "verifier", "verifier-object")?;
        let item = lab.assign("object", Duty::Implement, SCOPE, None)?;
        lab.submit(item, author, "object-other")?;
        let proof = lab.assign("object", Duty::Verify, "review", Some(item))?;
        lab.0.judge(Review {
            obligation: proof,
            binding: Some(verifier),
            approved: true,
            detail: "different object".into(),
            repair: None,
        })?;
        let differed = lab.order(case.review, proof, "object").expect_err("object");
        assert_eq!(differed.detail, "tested object differs");
        lab.open("scope")?;
        let author = lab.bind("scope", "author", "author-scope")?;
        let verifier = lab.bind("scope", "verifier", "verifier-scope")?;
        let item = lab.assign("scope", Duty::Implement, "other-scope", None)?;
        lab.submit(item, author, OBJECT)?;
        let proof = lab.assign("scope", Duty::Verify, "review", Some(item))?;
        lab.0.judge(Review {
            obligation: proof,
            binding: Some(verifier),
            approved: true,
            detail: "different scope".into(),
            repair: None,
        })?;
        let scope = lab.order(case.review, proof, "scope").expect_err("scope");
        assert_eq!(scope.detail, "work scope differs");
        lab.0.setdistinct("old", true)?;
        let lineage = lab
            .order(case.review, case.substitute, "lineage")
            .expect_err("same lineage");
        assert_eq!(lineage.detail, "verifier lineage matches artifact author");
        lab.open("far")?;
        let author = lab.bind("far", "author", "author-far")?;
        let verifier = lab.pin("far", "verifier", "verifier-far", Vendor::Grok)?;
        let item = lab.assign("far", Duty::Implement, SCOPE, None)?;
        lab.submit(item, author, OBJECT)?;
        let proof = lab.assign("far", Duty::Verify, "review", Some(item))?;
        lab.0.judge(Review {
            obligation: proof,
            binding: Some(verifier),
            approved: true,
            detail: "other lineage".into(),
            repair: None,
        })?;
        lab.order(case.review, proof, "distinct")?;
        let conflict = lab
            .order(case.review, case.substitute, "distinct")
            .expect_err("key reuse");
        assert_eq!(conflict.detail, "relief key already used");
        let missing = lab
            .order(case.delivery, case.substitute, "delivery")
            .expect_err("same lineage");
        assert_eq!(missing.detail, "verifier lineage matches artifact author");
        lab.order(case.delivery, proof, "delivery")?;
        Ok(())
    })?;
    Ok(())
}
