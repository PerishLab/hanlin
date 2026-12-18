use super::{Env, arr, ledger};
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::Command;

const WORKER: &str = r#"import json, pathlib, re, subprocess, sys
script = pathlib.Path(__file__)
mode = script.with_name("mode").read_text(encoding="utf-8")
def send(id, result):
    print(json.dumps({"jsonrpc": "2.0", "id": id, "result": result}), flush=True)

for raw in sys.stdin:
    msg = json.loads(raw)
    rid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        send(rid, {"protocolVersion": 1})
    elif method in ("session/new", "session/load"):
        send(rid, {"sessionId": script.stem + "-empty"})
    elif method == "session/set_model":
        send(rid, {})
    elif method == "session/prompt":
        prompt = msg["params"]["prompt"][0]["text"]
        cmd = re.search(r"`([^`]+obligation (?:submit|judge)[^`]+)`", prompt).group(1)
        with script.with_suffix(".turns").open("a", encoding="utf-8", newline="\n") as out:
            print("reminder" if prompt.startswith("Obligation #") else "dispatch", file=out)
        if "obligation judge" in cmd:
            assert pathlib.Path("artifact").read_text(encoding="utf-8") == "implemented"
            cmd = re.sub(r" --repair \S+", "", cmd.replace("<true|false>", "true").replace("<findings>", "checked artifact"))
            subprocess.run(cmd, shell=True, check=True)
        elif script.stem == "grok" and mode == "clean":
            pathlib.Path("artifact").write_text("implemented", encoding="utf-8")
            subprocess.run(cmd.replace("<concise-result-or-path>", "artifact"), shell=True, check=True)
        elif mode == "unknown":
            sys.exit(0)
        elif mode == "dirty":
            pathlib.Path("partial").write_text("unfinished", encoding="utf-8")
        elif mode == "restored":
            pathlib.Path("partial").unlink(missing_ok=True)
        elif mode == "moved" and not prompt.startswith("Obligation #"):
            subprocess.run(["git", "-c", "core.hooksPath=/dev/null", "commit", "--allow-empty", "-m", "move"], check=True, stdout=subprocess.DEVNULL)
        send(rid, {"stopReason": "end_turn"})
"#;

const CALLER: &str = r#"import pathlib, sys
with pathlib.Path(__file__).with_name("notice").open("a", encoding="utf-8") as out:
    print(sys.argv[3], sys.argv[4], file=out)
"#;

fn git(work: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(work)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .args(args)
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .expect("git stdout")
        .trim()
        .to_owned()
}

struct Fixture {
    env: Env,
    head: String,
}

impl Fixture {
    fn new(mode: &str) -> Self {
        let env = Env::new();
        let dir = env.0.path();
        for (name, text) in [
            ("mode", mode),
            ("agy.py", WORKER),
            ("grok.py", WORKER),
            ("caller.py", CALLER),
        ] {
            fs::write(dir.join(name), text).expect(name);
        }
        let work = &env.2;
        git(work, &["init", "--quiet"]);
        git(work, &["config", "user.name", "Fixture"]);
        git(work, &["config", "user.email", "fixture@example.invalid"]);
        git(work, &["config", "commit.gpgsign", "false"]);
        git(work, &["config", "status.showUntrackedFiles", "no"]);
        git(
            work,
            &[
                "-c",
                "core.hooksPath=/dev/null",
                "commit",
                "--allow-empty",
                "-m",
                "initial",
            ],
        );
        let head = git(work, &["rev-parse", "HEAD"]);
        env.run("template|set|--name|craft|--supply|agy:gemini-test|--supply|grok:grok-test");
        let out = env.command("commission|--tier|standard|--formation|empty|--goal|ship|--cwd|CWD|--template|craft|--summary|work|--verify|--distinct|--no-serve|--caller|agy:upstream")
            .env("HANLIN_MOCK_CALLER", dir.join("caller.py"))
            .output().expect("commission");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        Self { env, head }
    }

    fn run(&self) -> (Value, String) {
        let dir = self.env.0.path();
        let out = self
            .env
            .command("serve|--formation|empty|--cwd|CWD|--template|craft|--idle|1")
            .env("HANLIN_MOCK_GROK", dir.join("grok.py"))
            .env("HANLIN_MOCK_CALLER", dir.join("caller.py"))
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_COMMON_DIR")
            .output()
            .expect("serve");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let view = self.env.wait("empty");
        let notice = fs::read_to_string(dir.join("notice")).expect("caller notified");
        (view, notice)
    }

    fn turns(&self, vendor: &str) -> String {
        fs::read_to_string(self.env.0.path().join(format!("{vendor}.turns"))).unwrap_or_default()
    }

    fn clean(&self) -> String {
        format!("git=clean@{}", &self.head[..12])
    }
}

fn history<'a>(raw: &'a Value, seat: &str) -> &'a [Value] {
    arr(&raw["formations"]["empty"]["seats"][seat], "history")
}

