use super::{Env, STATUS, closed, setup, until};
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::Command;

fn git(path: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(path)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn judge(env: &Env, id: u64, verdict: (bool, &str), extra: &str) -> Value {
    let (passed, detail) = verdict;
    env.run(&format!(
        "obligation judge --obligation {id} --approved {passed} --detail {detail} {extra}"
    ))
}

#[test]
fn worktrees() {
    for release_all in [false, true] {
        let env = Env::new("cwd-close", true);
        fs::write(env.p("agy.py"), super::fixture::WORKER).unwrap();
        let main = env.p("work");
        git(&main, &["init", "-q"]);
        git(
            &main,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.test",
                "commit",
                "--allow-empty",
                "-qm",
                "fixture",
            ],
        );
        let first = env.p("first");
        let second = env.p("second");
        for tree in [&first, &second] {
            git(
                &main,
                &["worktree", "add", "--detach", tree.to_str().unwrap()],
            );
        }
        let mut ids = Vec::new();
        let mut bindings = Vec::new();
        for (seat, tree) in [("first", &first), ("second", &second)] {
            let cwd = tree.to_str().unwrap();
            let view = env.run(&format!("commission --formation watch --goal deliver --summary work --cwd {cwd} --seat {seat} --template solo --tier standard --no-serve --no-origin --caller none"));
            let ob = view["waiting"][0]["id"].as_u64().unwrap();
            ids.push(ob);
            env.ok(&mut env.mock(
                &format!("serve --formation watch --cwd {cwd} --template solo --idle 1"),
                "findings",
            ));
            let view = env.run(STATUS);
            let submitted = view["reviews"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["id"] == ob)
                .unwrap();
            bindings.push(submitted["author"].as_u64().unwrap());
            judge(&env, ob, (true, "verified"), "");
            if seat == "first" || release_all {
                git(&main, &["worktree", "remove", cwd]);
                assert!(!tree.exists());
            }
            assert!(!env.p("boots").exists());
        }
        env.duration(ids[0], 600_001, 0);
        fs::remove_dir_all(&main).unwrap();
        let receipt = closed(env.launch("findings"));
        assert_eq!(
            receipt["observer"]["review"]["outcome"],
            "completed_with_findings"
        );
        let evidence: Value =
            serde_json::from_slice(&fs::read(env.p("evidence.json")).unwrap()).unwrap();
        let obligations = evidence["obligations"].as_array().unwrap();
        assert_eq!(obligations.len(), 2);
        for (id, binding) in ids.iter().zip(bindings) {
            assert!(
                obligations.iter().any(|ob| ob["id"] == *id
                    && ob["state"] == "approved"
                    && ob["author"] == binding)
            );
        }
        assert_eq!(
            fs::read_to_string(env.p("boots")).unwrap().trim(),
            env.p("state/observer")
                .canonicalize()
                .unwrap()
                .display()
                .to_string()
                .trim_start_matches(r"\\?\")
        );
        assert_eq!(env.requests(), 1);
    }
}

#[test]
fn handshake() {
    let (env, ob) = setup("");
    env.approve(ob, Some(env.bind()));
    env.duration(ob, 600_001, 0);
    fs::write(env.p("fail"), "").unwrap();
    let mut first = env.launch("findings");
    until(
        || env.run(STATUS)["close_review"]["last_startup_failure"].is_string(),
        8,
    );
    let before = env.run(STATUS);
    assert_eq!(before["close_review"]["outcome"], "preparing");
    assert_eq!(env.requests(), 0);
    first.kill().unwrap();
    first.wait().unwrap();
    fs::remove_file(env.p("fail")).unwrap();
    let close = closed(env.launch("findings"));
    assert_eq!(
        close["observer"]["review"]["deadline"],
        before["close_review"]["deadline"]
    );
    assert_eq!(
        close["observer"]["review"]["outcome"],
        "completed_with_findings"
    );
    assert_eq!(env.requests(), 1);
}

#[test]
fn directory() {
    for recover in [true, false] {
        let (env, ob) = setup("");
        env.approve(ob, Some(env.bind()));
        env.duration(ob, 600_001, 0);
        fs::write(env.p("state/observer"), "").unwrap();
        let mut first = env.launch("silent");
        until(
            || env.run(STATUS)["close_review"]["last_startup_failure"].is_string(),
            8,
        );
        if recover {
            fs::remove_file(env.p("state/observer")).unwrap();
            let close = closed(first);
            assert_eq!(
                close["observer"]["review"]["outcome"],
                "completed_without_findings"
            );
            assert_eq!(env.requests(), 1);
        } else {
            first.kill().unwrap();
            first.wait().unwrap();
            env.edit(|data| {
                data["formations"]["watch"]["observer"]["review"]["deadline"] = 1.into()
            });
            let close = closed(env.launch("silent"));
            assert_eq!(close["observer"]["review"]["outcome"], "failed");
            assert_eq!(env.requests(), 0);
            assert_eq!(close["status"], "closed");
        }
    }
}

#[test]
fn ambiguous() {
    for restart in [true, false] {
        let (env, ob) = setup("");
        env.approve(ob, Some(env.bind()));
        env.duration(ob, 600_001, 0);
        let result = if restart {
            let mut first = env.launch("hold");
            until(|| env.requests() == 1, 8);
            first.kill().unwrap();
            first.wait().unwrap();
            let result = closed(env.launch("findings"));
            fs::write(env.p("release"), "").unwrap();
            result
        } else {
            closed(env.launch("unknown"))
        };
        assert_eq!(result["observer"]["review"]["outcome"], "unknown");
        assert_eq!(closed(env.launch("findings")), result);
        assert_eq!(env.requests(), 1);
    }
}

#[test]
fn repairs() {
    let env = Env::new("review-chain", true);
    fs::write(env.p("agy.py"), super::fixture::WORKER).unwrap();
    env.run("formation create --id watch --goal deliver --seat author:author --seat verifier:verifier --repairs 3");
    let author = env.bind();
    env.run("template set --name review --supply codex:gpt-6.2-sol");
    let verifier = env.run("seat bind --formation watch --seat verifier --worker verifier --role verifier --template review --tier standard --cwd CWD --distinct")["id"].as_u64().unwrap();
    let original = env.run(
        "obligation assign --formation watch --seat author --duty implement --summary original",
    )["id"]
        .as_u64()
        .unwrap();
    let mut delivered = original;
    let mut reviews = Vec::new();

    for round in 0..3 {
        env.run(&format!(
            "obligation submit --obligation {delivered} --binding {author} --artifact tree-{round}"
        ));
        let seen = env.run(STATUS);
        assert!(seen["close_review"].is_null());
        let review = env.run(&format!("obligation assign --formation watch --seat verifier --duty verify --summary check-{round} --against {delivered}"))["id"].as_u64().unwrap();
        reviews.push(review);
        let extras = if round < 2 {
            format!("--binding {verifier} --repair author")
        } else {
            format!("--binding {verifier}")
        };
        judge(
            &env,
            review,
            (round == 2, &format!("verdict-{round}")),
            &extras,
        );
        if round < 2 {
            delivered = env.run(STATUS)["waiting"][0]["id"].as_u64().unwrap();
        }
        assert!(env.run(STATUS)["close_review"].is_null());
        assert!(!env.p("boots").exists());
    }
    assert!(env.run("wait --formation watch --settled --timeout 1")["close_review"].is_null());
    let extra = env.run(
        "obligation assign --formation watch --seat author --duty implement --summary final-added",
    )["id"]
        .as_u64()
        .unwrap();
    env.approve(extra, Some(author));
    env.duration(original, 600_001, 0);
    let close = closed(env.launch("findings"));
    assert_eq!(
        close["observer"]["review"]["outcome"],
        "completed_with_findings"
    );
    let evidence: Value =
        serde_json::from_slice(&fs::read(env.p("evidence.json")).unwrap()).unwrap();
    let rows = evidence["obligations"].as_array().unwrap();
    for (round, id) in reviews.iter().enumerate() {
        let review = rows.iter().find(|ob| ob["id"] == *id).unwrap();
        assert_eq!(review["verdict"], format!("verdict-{round}"));
        assert_eq!(review["judged"], verifier);
    }
    let last = rows.iter().find(|ob| ob["id"] == extra).unwrap();
    assert_eq!(last["state"], "approved");
    assert_eq!(env.requests(), 1);
}
