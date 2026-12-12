use super::{Order, active, binding, hold, pending, scout, submit, words};

#[test]
fn boundary() {
    let (env, _hold) = hold();
    let heavy = env.prepare("bound", "heavy");
    env.enable("bound");
    env.deny(
        &scout(
            &env,
            Order {
                form: "bound",
                parent: heavy,
                seat: "scout-a",
                summary: "marker-a",
            },
        ),
        None,
        "assist requires depth 1",
    );
    env.deny(
        &scout(
            &env,
            Order {
                form: "bound",
                parent: heavy,
                seat: "scout-a",
                summary: "marker-a",
            },
        ),
        Some("0"),
        "assist requires depth 1",
    );
    let light = env.prepare("lite", "light");
    env.enable("lite");
    env.deny(
        &scout(
            &env,
            Order {
                form: "lite",
                parent: light,
                seat: "scout-a",
                summary: "marker-a",
            },
        ),
        Some("1"),
        "assist requires an active heavy author",
    );
    let standard = env.prepare("plain", "standard");
    env.enable("plain");
    env.deny(
        &scout(
            &env,
            Order {
                form: "plain",
                parent: standard,
                seat: "scout-a",
                summary: "marker-a",
            },
        ),
        Some("1"),
        "assist requires an active heavy author",
    );
    let leader = env.prepare("lead", "leader");
    env.enable("lead");
    env.deny(
        &scout(
            &env,
            Order {
                form: "lead",
                parent: leader,
                seat: "scout-a",
                summary: "marker-a",
            },
        ),
        Some("1"),
        "assist requires an active heavy author",
    );
    let mut foreign = scout(
        &env,
        Order {
            form: "bound",
            parent: heavy,
            seat: "outside",
            summary: "inspect marker-a",
        },
    );
    let path = foreign.iter().position(|arg| arg == "--cwd").unwrap() + 1;
    foreign[path] = env.events.to_string_lossy().into_owned();
    env.deny(&foreign, Some("1"), "scout must use the parent binding cwd");
    let opened = env.run(
        &scout(
            &env,
            Order {
                form: "bound",
                parent: heavy,
                seat: "scout-a",
                summary: "marker-a",
            },
        ),
        Some("1"),
    );
    let alpha = binding(&opened, "scout-a");
    let view = env.run(&words(&["status", "--formation", "bound"]), None);
    let left = pending(&view, "scout-a");
    let task = pending(&view, "author");
    let forged = env
        .command(&submit(task, heavy, "forged"), Some("1"))
        .env("HANLIN_SCOUT", alpha.to_string())
        .output()
        .expect("scope check");
    assert!(!forged.status.success());
    assert!(String::from_utf8_lossy(&forged.stderr).contains("its own binding"));
    let posted = env.output(
        &words(&[
            "post",
            "--formation",
            "bound",
            "--author",
            "scout-a",
            "--binding",
            &alpha.to_string(),
            "--key",
            "unauthorized",
            "--body",
            "arbitrary",
        ]),
        None,
    );
    assert!(!posted.status.success());
    assert!(
        String::from_utf8_lossy(&posted.stderr).contains("return evidence through its obligation")
    );

    env.run(
        &words(&["seat", "revoke", "--formation", "bound", "--seat", "author"]),
        None,
    );
    let late = env.output(&submit(left, alpha, "late"), Some("2"));
    let text = String::from_utf8_lossy(&late.stderr);
    assert!(
        !late.status.success() && text.contains("conflict:") && text.contains("not pending"),
        "{text}"
    );
    let after = env.run(&words(&["status", "--formation", "bound"]), None);
    assert!(
        after["waiting"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["seat"] != "scout-a")
    );
    assert!(active(&after, "author").is_null());
    env.run(
        &words(&[
            "formation",
            "create",
            "--id",
            "review",
            "--goal",
            "ship",
            "--seat",
            "author:author",
            "--seat",
            "verifier:verifier",
        ]),
        None,
    );
    let reviewer = env.run(
        &words(&[
            "seat",
            "bind",
            "--formation",
            "review",
            "--seat",
            "verifier",
            "--worker",
            "verifier",
            "--template",
            "solo",
            "--tier",
            "heavy",
            "--entry",
            "closed",
        ]),
        None,
    )["id"]
        .as_u64()
        .expect("verifier");
    env.run(
        &words(&[
            "obligation",
            "assign",
            "--formation",
            "review",
            "--seat",
            "verifier",
            "--duty",
            "implement",
            "--summary",
            "work",
        ]),
        None,
    );
    env.enable("review");
    env.deny(
        &scout(
            &env,
            Order {
                form: "review",
                parent: reviewer,
                seat: "scout-a",
                summary: "marker-a",
            },
        ),
        Some("1"),
        "assist requires an active heavy author",
    );
    let released = env.prepare("gone", "heavy");
    env.enable("gone");
    env.run(
        &words(&[
            "seat",
            "release",
            "--formation",
            "gone",
            "--seat",
            "author",
            "--binding",
            &released.to_string(),
        ]),
        None,
    );
    env.deny(
        &scout(
            &env,
            Order {
                form: "gone",
                parent: released,
                seat: "scout-a",
                summary: "marker-a",
            },
        ),
        Some("1"),
        "assist requires an active heavy author",
    );
}
