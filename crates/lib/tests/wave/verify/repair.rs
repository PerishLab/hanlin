use super::lab::{Lab, OBJECT, SCOPE};
use hanlin::board::{Draft, Review, Task};
use hanlin::daemon::promote as lift;
use hanlin::error::Outcome;
use hanlin::material::Edition;
use hanlin::model::{Delivery, Duty, State, Vendor};
use hanlin::store::Store;
use tempfile::tempdir;

#[test]
fn vacant() -> Outcome<()> {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |store| {
        let mut lab = Lab(store);
        let pending = remind(&mut lab, "ask", "Question about X")?;
        let answer = remind(&mut lab, "reply", "Question about X")?;
        let author = seat(&lab, "ask");
        let substitute = seat(&lab, "reply");
        lab.submit(answer, substitute, "Confirmed")?;
        lab.watch(author, pending, Delivery::Unknown)?;
        lab.0.release("ask", "author", author)?;
        let released = lab.order(pending, answer, "released").expect_err("release");
        assert_eq!(released.detail, "obligation still in flight");
        let again = remind(&mut lab, "gone", "Question about X")?;
        let holder = seat(&lab, "gone");
        lab.watch(holder, again, Delivery::Unknown)?;
        lab.0.revoke("gone", "author")?;
        let revoked = lab.order(again, answer, "revoked").expect_err("revoke");
        assert_eq!(revoked.detail, "obligation still in flight");
        assert_eq!(lab.0.ledger().obligations[&pending].state, State::Pending);
        Ok(())
    })?;
    Ok(())
}

#[test]
fn notice() -> Outcome<()> {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |store| {
        let mut lab = Lab(store);
        let pending = remind(&mut lab, "source", "Is the candidate ready?")?;
        lab.open("fabricated")?;
        let author = lab.bind("fabricated", "author", "author-fabricated")?;
        lab.bind("fabricated", "verifier", "verifier-fabricated")?;
        let post = lab.0.publish(Draft {
            formation: "fabricated".into(),
            author: "coordinator".into(),
            binding: None,
            key: "ask".into(),
            body: "Is the candidate ready?".into(),
            mentions: vec!["verifier".into()],
            reply: true,
        })?;
        let forged = lab.0.assign(Task {
            formation: "fabricated".into(),
            seat: "author".into(),
            duty: Duty::Decide,
            summary: format!(
                "Reply to post #{} from somebody: Is the candidate ready?",
                post.sequence + 500
            ),
            post: None,
            artifact: None,
            against: None,
        })?;
        lab.submit(forged.id, author, "Generic answer from a seat never asked")?;
        let answer = remind(&mut lab, "noted", "Is the candidate ready?")?;
        lab.submit(answer, seat(&lab, "noted"), "yes")?;
        let stolen = lab.order(pending, forged.id, "stolen").expect_err("post");
        assert_eq!(stolen.detail, "reminder evidence missing");
        lab.write("left", "Question about candidate A")?;
        lab.write("right", "Question about candidate B")?;
        let left = remind(&mut lab, "left", "Please answer [[material:evidence@1]]")?;
        let right = remind(&mut lab, "right", "Please answer [[material:evidence@1]]")?;
        lab.submit(right, seat(&lab, "right"), "Candidate B is ready")?;
        let differed = lab.order(left, right, "cited").expect_err("material");
        assert_eq!(differed.detail, "reminder subject differs");
        assert_eq!(lab.0.ledger().obligations[&pending].state, State::Pending);
        Ok(())
    })?;
    Ok(())
}

