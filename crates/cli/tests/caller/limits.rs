use super::Env;
use super::mount::{commission, query, refuse};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use tempfile::tempdir;

#[test]
fn limits() {
    let env = Env::new("", true);
    env.ok(&mut commission(
        &env,
        "longf",
        "solo",
        "--caller none --origin codex lab L --no-serve",
    ));
    let body = "正文测试数据分页校验".repeat(2_500);
    let post = env.run("post --formation longf --author coordinator --key huge --body legacy");

    let home = env.p("state");
    let ledger = home.join("ledger.json");
    let mut data: Value =
        serde_json::from_slice(&fs::read(&ledger).expect("read ledger")).expect("decode ledger");
    let row = data["posts"]
        .as_array_mut()
        .expect("posts")
        .iter_mut()
        .find(|row| row["id"] == post["id"] && row["formation"] == "longf")
        .expect("legacy post");
    row["body"] = json!(body);
    fs::write(&ledger, serde_json::to_vec(&data).expect("encode ledger"))
        .expect("write legacy ledger");
    let before = fs::read(&ledger).expect("before");

    let origin = json!({"runtime": "codex", "namespace": "lab", "session": "L"});
    let root = query(
        &home,
        &json!({"version": 1, "origin": origin, "page": "root", "cursor": null}),
    );
    let fpage = root["rows"][0]["page"].as_str().expect("fpage");
    let form = query(
        &home,
        &json!({"version": 1, "origin": origin, "page": fpage, "cursor": null}),
    );
    let ppage = form["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .find(|r| r["id"] == "post:1")
        .and_then(|r| r["page"].as_str())
        .expect("post 1");
    let mut cursor = Value::Null;
    let mut initial = None;
    let mut rebuilt = String::new();
    loop {
        let resp = query(
            &home,
            &json!({"version": 1, "origin": origin, "page": ppage, "cursor": cursor}),
        );
        for row in resp["rows"].as_array().expect("rows") {
            if row["id"].as_str().expect("id").starts_with("line:") {
                rebuilt.push_str(row["text"].as_str().expect("text"));
            }
        }
        if initial.is_none() && resp["next"].is_string() {
            initial = resp["next"].as_str().map(str::to_owned);
        }
        if resp["next"].is_null() {
            break;
        }
        cursor = resp["next"].clone();
    }
    assert_eq!(rebuilt, body);
    let leaked = serde_json::to_vec(&json!({
        "version": 1,
        "origin": {"runtime": "codex", "namespace": "other", "session": "L"},
        "page": ppage,
        "cursor": initial.expect("cursor")
    }))
    .expect("leaked");
    refuse(&home, &leaked, "policy:");

    let mut envcmd = Command::new(env!("CARGO_BIN_EXE_hanlin"))
        .env_remove("HANLIN_DEPTH")
        .env("HANLIN_HOME", &home)
        .args(["mount", "read"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("env home");
    envcmd
        .stdin
        .take()
        .expect("stdin")
        .write_all(
            &serde_json::to_vec(&json!({"version": 1, "origin": origin, "page": "root"}))
                .expect("j"),
        )
        .expect("write");
    let envout = envcmd.wait_with_output().expect("out");
    assert!(envout.status.success());

    refuse(&home, b"", "input:");
    refuse(&home, &[0xff, 0xfe], "input:");
    refuse(&home, b"{bad", "input:");
    refuse(
        &home,
        br#"{"version":1,"origin":{"runtime":"codex","namespace":"lab","session":"L"},"page":"root"}{}"#,
        "input:",
    );
    let oversized = vec![b' '; 65_537];
    refuse(&home, &oversized, "input:");
    refuse(
        &home,
        br#"{"version":2,"origin":{"runtime":"codex","namespace":"lab","session":"L"},"page":"root"}"#,
        "input:",
    );
    refuse(
        &home,
        br#"{"version":1,"origin":{"runtime":"codex","namespace":" ","session":"L"},"page":"root"}"#,
        "input:",
    );
    refuse(
        &home,
        br#"{"version":1,"origin":{"runtime":"codex","namespace":"lab","session":"L"},"page":"longf"}"#,
        "input:",
    );
    refuse(&home, br#"[1,["codex","lab","L"],"root",null]"#, "input:");
    refuse(
        &home,
        br#"{"version":1,"origin":["codex","lab","L"],"page":"root"}"#,
        "input:",
    );
    refuse(
        &home,
        br#"{"version":1,"origin":["codex","lab","L"],"page":"root","cursor":null}"#,
        "input:",
    );
    for dup in [
        br#"{"version":2,"version":1,"origin":{"runtime":"codex","namespace":"lab","session":"L"},"page":"root"}"#.as_slice(),
        br#"{"version":1,"origin":{"runtime":"codex","namespace":"other","session":"L"},"origin":{"runtime":"codex","namespace":"lab","session":"L"},"page":"root"}"#.as_slice(),
        br#"{"version":1,"origin":{"runtime":"codex","namespace":"other","namespace":"lab","session":"L"},"page":"root"}"#.as_slice(),
        br#"{"version":1,"origin":{"runtime":"agy","runtime":"codex","namespace":"lab","session":"L"},"page":"root"}"#.as_slice(),
        br#"{"version":1,"origin":{"runtime":"codex","namespace":"lab","session":"X","session":"L"},"page":"root"}"#.as_slice(),
        br#"{"version":1,"origin":{"runtime":"codex","namespace":"lab","session":"L"},"page":"bad","page":"root"}"#.as_slice(),
        br#"{"version":1,"origin":{"runtime":"codex","namespace":"lab","session":"L"},"page":"root","cursor":null,"cursor":null}"#.as_slice(),
    ] {
        refuse(&home, dup, "duplicate field");
    }
    refuse(
        &home,
        br#"{"version":1,"origin":{"runtime":"codex","namespace":"lab","session":"L"},"page":"root","cursor":""}"#,
        "input:",
    );
    assert_eq!(fs::read(&ledger).expect("after"), before);

    let legacy = tempdir().expect("legacy");
    let raw = r#"{"version":1,"revision":2,"counter":1,"templates":{},"formations":{"old":{"id":"old","goal":"g","status":"open","sequence":0,"seats":{}}},"posts":[],"cursors":{},"obligations":{},"observations":[]}"#;
    fs::write(legacy.path().join("ledger.json"), raw).expect("write");
    let snapshot = fs::read(legacy.path().join("ledger.json")).expect("snap");
    let legresp = query(
        legacy.path(),
        &json!({"version": 1, "origin": origin, "page": "root", "cursor": null}),
    );
    assert_eq!(legresp["summary"], "0 个编组");
    assert_eq!(legresp["rows"], json!([]));
    assert_eq!(
        fs::read(legacy.path().join("ledger.json")).expect("same"),
        snapshot
    );
}

#[test]
fn longformationid() {
    let dir = tempdir().expect("longid");
    let first = "a".repeat(23_001);
    let second = format!("{}b", "a".repeat(23_000));
    let seat = "s".repeat(25_000);
    let origin = json!({"runtime": "codex", "namespace": "lab", "session": "BIG"});
    let seatobj = json!({
        seat.clone(): {"name": seat, "role": "author", "current": null, "history": []}
    });
    let form1 = json!({
        "id": first,
        "goal": "oversized id target",
        "status": "open",
        "sequence": 1,
        "origin": origin,
        "seats": seatobj
    });
    let form2 = json!({
        "id": second,
        "goal": "second oversized id",
        "status": "open",
        "sequence": 0,
        "origin": origin,
        "seats": {}
    });
    let postobj = json!({
        "id": 3,
        "formation": first,
        "sequence": 1,
        "reference": "#1",
        "author": "coordinator",
        "binding": null,
        "key": "p1",
        "body": "long-id-post-body",
        "mentions": [],
        "reply": false
    });
    let ledger = json!({
        "version": 1,
        "revision": 4,
        "counter": 3,
        "templates": {},
        "formations": {first: form1, second: form2},
        "posts": [postobj],
        "cursors": {},
        "obligations": {},
        "observations": []
    });
    let path = dir.path().join("ledger.json");
    fs::write(&path, serde_json::to_vec(&ledger).expect("encode")).expect("write");
    let before = fs::read(&path).expect("before");

    let root = query(
        dir.path(),
        &json!({"version": 1, "origin": origin, "page": "root", "cursor": null}),
    );
    let rows = root["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0]["id"], rows[1]["id"]);
    assert_ne!(rows[0]["page"], rows[1]["page"]);
    let page1 = rows[0]["page"].as_str().expect("page1");
    let detail = query(
        dir.path(),
        &json!({"version": 1, "origin": origin, "page": page1}),
    );
    let permalink = detail["rows"]
        .as_array()
        .expect("detail rows")
        .iter()
        .find(|r| r["id"] == "post:1")
        .and_then(|r| r["page"].as_str())
        .expect("post 1");
    let post = query(
        dir.path(),
        &json!({"version": 1, "origin": origin, "page": permalink, "cursor": null}),
    );
    assert!(
        post["rows"]
            .as_array()
            .expect("post rows")
            .iter()
            .any(|r| r["text"] == "long-id-post-body")
    );
    let cross = serde_json::to_vec(&json!({
        "version": 1,
        "origin": {"runtime": "codex", "namespace": "other", "session": "BIG"},
        "page": page1,
        "cursor": null
    }))
    .expect("cross");
    refuse(dir.path(), &cross, "policy:");
    assert_eq!(fs::read(&path).expect("after"), before);
}
