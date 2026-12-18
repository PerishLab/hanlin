#[path = "material/authority.rs"]
mod authority;
#[cfg(unix)]
#[path = "material/decision.rs"]
mod decision;
#[cfg(unix)]
#[path = "material/delivery.rs"]
mod delivery;
#[path = "material/race.rs"]
mod race;
#[path = "material/text.rs"]
mod text;

use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use tempfile::{TempDir, tempdir};

struct Env {
    #[cfg_attr(
        not(unix),
        expect(dead_code, reason = "keeps the temporary home alive")
    )]
    root: TempDir,
    home: PathBuf,
}

impl Env {
    fn new() -> Self {
        let root = tempdir().expect("tempdir");
        let home = root.path().join("home");
        Self { root, home }
    }

    fn command(&self, args: &[&str]) -> Command {
        let binary = std::env::var_os("HANLIN_TEST_MATERIAL_BIN")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_hanlin").into());
        let mut cmd = Command::new(binary);
        cmd.args(["--json", "--home"])
            .arg(&self.home)
            .args(args)
            .env_remove("HANLIN_DEPTH")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("CODEX_SESSION_ID")
            .env_remove("HANLIN_CODEX_NAMESPACE")
            .env_remove("HANLIN_CODEX_ENDPOINT")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID")
            .env_remove("HANLIN_CALLER");
        cmd
    }

    fn run(&self, args: &[&str]) -> Value {
        value(self.command(args).output().expect("run CLI"))
    }

    fn ledger(&self) -> Vec<u8> {
        fs::read(self.home.join("ledger.json")).expect("read ledger")
    }

    fn deny(&self, args: &[&str], expected: &str) {
        let before = self.ledger();
        denied(self.command(args).output().expect("run CLI"), expected);
        assert_eq!(self.ledger(), before, "rejected command changed the ledger");
    }

    fn formation(&self, id: &str) {
        self.run(&[
            "formation",
            "create",
            "--id",
            id,
            "--goal",
            "ship",
            "--seat",
            "alpha:author",
            "--seat",
            "beta:author",
        ]);
    }

    fn template(&self) {
        self.run(&[
            "template",
            "set",
            "--name",
            "solo",
            "--supply",
            "agy:gemini-4-argon-medium",
        ]);
    }

    fn bind(&self, seat: &str, worker: &str) -> String {
        self.run(&[
            "seat",
            "bind",
            "--formation",
            "wave",
            "--seat",
            seat,
            "--worker",
            worker,
            "--template",
            "solo",
            "--tier",
            "standard",
            "--entry",
            "agy-acp",
        ])["id"]
            .to_string()
    }
}

fn value(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("CLI JSON")
}

fn denied(output: Output, expected: &str) {
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success() && error.contains(expected),
        "{error}"
    );
}

fn read(env: &Env, form: &str, reference: &str) -> Value {
    env.run(&[
        "material",
        "read",
        "--formation",
        form,
        "--reference",
        reference,
    ])
}

#[test]
fn history() {
    let env = Env::new();
    env.formation("wave");
    env.formation("other");
    env.template();
    let alpha = env.bind("alpha", "first");
    assert_eq!(
        env.run(&["material", "list", "--formation", "wave"]),
        json!([])
    );
    env.run(&["inbox", "--formation", "wave", "--reader", "beta", "--ack"]);
    let before = env.ledger();
    let body = "初稿\n".repeat(400);
    let mut cli = env.command(&[
        "material",
        "create",
        "--formation",
        "wave",
        "--name",
        "design",
        "--author",
        "alpha",
        "--binding",
        &alpha,
    ]);
    let mut child = cli
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("create");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(body.as_bytes())
        .expect("write");
    let first = value(child.wait_with_output().expect("wait"));
    assert_eq!(
        first,
        json!({"name":"design","reference":"design@1","revision":1,"bytes":body.len()})
    );
    let mut after: Value = serde_json::from_slice(&env.ledger()).expect("ledger");
    let before: Value = serde_json::from_slice(&before).expect("ledger before");
    assert!(before.get("materials").is_none());
    assert_eq!(
        after["revision"].as_u64(),
        before["revision"].as_u64().map(|rev| rev + 1)
    );
    after.as_object_mut().expect("object").remove("materials");
    after["revision"] = before["revision"].clone();
    assert_eq!(after, before);
    let beta = env.bind("beta", "second");
    let snapshot = env.ledger();
    assert_eq!(
        env.run(&["material", "list", "--formation", "wave"]),
        json!([first])
    );
    assert_eq!(read(&env, "wave", "design")["body"], body);
    assert_eq!(env.ledger(), snapshot);
    env.run(&[
        "material",
        "update",
        "--formation",
        "wave",
        "--name",
        "design",
        "--author",
        "beta",
        "--binding",
        &beta,
        "--base",
        "1",
        "--body",
        "second",
    ]);
    env.run(&[
        "material",
        "create",
        "--formation",
        "other",
        "--name",
        "design",
        "--author",
        "coordinator",
        "--body",
        "separate",
    ]);
    env.run(&[
        "seat",
        "release",
        "--formation",
        "wave",
        "--seat",
        "beta",
        "--binding",
        &beta,
    ]);
    let rebound = env.bind("beta", "third");
    assert_eq!(read(&env, "wave", "design")["body"], "second");
    env.deny(
        &[
            "material",
            "update",
            "--formation",
            "wave",
            "--name",
            "design",
            "--author",
            "beta",
            "--binding",
            &beta,
            "--base",
            "2",
            "--body",
            "stale",
        ],
        "stale or inactive binding",
    );
    let args = [
        "material",
        "update",
        "--formation",
        "wave",
        "--name",
        "design",
        "--author",
        "beta",
        "--binding",
        &rebound,
        "--base",
        "2",
        "--body",
        "third",
    ];
    env.run(&args);
    assert_eq!(read(&env, "wave", "design@1")["body"], body);
    assert_eq!(read(&env, "wave", "design@2")["body"], "second");
    assert_eq!(read(&env, "other", "design")["body"], "separate");
    env.run(&["formation", "close", "--id", "wave"]);
    assert_eq!(read(&env, "wave", "design")["body"], "third");
    env.deny(&args, "formation is closed");
}
