use super::{FORM, approve, boot, finished, prepare, setup};
use hanlin::board::{Review, Submit, Task};
use hanlin::model::Duty;
use hanlin::store::Store;
use serde_json::Value;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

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
    assert_eq!(switch["previous"], format!("Binding #{first}"));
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

#[test]
fn cooldown() {
    let (env, obligation) = setup("");
    let old = prepare(&env, obligation);
    approve(&env, obligation, old);
    finished(&mut boot(&env, "friction", 0));

    env.run("seat revoke --formation watch --seat author");
    let binding = env.run("seat bind --formation watch --seat author --worker next --template solo --tier standard --cwd CWD")["id"].as_u64().unwrap();
    env.run(&format!("observe --formation watch --seat author --binding {old} --obligation {obligation} --delivery failed --detail late"));
    let observation = env.run(&format!("observe --formation watch --seat author --binding {binding} --delivery limited --detail quota"));
    Store::mutate(&env.p("state"), |s| s.stale(FORM, "author", binding)).unwrap();
    let path = env.p("state/ledger.json");
    let mut ledger: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let observer = &mut ledger["formations"][FORM]["observer"];
    observer["cooldown_secs"] = 3.into();
    observer["wake"] = u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
    .into();
    fs::write(path, serde_json::to_vec(&ledger).unwrap()).unwrap();
    fs::remove_file(env.p("work/delta.json")).unwrap();

    finished(&mut boot(&env, "friction", 0));
    let data: serde_json::Value =
        serde_json::from_slice(&fs::read(env.p("work/delta.json")).unwrap()).unwrap();
    assert_eq!(data["observations"].as_array().unwrap().len(), 1);
    assert_eq!(
        data["observations"][0]["evidence"],
        format!("Observation #{}", observation["id"])
    );
    assert_eq!(data["observations"][0]["at"], observation["at"]);
    let view = env.run("status --formation watch");
    let row = &view["progress"][0];
    assert_eq!(row["current_binding"], binding);
    assert_eq!(
        row["current_failure"],
        data["progress"][0]["current_failure"]
    );
    assert_eq!(row["superseded_failure"]["binding"], old);
    assert_eq!(row["execution"], "unknown");
    finished(&mut boot(&env, "friction", 0));
    let history = fs::read_to_string(env.p("work/observer.log")).unwrap();
    assert_eq!(
        history.lines().collect::<Vec<_>>(),
        ["boot", "turn", "boot", "load resident", "turn"]
    );
    let store = Store::read(&env.p("state")).unwrap();
    assert_eq!(store.ledger().posts.len(), 2);
}
