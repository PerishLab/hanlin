mod fixture;
mod protocol;
mod recovery;

use fixture::{AGY, CODEX, Sandbox, kinds, until};
use std::{fs, thread};

#[test]
fn avoidance() {
    let env = Sandbox::new();
    env.mixed("first");
    env.mixed("second");
    env.template("independent", "agy:gemini-4-carbon-low");
    let first = env.work("one", "quota");
    let second = env.work("two", "ok");
    let pinned = env.work("pin-work", "ok");
    env.ok(&env.commission("one", "first", &first));
    env.ok(&env.commission("two", "second", &second));

    assert_eq!(
        env.ok(&env.bind("two", "second"))["snapshot"]["vendor"],
        "agy"
    );
    {
        let _daemon = env.daemon("one", "first", &first);
        let done = env.wait("one");
        assert_eq!(done["reviews"][0]["artifact"], "artifact:codex");
        assert!(done["unknowns"].as_array().expect("unknowns").is_empty());
        assert!(kinds(&done).contains(&"rerouted"));
    }
    {
        let _daemon = env.daemon("two", "second", &second);
        let done = env.wait("two");
        assert_eq!(done["reviews"][0]["artifact"], "artifact:codex");
        assert!(kinds(&done).contains(&"skipped"));
        assert!(!second.join("agy.turns").exists());
    }

    env.failure(
        &format!(
            "{}|--vendor|agy",
            env.commission("vendor", "second", &pinned)
        ),
        "provider reset estimate",
    );
    env.failure(
        &format!(
            "{}|--pin|{AGY}",
            env.commission("pinned", "second", &pinned)
        ),
        "provider reset estimate",
    );
    env.failure(
        &format!(
            "{}|--pin|{CODEX}|--verify|--distinct",
            env.commission("distinct", "second", &pinned)
        ),
        "provider reset estimate",
    );
    env.ok("template|set|--name|second|--tier|heavy|--supply|grok:grok-build");
    env.ok("template|health|--name|second|--vendor|codex|--healthy|false");
    env.failure(
        &format!(
            "{}|--vendor|agy",
            env.commission("still-standard", "second", &pinned)
        ),
        "provider reset estimate",
    );
    env.ok(&env.commission("unrestricted", "second", &pinned));
    env.failure(
        &env.bind("unrestricted", "second"),
        "provider reset estimate",
    );
    env.ok(&env.commission("healthy", "independent", &pinned));
    assert_eq!(
        env.ok(&env.bind("healthy", "independent"))["snapshot"]["model"],
        "gemini-4-carbon-low"
    );

    let namespace = env.root.path().join("other-profile");
    env.template("separate", AGY);
    env.ok(&format!(
        "template|set|--name|separate|--env|XDG_CONFIG_HOME={}",
        namespace.display()
    ));
    env.ok(&env.commission("separate", "separate", &pinned));
    assert_eq!(
        env.ok(&env.bind("separate", "separate"))["snapshot"]["vendor"],
        "agy"
    );
}

#[test]
fn trial() {
    let env = Sandbox::new();
    env.template("agy", AGY);
    env.mixed("next");
    let prime = env.work("prime", "unknown-reset");
    env.ok(&env.commission("prime", "agy", &prime));
    {
        let _daemon = env.daemon("prime", "agy", &prime);
        let view = env.wait("prime");
        assert_eq!(view["unknowns"][0]["delivery"], "limited");
        assert!(
            view["supply_events"][0]["detail"]
                .as_str()
                .expect("detail")
                .contains("local backoff")
        );
    }
    env.due();
    let left = env.work("left", "hold");
    let right = env.work("right", "hold");
    for (name, cwd) in [("left", &left), ("right", &right)] {
        env.ok(&env.commission(name, "agy", cwd));
    }
    let (left_cmd, right_cmd) = (env.bind("left", "agy"), env.bind("right", "agy"));
    let (a, b) = thread::scope(|scope| {
        let a = scope.spawn(|| env.command(&left_cmd).output().expect("left"));
        let b = env.command(&right_cmd).output().expect("right");
        (a.join().expect("thread"), b)
    });
    assert_ne!(a.status.success(), b.status.success());
    let (winner, cwd, rejected) = if a.status.success() {
        ("left", left, b)
    } else {
        ("right", right, a)
    };
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("trial already assigned"));
    let _daemon = env.daemon(winner, "agy", &cwd);
    until(|| kinds(&env.status(winner)).contains(&"trial_started"));
    let other = env.commission("alternate", "next", &prime);
    env.ok(&other);
    assert_eq!(
        env.ok(&env.bind("alternate", "next"))["snapshot"]["vendor"],
        "codex"
    );
    fs::write(cwd.join("complete"), "").expect("resume");
    until(|| kinds(&env.status(winner)).contains(&"recovered"));
    assert!(env.book()["quotas"].is_null());
    env.ok(&env.commission("return", "next", &prime));
    assert_eq!(
        env.ok(&env.bind("return", "next"))["snapshot"]["vendor"],
        "agy"
    );
}

#[test]
fn incomplete() {
    for (mode, delivery) in [
        ("partial", "limited"),
        ("unknown", "unknown"),
        ("short", "limited"),
        ("auth", "auth"),
    ] {
        let env = Sandbox::new();
        env.mixed("mixed");
        env.template("agy", AGY);
        let work = env.work(mode, mode);
        let template = if matches!(mode, "partial" | "unknown") {
            "mixed"
        } else {
            "agy"
        };
        env.ok(&env.commission(mode, template, &work));
        let _daemon = env.daemon(mode, template, &work);
        let view = env.wait(mode);
        assert_eq!(view["unknowns"][0]["delivery"], delivery, "{mode}: {view}");
        assert_eq!(view["waiting"].as_array().expect("pending").len(), 1);
        assert!(!work.join("codex.turns").exists());
        if mode == "partial" {
            assert_eq!(
                fs::read_to_string(work.join("tracked.txt")).expect("tracked"),
                "partial work\n"
            );
            env.failure(
                &format!("{}|--pin|{AGY}", env.commission("other", "agy", &work)),
                "provider reset estimate",
            );
        } else {
            env.ok(&format!(
                "{}|--pin|{AGY}",
                env.commission("other", "agy", &work)
            ));
            assert!(env.book()["quotas"].is_null());
        }
    }
}
