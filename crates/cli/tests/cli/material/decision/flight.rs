use super::Env;
use super::grok::WORKER;
use std::fs;
use std::process::Child;
use std::time::{Duration, Instant};

#[test]
fn flight() {
    run(false);
    run(true);
}

fn run(newest_first: bool) {
    let env = Env::new();
    env.formation("wave");
    env.run(&[
        "template",
        "set",
        "--name",
        "solo",
        "--supply",
        "grok:grok-4",
    ]);
    let binding = env.lease("alpha", "writer");
    env.lease("beta", "idle");
    env.create("scope", "A1");
    env.select("0", "scope@1");
    let obligation = env.run(&[
        "obligation",
        "assign",
        "--formation",
        "wave",
        "--seat",
        "alpha",
        "--duty",
        "implement",
        "--summary",
        "Write the decision",
    ])["id"]
        .to_string();
    let worker = env.root.path().join("worker.py");
    fs::write(&worker, WORKER).expect("write mock");
    let mut daemon = serve(&env);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        exercise(&env, &binding, &obligation, newest_first);
        if newest_first {
            replacement(&env, &binding, &mut daemon);
        }
        env.run(&["formation", "close", "--id", "wave"]);
    }));
    if result.is_err() {
        let _ = daemon.kill();
    }
    let status = daemon.wait().expect("wait mock daemon");
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
    assert!(status.success());
}

fn serve(env: &Env) -> Child {
    env.command(&[
        "serve",
        "--formation",
        "wave",
        "--template",
        "solo",
        "--idle",
        "2",
        "--cwd",
    ])
    .arg(env.root.path())
    .current_dir(env.root.path())
    .env("HANLIN_MOCK_GROK", env.root.path().join("worker.py"))
    .env("HANLIN_TEST_DECISION", env.root.path())
    .spawn()
    .expect("run mock daemon")
}

fn exercise(env: &Env, binding: &str, obligation: &str, newest_first: bool) {
    assert!(env.prompt("input-1").contains("[[material:scope@1]]"));
    env.revise("1", "B2");
    let second = env.prompt("input-2");
    assert!(second.contains("[[material:scope@1]]"), "{second}");
    assert!(second.contains("[[material:scope@2]]"), "{second}");
    let old = env.post("old", "Use B2 [[material:scope@2]]");
    let delayed = env.prompt("input-3");
    env.revise("2", "C3");
    let current = env.prompt("input-4");
    assert!(current.contains("[[material:scope@2]]"), "{current}");
    assert!(current.contains("[[material:scope@3]]"), "{current}");
    env.run(&[
        "post",
        "--formation",
        "wave",
        "--author",
        "coordinator",
        "--key",
        "fyi",
        "--body",
        "Unrelated FYI",
    ]);
    env.select("1", "scope@3");
    env.post("sample", "Sample the shared artifact");
    assert!(env.prompt("input-5").contains("Sample the shared artifact"));
    env.create("alternate", "Alternate decision");
    env.select("1", "alternate@1");
    let switched = env.prompt("input-6");
    assert!(switched.contains("generation 1 to 2"), "{switched}");
    assert!(switched.contains("[[material:alternate@1]]"), "{switched}");
    env.run(&[
        "material",
        "decision",
        "clear",
        "--formation",
        "wave",
        "--base",
        "2",
    ]);
    let cleared = env.prompt("input-7");
    assert!(cleared.contains("generation 2 to 3"), "{cleared}");
    assert!(cleared.contains("none designated"), "{cleared}");
    env.select("3", "scope@3");
    assert!(env.prompt("input-8").contains("generation 3 to 4"));

    assert!(delayed.contains(&format!("(#{} from", old["sequence"])));
    assert!(delayed.contains("Use B2 [[material:scope@2]]"));
    assert!(delayed.contains("material decision show --formation wave"));
    let latest = env.run(&["material", "decision", "show", "--formation", "wave"]);
    assert_eq!(latest["reference"], "scope@3");
    let from = |revision| {
        super::super::read(env, "wave", revision)["body"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let artifact = env.root.path().join("artifact");
    fs::write(&artifact, from("scope@2")).expect("sample first write");
    let first = fs::read_to_string(&artifact).expect("retain first write");
    let submit = env.run(&[
        "obligation",
        "submit",
        "--obligation",
        obligation,
        "--binding",
        binding,
        "--artifact",
        &first,
        "--basis",
        "scope@2",
    ]);
    fs::write(&artifact, from("scope@3")).expect("correct final artifact");
    assert_eq!(fs::read_to_string(&artifact).expect("final artifact"), "C3");
    assert_eq!(first, "B2");
    assert_eq!(submit["artifact"], "B2");
    assert_eq!(submit["decision_basis"]["declared"][0], "scope@2");
    assert_eq!(submit["decision_basis"]["current_at_submission"], "scope@3");
    assert_eq!(submit["decision_basis"]["declared_matches_current"], false);

    let order = if newest_first { "[8,1]" } else { "[1,8]" };
    env.release("reply-order", order);
    env.complete(binding);
    let book = env.book();
    let observations = book["observations"].as_array().expect("observations");
    let handoffs = observations
        .iter()
        .filter(|ob| ob["detail"] == "prompt handoff")
        .count();
    assert_eq!(handoffs, usize::from(!newest_first));
    assert_eq!(
        observations
            .iter()
            .filter(|ob| ob["detail"] == "decision_update")
            .count(),
        5
    );
    assert_eq!(
        fs::read_to_string(env.root.path().join("connections")).unwrap(),
        "connected\n"
    );
    env.run(&[
        "obligation",
        "judge",
        "--obligation",
        obligation,
        "--approved",
        "true",
        "--detail",
        "test settled",
    ]);
}

fn replacement(env: &Env, old: &str, daemon: &mut Child) {
    let obligation = env.run(&[
        "obligation",
        "assign",
        "--formation",
        "wave",
        "--seat",
        "alpha",
        "--duty",
        "implement",
        "--summary",
        "Hold while replacing the binding",
    ])["id"]
        .to_string();
    assert!(env.prompt("input-9").contains("[[material:scope@3]]"));
    env.run(&[
        "seat",
        "stale",
        "--formation",
        "wave",
        "--seat",
        "alpha",
        "--binding",
        old,
    ]);
    env.revise("3", "D4");
    let start = Instant::now();
    while daemon.try_wait().expect("check stale daemon").is_none() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "stale daemon still active"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(daemon.wait().expect("wait for stale daemon").success());
    env.run(&["seat", "revoke", "--formation", "wave", "--seat", "alpha"]);
    *daemon = serve(env);
    let initial = env.prompt("replacement-input-1");
    let current = super::binding(&env.status(), "alpha");
    assert_ne!(current, old);
    assert!(initial.contains("- Current common decision: [[material:scope@4]]"));
    assert!(!env.root.path().join("input-10").exists());
    env.revise("4", "E5");
    assert!(
        env.prompt("replacement-input-2")
            .contains("[[material:scope@5]]")
    );
    env.run(&[
        "obligation",
        "submit",
        "--obligation",
        &obligation,
        "--binding",
        &current,
        "--artifact",
        "E5",
        "--basis",
        "scope@5",
    ]);
    env.release("replacement-reply-order", "[2]");
    env.complete(&current);
    env.run(&[
        "obligation",
        "judge",
        "--obligation",
        &obligation,
        "--approved",
        "true",
        "--detail",
        "test settled",
    ]);
}
