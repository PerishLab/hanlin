use super::lab::{Lab, OBJECT, SCOPE};
use hanlin::board::Review;
use hanlin::error::Outcome;
use hanlin::material::Edition;
use hanlin::model::{Delivery, Duty, State, Vendor};
use hanlin::store::Store;
use tempfile::tempdir;

#[test]
fn object() -> Outcome<()> {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |store| {
        let mut lab = Lab(store);
        let case = lab.stalled()?;
        lab.open("narrow")?;
        let author = lab.bind("narrow", "author", "author-narrow")?;
        let verifier = lab.bind("narrow", "verifier", "verifier-narrow")?;
        let item = lab.assign("narrow", Duty::Implement, SCOPE, None)?;
        lab.submit(item, author, OBJECT)?;
        let proof = lab.assign("narrow", Duty::Verify, "spelling", Some(item))?;
        lab.0.judge(Review {
            obligation: proof,
            binding: Some(verifier),
            approved: true,
            detail: "narrow".into(),
            repair: None,
        })?;
        let narrow = lab.order(case.review, proof, "narrow").expect_err("scope");
        assert_eq!(narrow.detail, "work scope differs");
        assert_eq!(
            lab.0.ledger().obligations[&case.review].state,
            State::Pending
        );
        assert!(
            lab.0
                .ledger()
                .observations
                .iter()
                .any(|item| item.delivery == Delivery::Failed)
        );

        lab.open("unclear")?;
        let author = lab.bind("unclear", "author", "author-unclear")?;
        let verifier = lab.bind("unclear", "verifier", "verifier-unclear")?;
        let item = lab.assign("unclear", Duty::Implement, SCOPE, None)?;
        lab.submit(item, author, OBJECT)?;
        let review = lab.assign("unclear", Duty::Verify, "review", Some(item))?;
        lab.watch(verifier, review, Delivery::Unknown)?;
        lab.0.stale("unclear", "verifier", verifier)?;
        let unclear = lab
            .order(review, case.substitute, "unclear")
            .expect_err("unknown");
        assert_eq!(unclear.detail, "obligation is not a failed review");
        assert_eq!(lab.0.ledger().obligations[&review].state, State::Pending);

        let failed = sample(
            &mut lab,
            Sample {
                form: "body",
                artifact: "[[material:tree]]",
                body: "alpha",
                fail: true,
            },
        )?;
        let other = sample(
            &mut lab,
            Sample {
                form: "copy",
                artifact: "[[material:tree]]",
                body: "beta",
                fail: false,
            },
        )?;
        let differed = lab.order(failed, other, "body").expect_err("body");
        assert_eq!(differed.detail, "tested object differs");
        let matched = sample(
            &mut lab,
            Sample {
                form: "same",
                artifact: "[[material:tree]]",
                body: "alpha",
                fail: false,
            },
        )?;
        lab.order(failed, matched, "same")?;
        assert_eq!(lab.0.ledger().obligations[&failed].state, State::Relieved);
        assert!(
            lab.0
                .ledger()
                .observations
                .iter()
                .any(|item| item.obligation == Some(failed) && item.delivery == Delivery::Failed)
        );

        let path = sample(
            &mut lab,
            Sample {
                form: "route",
                artifact: "src/tree.rs",
                body: "",
                fail: true,
            },
        )?;
        let alias = sample(
            &mut lab,
            Sample {
                form: "alias",
                artifact: "src/tree.rs",
                body: "",
                fail: false,
            },
        )?;
        let missing = lab.order(path, alias, "path").expect_err("path");
        assert_eq!(missing.detail, "tested object missing");
        assert_eq!(lab.0.ledger().obligations[&path].state, State::Pending);
        Ok(())
    })?;
    Ok(())
}

