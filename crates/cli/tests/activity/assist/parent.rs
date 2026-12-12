use super::{Order, binding, hold, pending, scout, submit, words};
use serde_json::json;

#[test]
fn selection() {
    let (env, _hold) = hold();
    let form = "selection";
    let parent = env.prepare(form, "heavy");
    let first = pending(&env.status(form), "author");
    let other = env.prepare("other", "heavy");
    let foreign = pending(&env.status("other"), "author");
    env.enable(form);
    let assigned = env.run(
        &words(&[
            "obligation",
            "assign",
            "--formation",
            form,
            "--seat",
            "author",
            "--duty",
            "implement",
            "--summary",
            "separate work",
        ]),
        None,
    );
    let second = assigned["id"].as_u64().unwrap();
    let args = scout(
        &env,
        Order {
            form,
            parent,
            seat: "scout-a",
            summary: "inspect evidence",
        },
    );
    let before = env.book();
    env.deny(&args, Some("1"), "select --parent-obligation");
    let mut invalid = args.clone();
    invalid.extend(words(&["--parent-obligation", &foreign.to_string()]));
    env.deny(&invalid, Some("1"), "open Implement");
    assert_eq!(env.book(), before);
    assert_ne!(parent, other);

    let mut selected = args;
    selected.extend(words(&["--parent-obligation", &second.to_string()]));
    let view = env.run(&selected, Some("1"));
    let child = pending(&view, "scout-a");
    assert_eq!(env.obligation(child)["investigation_of"], second);
    env.deny(
        &submit(second, parent, "too early"),
        Some("1"),
        "open scout",
    );
    env.run(
        &words(&[
            "obligation",
            "block",
            "--obligation",
            &first.to_string(),
            "--binding",
            &parent.to_string(),
            "--reason",
            "waiting for a separate answer",
        ]),
        Some("1"),
    );
    let returned = env.run(
        &submit(child, binding(&view, "scout-a"), "one fact"),
        Some("2"),
    );
    let first = env.obligation(first);
    assert_eq!(first["state"], "blocked");
    assert!(first["resume"].is_null());
    assert_eq!(env.obligation(second)["resume"], returned["post"]);
    let traced = env.run(&words(&["usage", "--original", &second.to_string()]), None);
    let chain = &traced["responsibility"]["chains"][0];
    assert_eq!(chain["assisting_obligations"], json!([child]));
    assert_eq!(chain["assisting_posts"], json!([returned["post"]]));
    let again = env.output(&selected, Some("1"));
    assert!(!again.status.success());
}