#[test]
fn trees() -> Outcome<()> {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |store| {
        let mut lab = Lab(store);
        let failed = shown(&mut lab, "old", OBJECT, true)?;
        let approved = shown(&mut lab, "new", "tree-b", false)?;
        let wrong = lab.order(failed, approved, "shown").expect_err("artifact");
        assert_eq!(wrong.detail, "tested object differs");
        let original = edition(&mut lab, "alpha", "tree-a", true)?;
        let other = edition(&mut lab, "beta", "tree-b", false)?;
        let before = lab.order(original, other, "before").expect_err("bodies");
        assert_eq!(before.detail, "tested object differs");
        lab.0.revise(Edition {
            formation: "beta".into(),
            author: "coordinator".into(),
            binding: None,
            name: "evidence".into(),
            base: Some(1),
            body: "tree-a".into(),
        })?;
        let after = lab.order(original, other, "after").expect_err("revised");
        assert_eq!(after.detail, "tested object missing");
        assert_eq!(lab.0.ledger().obligations[&original].state, State::Pending);
        Ok(())
    })?;
    Ok(())
}

#[test]
fn promoted() -> Outcome<()> {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |store| {
        let mut lab = Lab(store);
        let mut reviews = Vec::new();
        for form in ["old", "new"] {
            lab.open(form)?;
            let author = lab.bind(form, "author", &format!("{form}-author"))?;
            let verifier = lab.pin(form, "verifier", &format!("{form}-verifier"), Vendor::Grok)?;
            let delivery = lab.assign(form, Duty::Implement, "same scope", None)?;
            lab.submit(delivery, author, OBJECT)?;
            lift(lab.0, form)?;
            let review = lab
                .0
                .ledger()
                .obligations
                .values()
                .find(|ob| ob.against == Some(delivery) && ob.duty == Duty::Verify)
                .expect("promoted review")
                .id;
            reviews.push((review, verifier));
        }
        lab.watch(reviews[0].1, reviews[0].0, Delivery::Failed)?;
        lab.0.judge(Review {
            obligation: reviews[1].0,
            binding: Some(reviews[1].1),
            approved: true,
            detail: "reviewed agreed candidate".into(),
            repair: None,
        })?;
        lab.order(reviews[0].0, reviews[1].0, "promoted")?;
        assert_eq!(
            lab.0.ledger().obligations[&reviews[0].0].state,
            State::Relieved
        );
        Ok(())
    })?;
    Ok(())
}

#[test]
fn paired() -> Outcome<()> {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |store| {
        let mut lab = Lab(store);
        let failed = shown(&mut lab, "both-old", "tree-b", true)?;
        let approved = shown(&mut lab, "both-new", "tree-b", false)?;
        let wrong = lab.order(failed, approved, "both").expect_err("both");
        assert_eq!(wrong.detail, "tested object differs");
        let left = shown(&mut lab, "match-old", OBJECT, true)?;
        let right = shown(&mut lab, "match-new", OBJECT, false)?;
        lab.order(left, right, "match")?;
        let parent = lab.0.ledger().obligations[&left].against.expect("parent");
        let foreign = shown(&mut lab, "foreign", "tree-b", false)?;
        let closed = lab.order(parent, foreign, "foreign").expect_err("delivery");
        assert_eq!(closed.detail, "tested object differs");
        lab.order(parent, right, "delivery")?;
        assert_eq!(lab.0.ledger().obligations[&parent].state, State::Relieved);
        lab.write("float-old", "tree-a")?;
        lab.write("float-new", "tree-a")?;
        let pending = remind(&mut lab, "float-old", "Please answer [[material:evidence]]")?;
        let answer = remind(&mut lab, "float-new", "Please answer [[material:evidence]]")?;
        lab.submit(answer, seat(&lab, "float-new"), "ready")?;
        lab.order(pending, answer, "float")?;
        lab.write("drift-old", "tree-a")?;
        lab.write("drift-new", "tree-b")?;
        let asked = remind(&mut lab, "drift-old", "Please answer [[material:evidence]]")?;
        let replied = remind(&mut lab, "drift-new", "Please answer [[material:evidence]]")?;
        lab.submit(replied, seat(&lab, "drift-new"), "ready")?;
        lab.0.revise(Edition {
            formation: "drift-new".into(),
            author: "coordinator".into(),
            binding: None,
            name: "evidence".into(),
            base: Some(1),
            body: "tree-a".into(),
        })?;
        let drifted = lab.order(asked, replied, "drift").expect_err("revised");
        assert_eq!(drifted.detail, "reminder evidence missing");
        lab.write("pin-old", "release-")?;
        lab.write("pin-new", "release-")?;
        let same = remind(
            &mut lab,
            "pin-old",
            "Can [[material:evidence@1]]A replace B?",
        )?;
        let noted = remind(
            &mut lab,
            "pin-new",
            "Can [[material:evidence@1]]A replace B?",
        )?;
        lab.submit(noted, seat(&lab, "pin-new"), "Matched.")?;
        lab.0.revise(Edition {
            formation: "pin-new".into(),
            author: "coordinator".into(),
            binding: None,
            name: "evidence".into(),
            base: Some(1),
            body: "BETA".into(),
        })?;
        lab.order(same, noted, "pinned")?;
        lab.write("pin-shift", "release-")?;
        let shifted = remind(
            &mut lab,
            "pin-shift",
            "Can A replace [[material:evidence@1]]B?",
        )?;
        let moved = lab.order(shifted, noted, "shifted").expect_err("position");
        assert_eq!(moved.detail, "reminder subject differs");
        Ok(())
    })?;
    Ok(())
}