#[test]
fn retry() -> Outcome<()> {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |store| {
        let mut lab = Lab(store);
        let case = lab.stalled()?;
        lab.watch(case.verifier, case.review, Delivery::Started)?;
        lab.watch(case.verifier, case.review, Delivery::Unknown)?;
        lab.0.stale("old", "verifier", case.verifier)?;
        let hidden = lab
            .order(case.review, case.substitute, "hidden")
            .expect_err("latest");
        assert_eq!(hidden.detail, "obligation is not a failed review");
        assert_eq!(
            lab.0.ledger().obligations[&case.review].state,
            State::Pending
        );
        assert!(lab.0.ledger().observations.iter().any(|item| {
            item.obligation == Some(case.review) && item.delivery == Delivery::Failed
        }));

        lab.open("moved")?;
        let author = lab.bind("moved", "author", "author-moved")?;
        let previous = lab.bind("moved", "verifier", "verifier-moved")?;
        let item = lab.assign("moved", Duty::Implement, SCOPE, None)?;
        lab.submit(item, author, OBJECT)?;
        let review = lab.assign("moved", Duty::Verify, "review", Some(item))?;
        lab.watch(previous, review, Delivery::Failed)?;
        lab.0.release("moved", "verifier", previous)?;
        let next = lab.pin("moved", "verifier", "verifier-next", Vendor::Grok)?;
        lab.watch(next, review, Delivery::Unknown)?;
        let replaced = lab
            .order(review, case.substitute, "moved")
            .expect_err("replaced");
        assert_eq!(replaced.detail, "obligation is not a failed review");
        lab.watch(next, review, Delivery::Started)?;
        let live = lab
            .order(review, case.substitute, "moved")
            .expect_err("flight");
        assert_eq!(live.detail, "obligation still in flight");
        assert_eq!(lab.0.ledger().obligations[&review].state, State::Pending);
        Ok(())
    })?;
    Ok(())
}

struct Sample {
    form: &'static str,
    artifact: &'static str,
    body: &'static str,
    fail: bool,
}

#[test]
fn wording() -> Outcome<()> {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |store| {
        let mut lab = Lab(store);
        let failed = quoted(&mut lab, "wide", "full workspace", true)?;
        let narrow = quoted(&mut lab, "spell", "spelling only", false)?;
        let differed = lab.order(failed, narrow, "wording").expect_err("scope");
        assert_eq!(differed.detail, "work scope differs");
        let matched = quoted(&mut lab, "again", "full workspace", false)?;
        lab.order(failed, matched, "again")?;
        assert_eq!(lab.0.ledger().obligations[&failed].state, State::Relieved);
        Ok(())
    })?;
    Ok(())
}

fn quoted(lab: &mut Lab, form: &str, body: &str, fail: bool) -> Outcome<u64> {
    lab.open(form)?;
    lab.0.revise(Edition {
        formation: form.into(),
        author: "coordinator".into(),
        binding: None,
        name: "evidence".into(),
        base: None,
        body: body.into(),
    })?;
    let author = lab.bind(form, "author", &format!("author-{form}"))?;
    let verifier = lab.bind(form, "verifier", &format!("verifier-{form}"))?;
    let item = lab.assign(form, Duty::Implement, SCOPE, None)?;
    lab.submit(item, author, OBJECT)?;
    let review = lab.assign(
        form,
        Duty::Verify,
        "review per [[material:evidence@1]]",
        Some(item),
    )?;
    if fail {
        lab.watch(verifier, review, Delivery::Failed)?;
        return Ok(review);
    }
    lab.0.judge(Review {
        obligation: review,
        binding: Some(verifier),
        approved: true,
        detail: "matched".into(),
        repair: None,
    })?;
    Ok(review)
}

fn sample(lab: &mut Lab, sample: Sample) -> Outcome<u64> {
    lab.open(sample.form)?;
    if !sample.body.is_empty() {
        lab.0.revise(Edition {
            formation: sample.form.into(),
            author: "coordinator".into(),
            binding: None,
            name: "tree".into(),
            base: None,
            body: sample.body.into(),
        })?;
    }
    let author = lab.bind(sample.form, "author", &format!("author-{}", sample.form))?;
    let verifier = lab.bind(
        sample.form,
        "verifier",
        &format!("verifier-{}", sample.form),
    )?;
    let item = lab.assign(sample.form, Duty::Implement, SCOPE, None)?;
    lab.submit(item, author, sample.artifact)?;
    let review = lab.assign(sample.form, Duty::Verify, "review", Some(item))?;
    if sample.fail {
        lab.watch(verifier, review, Delivery::Failed)?;
        return Ok(review);
    }
    lab.0.judge(Review {
        obligation: review,
        binding: Some(verifier),
        approved: true,
        detail: "matched".into(),
        repair: None,
    })?;
    Ok(review)
}
