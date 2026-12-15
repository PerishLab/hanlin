use super::{Env, arr, ledger};
use std::fs;

const WORKER: &str = r#"import json, pathlib, re, subprocess, sys
script = pathlib.Path(__file__)
flag = script.with_name("posted.flag")
def send(id, result):
    print(json.dumps({"jsonrpc": "2.0", "id": id, "result": result}), flush=True)

for raw in sys.stdin:
    msg = json.loads(raw)
    rid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        send(rid, {"protocolVersion": 1})
    elif method in ("session/new", "session/load"):
        send(rid, {"sessionId": script.stem + "-verify"})
    elif method == "session/set_model":
        send(rid, {})
    elif method == "session/prompt":
        prompt = msg["params"]["prompt"][0]["text"]
        if script.stem == "agy":
            if "obligation judge" in prompt:
                cmd = re.search(r"`([^`]+obligation judge[^`]+)`", prompt).group(1)
                cmd = re.sub(r" --repair \S+", "", cmd.replace("<true|false>", "true").replace("<findings>", "checked on backup"))
                subprocess.run(cmd, shell=True, check=True)
            else:
                cmd = re.search(r"`([^`]+obligation submit[^`]+)`", prompt).group(1)
                pathlib.Path("artifact").write_text("implemented", encoding="utf-8")
                subprocess.run(cmd.replace("<concise-result-or-path>", "artifact"), shell=True, check=True)
        elif prompt.startswith("Obligation #"):
            script.with_name("reminder.txt").write_text(prompt, encoding="utf-8")
        elif not flag.exists():
            post = re.search(r"`([^`]+ post --formation [^`]+)`", prompt).group(1)
            subprocess.run(post.replace("<summary>", "review complete"), shell=True, check=True)
            flag.write_text("1", encoding="utf-8")
        send(rid, {"stopReason": "end_turn"})
"#;

const CALLER: &str = r#"import pathlib, sys
with pathlib.Path(__file__).with_name("notice").open("a", encoding="utf-8") as out:
    print(sys.argv[3], sys.argv[4], file=out)
"#;

#[test]
fn posted() {
    let env = Env::new();
    let dir = env.0.path();
    for (name, text) in [
        ("agy.py", WORKER),
        ("grok.py", WORKER),
        ("caller.py", CALLER),
    ] {
        fs::write(dir.join(name), text).expect(name);
    }
    env.run("template|set|--name|craft|--supply|agy:gemini-test|--supply|grok:grok-test");
    let out = env
        .command("commission|--tier|standard|--formation|verify-post|--goal|ship|--cwd|CWD|--template|craft|--seat|builder|--summary|work|--verify|--no-observer|--no-serve|--caller|agy:upstream")
        .env("HANLIN_MOCK_CALLER", dir.join("caller.py"))
        .output()
        .expect("commission");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = env
        .command("serve|--formation|verify-post|--cwd|CWD|--template|craft|--idle|1")
        .env("HANLIN_MOCK_GROK", dir.join("grok.py"))
        .env("HANLIN_MOCK_CALLER", dir.join("caller.py"))
        .output()
        .expect("serve");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let view = env.wait("verify-post");
    assert!(arr(&view, "unknowns").is_empty(), "{view}");
    let notice = fs::read_to_string(dir.join("notice")).expect("caller notified");
    assert_eq!(notice.matches("· settled").count(), 1, "{notice}");

    let reviews = arr(&view, "reviews");
    let check = reviews
        .iter()
        .find(|ob| ob["duty"] == "verify")
        .expect("verify obligation");
    assert_eq!(check["state"], "approved");
    assert_eq!(check["verdict"], "checked on backup");
    let vid = check["id"].as_u64().expect("verify id");
    let seat = check["seat"].as_str().expect("verifier seat");

    let raw = ledger(&env.1);
    let history = arr(&raw["formations"]["verify-post"]["seats"][seat], "history");
    assert_eq!(history.len(), 2, "{history:?}");
    assert_eq!(history[0]["lifecycle"], "revoked");
    assert_eq!(history[1]["lifecycle"], "active");
    assert_eq!(history[1]["activity"], "idle");
    let first = history[0]["id"].as_u64().expect("first binding");

    let reminder = fs::read_to_string(dir.join("reminder.txt")).expect("reminder prompt");
    assert!(
        reminder.starts_with(&format!("Obligation #{vid} is still pending")),
        "{reminder}"
    );
    assert!(
        reminder.contains(&format!(
            "obligation judge --obligation {vid} --binding {first} --approved true --detail \"<summary>\""
        )),
        "{reminder}"
    );
    assert!(
        reminder.contains(&format!(
            "obligation judge --obligation {vid} --binding {first} --approved false --detail \"<findings>\" --repair builder"
        )),
        "{reminder}"
    );
    assert!(
        reminder.contains(&format!(
            "obligation block --obligation {vid} --binding {first} --reason \"<summary>\""
        )),
        "{reminder}"
    );
    assert!(
        reminder
            .contains("Plain text replies and board posts (`post`) do not settle this obligation"),
        "{reminder}"
    );
    assert!(reminder.contains("do not rerun full checks"), "{reminder}");

    let faults: Vec<_> = arr(&raw, "observations")
        .iter()
        .filter(|o| o["delivery"] == "failed")
        .collect();
    assert_eq!(faults.len(), 1, "{faults:?}");
    assert_eq!(faults[0]["binding"], first);
    assert_eq!(faults[0]["obligation"], vid);
    let detail = faults[0]["detail"].as_str().expect("detail");
    assert!(
        detail.contains("reminder turn ended without settling obligation"),
        "{detail}"
    );
    assert!(
        detail.contains("(board post published without settlement command)"),
        "{detail}"
    );
}