fn diagnostic(item: &Value, delivery: &str, session: &str, git: &str) {
    assert_eq!(item["delivery"], delivery);
    let detail = item["detail"].as_str().expect("detail");
    assert!(detail.contains(session) && detail.contains(git), "{detail}");
    if delivery == "failed" {
        assert!(
            detail.contains("reminder turn ended without settling obligation"),
            "{detail}"
        );
        assert!(
            !detail.contains("board post published without settlement command"),
            "{detail}"
        );
        assert!(detail.contains("stop=end_turn"), "{detail}");
    } else {
        assert!(detail.contains("closed while turn active"), "{detail}");
    }
}

#[test]
fn replacement() {
    let fx = Fixture::new("clean");
    let (view, notice) = fx.run();
    assert!(arr(&view, "unknowns").is_empty(), "{view}");
    assert_eq!(notice.matches("· settled").count(), 1);
    assert!(!notice.contains("· attention"));
    let raw = ledger(&fx.env.1);
    let author = history(&raw, "author");
    assert_eq!(author.len(), 2);
    assert_eq!(author[0]["lifecycle"], "revoked");
    assert_eq!(author[1]["lifecycle"], "active");
    assert_eq!(author[1]["activity"], "idle");
    assert_eq!(author[1]["snapshot"]["vendor"], "grok");
    assert_eq!(history(&raw, "verifier")[0]["snapshot"]["vendor"], "agy");
    let reviews = arr(&view, "reviews");
    assert!(
        reviews
            .iter()
            .any(|ob| ob["state"] == "approved" && ob["verdict"] == "checked artifact")
    );
    let faults: Vec<_> = arr(&raw, "observations")
        .iter()
        .filter(|o| o["delivery"] == "failed")
        .collect();
    assert_eq!(faults.len(), 1);
    assert_eq!(faults[0]["binding"], author[0]["id"]);
    assert_eq!(faults[0]["obligation"], reviews[0]["id"]);
    diagnostic(faults[0], "failed", "session=agy:agy-empty", &fx.clean());
    assert_eq!(fx.turns("agy"), "dispatch\nreminder\ndispatch\n");
    assert_eq!(fx.turns("grok"), "dispatch\n");
}

fn stalled(fx: &Fixture, delivery: &str, git: &str) {
    let (view, notice) = fx.run();
    let faults = arr(&view, "unknowns");
    assert_eq!(faults.len(), 1, "{view}");
    diagnostic(&faults[0], delivery, "session=agy:agy-empty", git);
    assert_eq!(notice.matches("· attention").count(), 1);
    assert!(!notice.contains("· settled"));
    let raw = ledger(&fx.env.1);
    let author = history(&raw, "author");
    assert_eq!(author.len(), 1);
    assert_eq!(author[0]["lifecycle"], "stale");
    assert_eq!(faults[0]["binding"], author[0]["id"]);
    assert!(fx.turns("grok").is_empty());
}

#[test]
fn dirty() {
    let fx = Fixture::new("dirty");
    stalled(&fx, "failed", "git=dirty(staged=0,unstaged=0,untracked=1)");
    assert_eq!(fx.turns("agy"), "dispatch\nreminder\n");
}

#[test]
fn moved() {
    let fx = Fixture::new("moved");
    stalled(&fx, "failed", &format!("git=moved({}..", &fx.head[..12]));
}

#[test]
fn restored() {
    let fx = Fixture::new("restored");
    fs::write(fx.env.2.join("partial"), "existing work").expect("partial");
    stalled(
        &fx,
        "failed",
        "git=changed(staged=0,unstaged=0,untracked=0)",
    );
}

#[test]
fn posted() {
    let fx = Fixture::new("posted");
    fx.env
        .run("post|--formation|empty|--author|coordinator|--key|context|--body|context");
    stalled(&fx, "failed", &fx.clean());
}

#[test]
fn unknown() {
    let fx = Fixture::new("unknown");
    stalled(&fx, "unknown", &fx.clean());
    assert_eq!(fx.turns("agy"), "dispatch\n");
}

#[test]
fn bounded() {
    let fx = Fixture::new("twice");
    let (view, notice) = fx.run();
    let raw = ledger(&fx.env.1);
    let author = history(&raw, "author");
    assert_eq!(author.len(), 2);
    assert_eq!(author[0]["lifecycle"], "revoked");
    assert_eq!(author[1]["lifecycle"], "stale");
    let faults = arr(&view, "unknowns");
    assert_eq!(faults.len(), 1);
    assert_eq!(faults[0]["binding"], author[1]["id"]);
    diagnostic(&faults[0], "failed", "session=grok:grok-empty", &fx.clean());
    assert_eq!(notice.matches("· attention").count(), 1);
    assert_eq!(fx.turns("agy"), "dispatch\nreminder\n");
    assert_eq!(fx.turns("grok"), "dispatch\nreminder\n");
}
