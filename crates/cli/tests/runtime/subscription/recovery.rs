use super::{AGY, CODEX, Sandbox, kinds, until};
use std::fs;

#[test]
fn retries() {
    let env = Sandbox::new();
    env.template("agy", AGY);
    let prime = env.work("first", "quota");
    env.ok(&env.commission("first", "agy", &prime));
    {
        let _daemon = env.daemon("first", "agy", &prime);
        assert_eq!(env.wait("first")["unknowns"][0]["delivery"], "limited");
    }
    let initial = env.book()["quotas"]
        .as_object()
        .expect("quota")
        .values()
        .next()
        .expect("one")
        .clone();
    env.due();
    let unknown = env.work("trial-unknown", "hold");
    env.ok(&env.commission("trial-unknown", "agy", &unknown));
    {
        let daemon = env.daemon("trial-unknown", "agy", &unknown);
        until(|| unknown.join("agy.turns").is_file());
        drop(daemon);
        let _restarted = env.daemon("trial-unknown", "agy", &unknown);
        let view = env.wait("trial-unknown");
        assert_eq!(view["unknowns"][0]["delivery"], "unknown");
        assert!(kinds(&view).contains(&"trial_inconclusive"));
        assert_eq!(
            fs::read_to_string(unknown.join("agy.turns"))
                .expect("turn count")
                .lines()
                .count(),
            1
        );
        fs::write(unknown.join("complete"), "").expect("release terminated daemon's fixture");
    }
    let book = env.book();
    let retained = book["quotas"]
        .as_object()
        .expect("quota")
        .values()
        .next()
        .expect("one");
    assert_eq!(retained["evidence"], initial["evidence"]);
    assert_eq!(retained["provider_reset"], false);
    assert_eq!(retained["strikes"], initial["strikes"]);
    env.due();
    env.ok(&env.commission("trial-exhausted", "agy", &prime));
    {
        let _daemon = env.daemon("trial-exhausted", "agy", &prime);
        let view = env.wait("trial-exhausted");
        assert!(kinds(&view).contains(&"trial_started"));
        assert!(kinds(&view).contains(&"exhausted"));
    }
    let book = env.book();
    let next = book["quotas"]
        .as_object()
        .expect("quota")
        .values()
        .next()
        .expect("one");
    assert_ne!(next["evidence"], initial["evidence"]);
    assert_eq!(next["provider_reset"], true);
    assert_eq!(next["strikes"], 2);
}

#[test]
fn warm() {
    let env = Sandbox::new();
    env.mixed("warm");
    env.template("agy", AGY);
    let work = env.work("warm", "ok");
    let quota = env.work("quota", "quota");
    env.ok(&env.commission("warm", "warm", &work));
    let _warm = env.daemon("warm", "warm", &work);
    let first = env.wait("warm");
    let binding = first["seats"][0]["active"]["id"].clone();
    assert_eq!(first["reviews"][0]["artifact"], "artifact:agy");
    until(|| env.status("warm")["seats"][0]["active"]["activity"] == "idle");

    env.ok(&env.commission("quota", "agy", &quota));
    let _quota = env.daemon("quota", "agy", &quota);
    assert_eq!(env.wait("quota")["unknowns"][0]["delivery"], "limited");
    env.ok(&env.commission("warm", "warm", &work));
    let later = env.wait("warm");
    assert_eq!(later["seats"][0]["active"]["id"], binding);
    assert_eq!(later["reviews"][1]["artifact"], "artifact:agy");
    assert!(env.book()["quotas"].is_object());
}

