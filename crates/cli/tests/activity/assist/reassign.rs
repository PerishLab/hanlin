use super::{binding, hold, pending, words};

#[test]
fn sponsor() {
    let (env, _hold) = hold();
    let parent = env.prepare("handoff", "heavy");
    env.enable("handoff");
    let task = pending(&env.status("handoff"), "author");
    let holder = parent.to_string();
    let task = task.to_string();
    let mut confirm = words(&[
        "obligation",
        "reassign",
        "--obligation",
        &task,
        "--binding",
        &holder,
        "--vendor",
        "codex",
    ]);
    let mut preview = confirm.clone();
    preview.push("--preview".to_owned());
    let plan = env.run(&preview, None);
    let token = plan["confirmation"].as_str().expect("confirmation");
    confirm.extend(words(&["--confirm", token]));
    let view = env.assist("handoff", parent, "scout-a", "inspect");
    let scout = binding(&view, "scout-a").to_string();
    let inquiry = pending(&view, "scout-a").to_string();
    let before = env.book();
    let mut request = words(&[
        "obligation",
        "reassign",
        "--obligation",
        &inquiry,
        "--binding",
        &scout,
        "--vendor",
        "codex",
    ]);
    request.push("--preview".to_owned());
    env.deny(&request, None, "scout bindings cannot be reassigned");
    request.pop();
    request.extend(words(&["--confirm", token]));
    env.deny(&request, None, "scout bindings cannot be reassigned");
    for command in [preview, confirm] {
        let denied = env.output(&command, None);
        assert!(!denied.status.success());
        assert!(
            String::from_utf8_lossy(&denied.stderr)
                .contains("binding sponsors open scout obligations")
        );
    }
    assert_eq!(env.book(), before);
}