fn remind(lab: &mut Lab, form: &str, body: &str) -> Outcome<u64> {
    lab.open(form)?;
    lab.bind(form, "author", &format!("author-{form}"))?;
    lab.0.publish(Draft {
        formation: form.into(),
        author: "coordinator".into(),
        binding: None,
        key: form.into(),
        body: body.into(),
        mentions: vec!["author".into()],
        reply: true,
    })?;
    Ok(lab.decide(form))
}

trait Note {
    fn write(&mut self, form: &str, body: &str) -> Outcome<()>;
}

impl Note for Lab<'_> {
    fn write(&mut self, form: &str, body: &str) -> Outcome<()> {
        self.open(form)?;
        self.0.revise(Edition {
            formation: form.into(),
            author: "coordinator".into(),
            binding: None,
            name: "evidence".into(),
            base: None,
            body: body.into(),
        })?;
        Ok(())
    }
}

fn shown(lab: &mut Lab, form: &str, target: &str, fail: bool) -> Outcome<u64> {
    lab.open(form)?;
    let author = lab.bind(form, "author", &format!("author-{form}"))?;
    let verifier = lab.pin(form, "verifier", &format!("verifier-{form}"), Vendor::Grok)?;
    let item = lab.assign(form, Duty::Implement, SCOPE, None)?;
    lab.submit(item, author, OBJECT)?;
    let review = lab.0.assign(Task {
        formation: form.into(),
        seat: "verifier".into(),
        duty: Duty::Verify,
        summary: "review".into(),
        post: None,
        artifact: Some(target.into()),
        against: Some(item),
    })?;
    if fail {
        lab.watch(verifier, review.id, Delivery::Failed)?;
    } else {
        lab.0.judge(Review {
            obligation: review.id,
            binding: Some(verifier),
            approved: true,
            detail: "tested the named artifact".into(),
            repair: None,
        })?;
    }
    Ok(review.id)
}

fn edition(lab: &mut Lab, form: &str, body: &str, fail: bool) -> Outcome<u64> {
    lab.write(form, body)?;
    let author = lab.bind(form, "author", &format!("author-{form}"))?;
    let verifier = lab.pin(form, "verifier", &format!("verifier-{form}"), Vendor::Grok)?;
    let item = lab.assign(form, Duty::Implement, SCOPE, None)?;
    lab.submit(item, author, "[[material:evidence]]")?;
    let review = lab.assign(form, Duty::Verify, "review", Some(item))?;
    if fail {
        lab.watch(verifier, review, Delivery::Failed)?;
    } else {
        lab.0.judge(Review {
            obligation: review,
            binding: Some(verifier),
            approved: true,
            detail: "tested the named artifact".into(),
            repair: None,
        })?;
    }
    Ok(review)
}

fn seat(lab: &Lab, form: &str) -> u64 {
    lab.0.ledger().formations[form].seats["author"]
        .current
        .expect("author")
}
