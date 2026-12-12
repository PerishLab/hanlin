use super::{Order, active, binding, hold, pending, scout, submit, until, words};

#[test]
fn revoke() {
    let (env, _hold) = hold();
    env.plant("a", "a=11");
    let form = "revoke";
    let parent = env.prepare(form, "heavy");
    env.enable(form);
    let opened = env.assist(form, parent, "scout-a", "inspect a hold");
    let child = binding(&opened, "scout-a");
    let task = pending(&opened, "scout-a");
    let _serve = env.daemon(form);
    until(|| env.observations(form, "scout-a", "started") == 1);
    env.run(
        &words(&["seat", "revoke", "--formation", form, "--seat", "author"]),
        None,
    );
    assert_eq!(env.obligation(task)["state"], "canceled");
    assert!(active(&env.status(form), "scout-a").is_null());
    let result = env.output(&submit(task, child, "a=11"), Some("2"));
    assert!(!result.status.success());
    assert_eq!(env.observations(form, "scout-a", "completed"), 0);
}

#[test]
fn restart() {
    let (env, _hold) = hold();
    env.plant("a", "a=11");
    let form = "restart";
    let parent = env.prepare(form, "heavy");
    env.enable(form);
    let opened = env.assist(form, parent, "scout-a", "inspect a hold");
    let task = pending(&opened, "scout-a");
    let first = env.daemon(form);
    until(|| {
        env.observations(form, "scout-a", "started") == 1 && !env.events("a.starts").is_empty()
    });
    drop(first);
    env.signal("a.release");
    let _second = env.daemon(form);
    until(|| env.observations(form, "scout-a", "unknown") == 1);
    assert_eq!(env.events("a.starts").lines().count(), 1);
    assert_eq!(env.obligation(task)["state"], "pending");
    let task = pending(&env.status(form), "author");
    env.deny(&submit(task, parent, "incomplete"), Some("1"), "open scout");
}

#[test]
fn failure() {
    for (form, label) in [("limit", "oversize"), ("failure", "wire-failure")] {
        let (env, _hold) = hold();
        env.plant("a", "a=11");
        env.plant("oversize", &"x".repeat(1025));
        let parent = env.prepare(form, "heavy");
        env.enable(form);
        let first = env.assist(form, parent, "scout-a", &format!("inspect {label}"));
        let first = pending(&first, "scout-a");
        let second = env.assist(form, parent, "scout-b", "inspect a hold");
        let second = pending(&second, "scout-b");
        let mut serve = env.daemon(form);
        until(|| env.observations(form, "scout-a", "failed") == 1);
        assert!(serve.running());
        env.signal("a.release");
        until(|| env.obligation(second)["state"] == "approved");
        assert_eq!(env.obligation(second)["artifact"], "a=11");
        assert!(env.obligation(first)["artifact"].is_null());
        if label == "oversize" {
            assert!(env.events("oversize.rejected").contains("1025 UTF-8 bytes"));
            assert_eq!(env.events("oversize.starts").lines().count(), 2);
        }
    }
}

#[test]
fn adopt() {
    let (env, _hold) = hold();
    env.plant("marker-a", "marker-a\n");
    let parent = env.prepare("adopt", "heavy");
    env.enable("adopt");
    env.run(
        &scout(
            &env,
            Order {
                form: "adopt",
                parent,
                seat: "scout-a",
                summary: "inspect marker-a",
            },
        ),
        Some("1"),
    );
    env.run(
        &words(&[
            "formation",
            "assist",
            "--id",
            "adopt",
            "--takeover",
            "scout-a",
        ]),
        None,
    );
    let view = env.run(&words(&["status", "--formation", "adopt"]), Some("1"));
    assert!(active(&view, "scout-a")["sponsor"].is_null());
    let task = pending(&view, "author");
    env.run(
        &submit(task, parent, "parent still owns delivery"),
        Some("1"),
    );
    let _serve = env.daemon("adopt");
    until(|| env.gone("adopt", "scout-a"));
    let inbox = env.run(
        &words(&["inbox", "--formation", "adopt", "--reader", "author"]),
        None,
    );
    let posted = inbox["posts"]
        .as_array()
        .expect("posts")
        .iter()
        .find(|post| post["author"] == "scout-a")
        .expect("scout");
    assert_eq!(posted["body"], "marker-a");
    assert_eq!(posted["mentions"], serde_json::json!(["coordinator"]));
    let report = env.run(&words(&["usage", "--original", &task.to_string()]), None);
    let chain = &report["responsibility"]["chains"][0];
    assert_eq!(
        chain["assisting_posts"],
        serde_json::json!([posted["sequence"]])
    );
    assert_eq!(chain["assisting_obligations"].as_array().unwrap().len(), 1);
}
