use super::{FORM, approve, boot, finished, setup};
use hanlin::board::{Review, Submit, Task};
use hanlin::model::Duty;
use hanlin::store::Store;
use serde_json::Value;
use std::fs;

#[test]
fn replacement() {
    let (env, obligation) = setup("");
    let command =
        "seat bind --formation watch --seat author --template solo --tier standard --cwd CWD";
    let first = env.run(&format!("{command} --worker first"))["id"]
        .as_u64()
        .unwrap();
    env.run("seat revoke --formation watch --seat author");
    let replacement = env.run(&format!("{command} --worker second"))["id"]
        .as_u64()
        .unwrap();
    approve(&env, obligation, replacement);
    finished(&mut boot(&env, "silent", 0));
    let raw = fs::read(env.p("work/delta.json")).unwrap();
    let data: Value = serde_json::from_slice(&raw).unwrap();
    let switch = &data["replaced_bindings"][0];
    assert_eq!(switch["revoked"], format!("Binding #{first}"));
    assert_eq!(switch["replacement"], format!("Binding #{replacement}"));
    assert!(data["observations"].as_array().unwrap().is_empty());
}

#[test]
fn repairs() {
    let (env, obligation) = setup("--repairs 2");
    let binding = env.run("seat bind --formation watch --seat author --worker fixture --template solo --tier standard --cwd CWD")["id"].as_u64().unwrap();
    let reviews = Store::mutate(&env.p("state"), |s| {
        s.ensure(FORM, "verifier", "verifier")?;
        let mut reviews = Vec::new();
        let mut work = obligation;
        for _ in 0..2 {
            s.submit(Submit {
                obligation: work,
                binding,
                artifact: "result".into(),
                post: None,
            })?;
            let review = s.assign(Task {
                formation: FORM.into(),
                seat: "verifier".into(),
                duty: Duty::Verify,
                summary: "check".into(),
                post: None,
                artifact: None,
                against: Some(work),
            })?;
            s.judge(Review {
                obligation: review.id,
                binding: None,
                approved: false,
                detail: "changes requested".into(),
                repair: Some("author".into()),
            })?;
            reviews.push(review.id);
            work = s.ledger().obligations.values().next_back().unwrap().id;
        }
        s.submit(Submit {
            obligation: work,
            binding,
            artifact: "fixed".into(),
            post: None,
        })?;
        let review = s.assign(Task {
            formation: FORM.into(),
            seat: "verifier".into(),
            duty: Duty::Verify,
            summary: "final check".into(),
            post: None,
            artifact: None,
            against: Some(work),
        })?;
        s.judge(Review {
            obligation: review.id,
            binding: None,
            approved: true,
            detail: "approved".into(),
            repair: None,
        })?;
        Ok(reviews)
    })
    .unwrap();
    finished(&mut boot(&env, "silent", 0));
    let raw = fs::read(env.p("work/delta.json")).unwrap();
    let data: Value = serde_json::from_slice(&raw).unwrap();
    let entries = data["repair_reviews"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    for (entry, review) in entries.iter().zip(reviews) {
        assert_eq!(entry["evidence"], format!("Obligation #{review}"));
        assert_eq!(entry["root"], format!("Obligation #{obligation}"));
    }
}