#[test]
fn observer() {
    let env = Sandbox::new();
    env.mixed("both");
    let close = |name: &str, template: &str, mode: &str| {
        let work = env.work(name, "ok");
        env.ok(&format!(
            "{}|--observer-after|1|--pin|{CODEX}",
            env.commission(name, template, &work)
                .replace("|--no-observer", "")
        ));
        let view = env.status(name);
        let id = view["waiting"][0]["id"].as_u64().unwrap();
        env.ok(&format!(
            "obligation|judge|--obligation|{id}|--approved|true|--detail|settled"
        ));
        let ledger = env.root.path().join("ledger");
        let cwd = ledger.join("observer");
        fs::create_dir_all(&cwd).unwrap();
        fs::write(cwd.join("mode"), mode).unwrap();
        let mut book = env.book();
        let end = book["formations"][name]["business_settled_at"]
            .as_u64()
            .unwrap();
        book["obligations"][id.to_string()]["created"] = (end - 1001).into();
        fs::write(
            ledger.join("ledger.json"),
            serde_json::to_vec(&book).unwrap(),
        )
        .unwrap();
        env.ok(&format!("formation|close|--id|{name}"))
    };
    assert_eq!(
        close("origin", "both", "observer-quota")["observer"]["review"]["outcome"],
        "failed"
    );
    assert!(
        env.status("origin")["supply_events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["seat"] == "observer" && event["kind"] == "exhausted")
    );
    env.due();
    assert_eq!(
        close("trial", "both", "ok")["observer"]["review"]["outcome"],
        "completed_without_findings"
    );
    assert!(
        env.status("trial")["supply_events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["seat"] == "observer" && event["kind"] == "recovered")
    );
    assert!(env.book()["quotas"].is_null());
}

#[test]
fn resume() {
    let env = Sandbox::new();
    env.mixed("mixed");
    env.template("agy", AGY);
    let work = env.work("work", "pause");
    let prime = env.work("quota", "quota");
    env.ok(&env.commission("work", "mixed", &work));
    {
        let _daemon = env.daemon("work", "mixed", &work);
        let view = env.wait("work");
        assert_eq!(view["blocked"][0]["state"], "blocked");
        until(|| env.status("work")["seats"][0]["active"]["activity"] == "idle");
    }
    env.ok(&env.commission("quota", "agy", &prime));
    {
        let _daemon = env.daemon("quota", "agy", &prime);
        assert_eq!(env.wait("quota")["unknowns"][0]["delivery"], "limited");
    }
    env.ok(
        "post|--formation|work|--author|coordinator|--key|resume|--mention|author|--body|continue",
    );
    let _daemon = env.daemon("work", "mixed", &work);
    let view = env.wait("work");
    assert!(
        view["unknowns"][0]["detail"]
            .as_str()
            .expect("detail")
            .contains("previously dispatched work")
    );
    assert_eq!(
        fs::read_to_string(work.join("tracked.txt")).expect("partial"),
        "partial work\n"
    );
    assert_eq!(
        fs::read_to_string(work.join("agy.turns")).expect("turns"),
        "prompt\n"
    );
    assert!(!work.join("codex.turns").exists());
}

#[test]
fn constraint() {
    let env = Sandbox::new();
    env.template("agy", AGY);
    env.mixed("mixed");
    let quota = env.work("source", "quota");
    let work = env.work("target", "ok");
    env.ok(&env.commission("target", "mixed", &work));
    let prior = env.ok(&format!("{}|--pin|{AGY}", env.bind("target", "mixed")));
    let binding = prior["id"].as_u64().expect("binding");
    env.ok(&env.commission("source", "agy", &quota));
    {
        let _daemon = env.daemon("source", "agy", &quota);
        assert_eq!(env.wait("source")["unknowns"][0]["delivery"], "limited");
    }
    {
        let _daemon = env.daemon("target", "mixed", &work);
        let blocked = env.wait("target");
        assert_eq!(blocked["seats"][0]["active"]["id"], binding);
        let detail = blocked["unknowns"][0]["detail"].as_str().expect("detail");
        assert!(detail.contains("provider reset estimate"), "{detail}");
        assert!(!work.join("agy.turns").is_file());
        assert!(!work.join("codex.turns").is_file());
    }
    env.ok(&format!(
        "seat|release|--formation|target|--seat|author|--binding|{binding}"
    ));
    let replacement = env.ok(&env.bind("target", "mixed"));
    assert_eq!(replacement["snapshot"]["vendor"], "codex");
    assert!(replacement["constraint"].is_null());
}
