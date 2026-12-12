use super::{Order, active, binding, hold, pending, scout, submit, until, words};

#[test]
fn handoff() {
    let (env, _hold) = hold();
    env.plant("marker-a", "marker-a\n");
    env.plant("marker-b", "marker-b\n");
    env.plant("extra", "extra\n");
    let parent = env.prepare("hand", "heavy");
    env.deny(
        &scout(
            &env,
            Order {
                form: "hand",
                parent,
                seat: "scout-a",
                summary: "inspect marker-a hold",
            },
        ),
        Some("1"),
        "assist is disabled",
    );
    env.enable("hand");
    let opened = env.run(
        &scout(
            &env,
            Order {
                form: "hand",
                parent,
                seat: "scout-a",
                summary: "inspect marker-a hold",
            },
        ),
        Some("1"),
    );
    let alpha = binding(&opened, "scout-a");
    assert_eq!(active(&opened, "scout-a")["survey"], true);
    assert_eq!(active(&opened, "scout-a")["depth"], 2);
    assert!(active(&opened, "scout-a")["session"].is_null());
    env.run(
        &scout(
            &env,
            Order {
                form: "hand",
                parent,
                seat: "scout-b",
                summary: "inspect marker-b hold",
            },
        ),
        Some("1"),
    );
    env.deny(
        &scout(
            &env,
            Order {
                form: "hand",
                parent,
                seat: "scout-c",
                summary: "inspect extra",
            },
        ),
        Some("1"),
        "assist allows two light scouts",
    );
    env.deny(
        &scout(
            &env,
            Order {
                form: "hand",
                parent: alpha,
                seat: "scout-d",
                summary: "nested",
            },
        ),
        Some("2"),
        "assist requires depth 1",
    );
    let view = env.run(&words(&["status", "--formation", "hand"]), Some("1"));
    let task = pending(&view, "author");
    env.deny(
        &submit(task, parent, "both"),
        Some("1"),
        "open scout blocks parent settlement",
    );
    env.deny(
        &submit(task, alpha, "stolen"),
        Some("2"),
        "readonly scout cannot submit another seat",
    );
    env.deny(
        &words(&[
            "obligation",
            "judge",
            "--obligation",
            &task.to_string(),
            "--binding",
            &alpha.to_string(),
            "--approved",
            "true",
            "--detail",
            "no",
        ]),
        Some("2"),
        "readonly scout cannot assign or judge",
    );
    env.deny(
        &words(&[
            "material",
            "create",
            "--formation",
            "hand",
            "--author",
            "scout-a",
            "--binding",
            &alpha.to_string(),
            "--name",
            "notes",
            "--body",
            "secret",
        ]),
        Some("2"),
        "readonly scout cannot write material",
    );
    env.deny(
        &words(&[
            "obligation",
            "assign",
            "--formation",
            "hand",
            "--seat",
            "author",
            "--duty",
            "implement",
            "--summary",
            "wider",
        ]),
        Some("2"),
        "readonly scout cannot assign or judge",
    );
    let _serve = env.daemon("hand");
    until(|| {
        env.observations("hand", "scout-a", "started") == 1
            && env.observations("hand", "scout-b", "started") == 1
    });
    env.deny(
        &scout(
            &env,
            Order {
                form: "hand",
                parent,
                seat: "scout-c",
                summary: "inspect extra",
            },
        ),
        Some("1"),
        "assist allows two light scouts",
    );
    env.signal("marker-a.release");
    until(|| env.gone("hand", "scout-a"));
    assert!(!env.gone("hand", "scout-b"));
    let inbox = env.run(
        &words(&["inbox", "--formation", "hand", "--reader", "author"]),
        Some("1"),
    );
    let posted = inbox["posts"]
        .as_array()
        .expect("posts")
        .iter()
        .find(|post| post["author"] == "scout-a")
        .expect("scout-a");
    assert_eq!(posted["mentions"], serde_json::json!(["author"]));
    assert_eq!(posted["body"], "marker-a");
    let inquiry = pending(&opened, "scout-a");
    assert_eq!(
        env.obligation(inquiry)["dispatcher"],
        serde_json::json!({"binding": parent})
    );
    let mut evaluate = words(&[
        "obligation",
        "judge",
        "--obligation",
        &inquiry.to_string(),
        "--subject",
        &alpha.to_string(),
        "--classification",
        "defect",
        "--defect-type",
        "evidence",
        "--proof",
        "submission",
        "--key",
        "detail",
        "--detail",
        "The evidence requires a precise source reference",
    ]);
    env.deny(&evaluate, None, "direct dispatcher");
    evaluate.extend(words(&["--binding", &parent.to_string()]));
    assert_eq!(
        env.run(&evaluate, Some("1"))["evaluator"],
        serde_json::json!({"binding": parent})
    );

    let _third = env.run(
        &scout(
            &env,
            Order {
                form: "hand",
                parent,
                seat: "scout-c",
                summary: "inspect extra",
            },
        ),
        Some("1"),
    );
    until(|| env.gone("hand", "scout-c"));
    env.signal("marker-b.release");
    until(|| env.gone("hand", "scout-b"));
    let traced = env.run(&words(&["usage", "--original", &task.to_string()]), None);
    let chain = &traced["responsibility"]["chains"][0];
    let inquiries: Vec<_> = chain["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|ob| ob["investigation_of"] == task)
        .collect();
    let posts: Vec<_> = inquiries
        .iter()
        .flat_map(|ob| ob["posts"].as_array().unwrap())
        .map(|post| post["sequence"].as_u64().unwrap())
        .collect();
    assert_eq!(inquiries.len(), 3);
    assert_eq!(posts.len(), 3);
    assert!(posts.iter().all(|seq| {
        chain["assisting_posts"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!(seq))
    }));
    let eval = env.run(
        &words(&["obligation", "evaluations", "--original", &task.to_string()]),
        None,
    );
    let sample = eval["samples"]
        .as_array()
        .unwrap()
        .iter()
        .find(|sample| sample["obligation"] == inquiry)
        .unwrap();
    assert_eq!(sample["binding"], alpha);
    assert_eq!(sample["assessments"][0]["defect_type"], "evidence");
    env.assist("hand", parent, "scout-e", "inspect extra");
    until(|| env.gone("hand", "scout-e"));
    let inbox = env.run(
        &words(&["inbox", "--formation", "hand", "--reader", "author"]),
        Some("1"),
    );
    let bodies: Vec<_> = inbox["posts"]
        .as_array()
        .expect("posts")
        .iter()
        .filter_map(|p| p["body"].as_str())
        .collect();
    assert!(bodies.contains(&"marker-a") && bodies.contains(&"marker-b"));
    assert!(bodies.contains(&"extra"));
    let view = env.status("hand");
    assert!(active(&view, "scout-a")["session"].is_string());
    assert!(active(&view, "scout-c")["session"].is_string());
    assert_eq!(env.observations("hand", "scout-a", "started"), 1);
    assert!(env.events("marker-a.starts").starts_with("2 "));
    let mentions: Vec<_> = inbox["posts"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|p| p["mentions"].as_array().unwrap())
        .filter_map(|m| m.as_str())
        .collect();
    assert!(!mentions.contains(&"coordinator"));
    env.run(&submit(task, parent, "marker-a marker-b"), Some("1"));
    env.run(
        &words(&[
            "obligation",
            "judge",
            "--obligation",
            &task.to_string(),
            "--binding",
            &parent.to_string(),
            "--approved",
            "true",
            "--detail",
            "accepted",
        ]),
        Some("1"),
    );
}
