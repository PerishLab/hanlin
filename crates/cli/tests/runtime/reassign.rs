mod guard;
mod review;

use super::{Env, ledger, stderr};
use serde_json::{Value, json};
use std::fs;
use std::process::Command;

const STATUS: &str = "status|--formation|handoff";
const SERVE: &str = "serve|--formation|handoff|--cwd|CWD|--template|pool|--idle|1";
const AGY: &str = "agy:gemini-4-carbon-low";
const CODEX: &str = "codex:gpt-6.2-sol";
const GROK: &str = "grok:grok-4";

struct Desk {
    env: Env,
    task: Value,
    binding: Value,
}

impl Desk {
    fn new(mode: &str) -> Self {
        let env = Env::new(mode);
        env.template("pool", &[AGY, CODEX, GROK]);
        let view = env.run("commission|--formation|handoff|--goal|ship|--cwd|CWD|--template|pool|--tier|standard|--vendor|agy|--summary|work|--caller|none|--no-origin|--no-serve");
        let binding = bind(&env, "author", AGY);
        Self {
            env,
            task: view["waiting"][0]["id"].clone(),
            binding,
        }
    }

    fn request(&self, supply: &str, phase: &str) -> String {
        format!(
            "obligation|reassign|--obligation|{}|--binding|{}|{supply}|{phase}",
            self.task, self.binding
        )
    }

    fn preview(&self) -> Value {
        self.env.run(&self.request("--vendor|codex", "--preview"))
    }

    fn apply(&self, plan: &Value) -> String {
        let token = plan["confirmation"].as_str().expect("confirmation");
        self.request("--vendor|codex", &format!("--confirm|{token}"))
    }

    fn observe(&self, delivery: &str) {
        self.env.run(&format!(
            "observe|--formation|handoff|--seat|author|--binding|{}|--obligation|{}|--delivery|{delivery}|--detail|fixture",
            self.binding, self.task
        ));
    }
}

fn bind(env: &Env, seat: &str, pin: &str) -> Value {
    env.run(&format!(
        "seat|bind|--formation|handoff|--seat|{seat}|--worker|worker-{seat}|--cwd|CWD|--template|pool|--tier|standard|--pin|{pin}"
    ))["id"]
        .clone()
}

fn deny(env: &Env, request: &str, needle: &str) {
    let path = env.home.join("ledger.json");
    let before = fs::read(&path).expect("ledger");
    let output = env.cmd(request).output().expect("request");
    assert!(!output.status.success(), "{request}");
    assert!(stderr(&output).contains(needle), "{}", stderr(&output));
    assert_eq!(before, fs::read(path).expect("unchanged ledger"));
}

fn git(env: &Env, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(&env.work)
        .args(args)
        .output()
        .expect("git");
    assert!(output.status.success(), "{args:?}: {}", stderr(&output));
}

#[test]
fn durable() {
    let mut desk = Desk::new("quiet");
    git(&desk.env, &["init", "--quiet"]);
    fs::write(desk.env.work.join("partial"), "author's partial work").expect("partial");
    desk.observe("limited");
    desk.env.run(&format!(
        "seat|stale|--formation|handoff|--seat|author|--binding|{}",
        desk.binding
    ));
    desk.env.run(&format!(
        "seat|release|--formation|handoff|--seat|author|--binding|{}",
        desk.binding
    ));
    let transient = bind(&desk.env, "author", CODEX);
    desk.env.run(SERVE);
    let status = desk.env.run(STATUS);
    let restored = &status["seats"][0]["active"];
    assert_ne!(restored["id"], transient);
    assert_eq!(restored["snapshot"]["vendor"], "agy");
    assert_eq!(status["waiting"][0]["id"], desk.task);
    assert_eq!(status["unknowns"][0]["delivery"], "failed");
    desk.binding = restored["id"].clone();
    desk.env.run(
        "material|create|--formation|handoff|--author|coordinator|--name|notes|--body|retained",
    );
    let before = ledger(&desk.env.home);
    let preview = desk.preview();
    assert_eq!(ledger(&desk.env.home), before);
    assert_eq!(preview["previous_constraint"], json!({"vendor": "agy"}));
    assert_eq!(preview["candidate"], json!(["codex", "gpt-6.2-sol", null]));
    assert_eq!(preview["last_delivery"], "failed");
    assert_eq!(preview["role"], "author");
    let command = desk.apply(&preview);
    let receipt = desk.env.run(&command);
    let after = ledger(&desk.env.home);
    assert_eq!(after["obligations"], before["obligations"]);
    assert_eq!(after["materials"], before["materials"]);
    assert_eq!(after["posts"], before["posts"]);
    assert_eq!(after["observations"], before["observations"]);
    assert_eq!(desk.env.run(&command), receipt);
    assert_eq!(ledger(&desk.env.home), after);
    deny(
        &desk.env,
        &format!(
            "obligation|submit|--obligation|{}|--binding|{}|--artifact|late",
            desk.task, desk.binding
        ),
        "stale or inactive binding",
    );
    deny(
        &desk.env,
        &format!(
            "post|--formation|handoff|--author|author|--binding|{}|--key|late|--body|late",
            desk.binding
        ),
        "stale or inactive binding",
    );
    desk.env.run(SERVE);
    let view = desk.env.run(STATUS);
    assert_eq!(view["reassignments"][0], receipt);
    assert_eq!(view["reviews"][0]["id"], desk.task);
    assert_eq!(view["reviews"][0]["author"], receipt["binding"]);
    assert_eq!(view["reviews"][0]["artifact"], "artifact:codex");
    let book = ledger(&desk.env.home);
    assert_eq!(
        book["obligations"].as_object().expect("obligations").len(),
        1
    );
    assert_eq!(
        book["formations"]["handoff"]["seats"]["author"]["pin"],
        preview["candidate"]
    );
    assert_eq!(
        fs::read_to_string(desk.env.work.join("partial")).expect("partial"),
        "author's partial work"
    );
}
