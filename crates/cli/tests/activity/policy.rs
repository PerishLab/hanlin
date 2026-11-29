use super::{Env, gate, until};
use serde_json::Value;
use std::fs;
use std::process::Output;

const DISTINCT: &str = "no distinct-vendor healthy candidate in template: dual";
const DEPTH: &str = "nested delegation forbidden inside worker seat (max depth 1)";

fn denied(out: Output, message: &str) {
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && text.contains("policy:") && text.contains(message),
        "{text}"
    );
}

fn setup(env: &Env) {
    env.invoke(&[
        "template", "set", "--name", "dual", "--supply", "agy:m", "--supply", "codex:m",
    ]);
    env.invoke(&["template", "set", "--name", "dual", "--charter", " shared "]);
    env.invoke(&[
        "template",
        "set",
        "--name",
        "dual",
        "--tier",
        "standard",
        "--charter",
        " local ",
    ]);
}

fn commission<'a>(env: &'a Env, seat: &'a str) -> [&'a str; 17] {
    [
        "commission",
        "--formation",
        "wave",
        "--goal",
        "ship",
        "--cwd",
        env.work.to_str().expect("utf8"),
        "--template",
        "dual",
        "--summary",
        "work",
        "--seat",
        seat,
        "--verify",
        "--distinct",
        "--idle",
        "5",
    ]
}

fn run(line: &str, env: &Env) -> Value {
    let args: Vec<&str> = line.split('|').collect();
    let out = env
        .command(&args)
        .env("HANLIN_DEPTH", "1")
        .output()
        .expect("process");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("json")
}

#[test]
fn depth() {
    let env = Env::new("delay");
    setup(&env);
    env.invoke(&[
        "formation",
        "create",
        "--id",
        "wave",
        "--goal",
        "ship",
        "--seat",
        "author:author",
    ]);
    let args = [
        "seat",
        "bind",
        "--formation",
        "wave",
        "--seat",
        "author",
        "--worker",
        "worker",
        "--template",
        "dual",
        "--entry",
        "resident",
    ];
    for depth in ["1", "-1", " 0 ", " invalid "] {
        for command in [args.as_slice(), &commission(&env, "author")] {
            denied(
                env.command(command)
                    .env("HANLIN_DEPTH", depth)
                    .output()
                    .expect("process"),
                DEPTH,
            );
        }
    }
    let out = env
        .command(&args)
        .env("HANLIN_DEPTH", "0")
        .output()
        .expect("root");
    assert!(out.status.success());
    let bound: Value = serde_json::from_slice(&out.stdout).expect("binding");
    let id = bound["id"].as_u64().expect("id");

    let post = run(
        &format!("post|--formation|wave|--author|author|--binding|{id}|--key|note|--body|hello"),
        &env,
    );
    assert_eq!(run("read|--formation|wave|--sequence|#1", &env), post);
    assert_eq!(
        run("inbox|--formation|wave|--reader|author|--ack", &env)["cursor"],
        1
    );
    assert_eq!(run("status|--formation|wave", &env)["sequence"], 1);
    let item = run(
        "obligation|assign|--formation|wave|--seat|author|--duty|implement|--summary|work",
        &env,
    );
    let ob = item["id"].as_u64().expect("id");
    run(
        &format!("obligation|submit|--obligation|{ob}|--binding|{id}|--artifact|done"),
        &env,
    );
    run(
        &format!(
            "obligation|judge|--obligation|{ob}|--binding|{id}|--approved|true|--detail|accepted"
        ),
        &env,
    );
    assert_eq!(
        run("wait|--formation|wave|--settled|--timeout|0", &env)["closable"],
        true
    );
}

#[test]
fn exhaustion() {
    let env = Env::new("delay");
    setup(&env);
    let log = env.dir.path().join("callback");
    let mock = env.dir.path().join("caller.py");
    fs::write(&mock, "import sys\nwith open(sys.argv[2], 'a') as log: log.write(sys.argv[3] + '\\n' + sys.argv[4])").expect("caller");
    let caller = format!("agy:{}", log.display());
    let mut cmd = env.command(&commission(&env, "author"));
    let out = cmd
        .args(["--caller", &caller])
        .env("HANLIN_MOCK_CALLER", mock)
        .output()
        .expect("commission");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    until(|| env.work.join("p1.seen").exists());
    let view = env.status("wave");
    let snap = &view["seats"][0]["active"]["snapshot"];
    assert_eq!(snap["charter"], "shared\n\nlocal");
    let primer = fs::read_to_string(env.work.join("agy.primer")).expect("primer");
    assert!(primer.ends_with("Standing seat charter:\nshared\n\nlocal"));
    denied(
        env.command(&commission(&env, "beta"))
            .output()
            .expect("commission"),
        DISTINCT,
    );
    assert_eq!(
        env.status("wave")["seats"].as_array().expect("seats").len(),
        2
    );

    env.post("wave");
    until(|| env.work.join("p2.seen").exists());
    env.invoke(&[
        "template",
        "health",
        "--name",
        "dual",
        "--vendor",
        "codex",
        "--healthy",
        "false",
    ]);
    gate(&env.work, "gate.reply1");
    gate(&env.work, "gate.reply2");

    let done = env.wait("wave");
    let fail = &done["unknowns"][0];
    let stale = &done["seats"][1]["active"];
    assert_eq!(fail["seat"], "verifier");
    assert_eq!(fail["delivery"], "failed");
    assert!(fail["detail"].as_str().expect("detail").contains(DISTINCT));
    assert_eq!(fail["binding"], stale["id"]);
    assert_eq!(stale["lifecycle"], "stale");
    assert!(stale["session"].is_null());
    until(|| {
        fs::read_to_string(&log)
            .is_ok_and(|body| body.contains("(attention)") && body.contains(DISTINCT))
    });
}

#[test]
fn binding() {
    let env = Env::new("delay");
    setup(&env);
    env.invoke(&[
        "formation",
        "create",
        "--id",
        "wave",
        "--goal",
        "ship",
        "--seat",
        "alpha:author",
        "--seat",
        "beta:author",
        "--seat",
        "verifier:verifier",
    ]);
    let bind = [
        "seat",
        "bind",
        "--formation",
        "wave",
        "--template",
        "dual",
        "--entry",
        "resident",
        "--distinct",
    ];
    let mut alpha = bind.to_vec();
    alpha.extend(["--seat", "alpha", "--worker", "alpha"]);
    assert_eq!(env.invoke(&alpha)["snapshot"]["vendor"], "agy");

    let mut beta = bind.to_vec();
    beta.extend(["--seat", "beta", "--worker", "beta", "--pin", "codex:m"]);
    denied(env.command(&beta).output().expect("process"), DISTINCT);
    assert!(env.status("wave")["seats"][1]["active"].is_null());
    beta.pop();
    beta.push("agy:m");
    assert_eq!(env.invoke(&beta)["snapshot"]["vendor"], "agy");
}
