use super::Env;
use super::mount::{commission, mountdeny, mountok};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use tempfile::tempdir;

#[test]
fn mountboundaries() {
    let env = Env::new("", true);
    env.ok(&mut commission(
        &env,
        "longf",
        "solo",
        "--caller none --origin codex lab L",
    ));
    env.run("wait --formation longf --settled --timeout 10");
    let longbody = "正文abcdef0123".repeat(6_000);
    let out = Command::new(env!("CARGO_BIN_EXE_hanlin"))
        .env_remove("HANLIN_DEPTH")
        .args([
            "--home",
            env.p("state").to_str().expect("utf8"),
            "post",
            "--formation",
            "longf",
            "--author",
            "coordinator",
            "--key",
            "huge",
            "--body",
            &longbody,
        ])
        .output()
        .expect("post");
    assert!(out.status.success());

    let home = env.p("state");
    let ledger = home.join("ledger.json");
    let before = fs::read(&ledger).expect("before");

    let origin = json!({"runtime": "codex", "namespace": "lab", "session": "L"});
    let root = mountok(
        &home,
        &json!({"version": 1, "origin": origin, "page": "root", "cursor": null}),
    );
    let fpage = root["rows"][0]["page"].as_str().expect("fpage");
    let form = mountok(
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
    let mut firstcursor = None;
    let mut rebuilt = String::new();
    loop {
        let resp = mountok(
            &home,
            &json!({"version": 1, "origin": origin, "page": ppage, "cursor": cursor}),
        );
        for row in resp["rows"].as_array().expect("rows") {
            if row["id"].as_str().expect("id").starts_with("line:") {
                rebuilt.push_str(row["text"].as_str().expect("text"));
            }
        }
        if firstcursor.is_none() && resp["next"].is_string() {
            firstcursor = resp["next"].as_str().map(str::to_owned);
        }
        if resp["next"].is_null() {
            break;
        }
        cursor = resp["next"].clone();
    }
    assert_eq!(rebuilt, longbody);
    let leaked = serde_json::to_vec(&json!({
        "version": 1,
        "origin": {"runtime": "codex", "namespace": "other", "session": "L"},
        "page": ppage,
        "cursor": firstcursor.expect("cursor")
    }))
    .expect("leaked");
    mountdeny(&home, &leaked, "policy:");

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

    mountdeny(&home, b"", "input:");
    mountdeny(&home, &[0xff, 0xfe], "input:");
    mountdeny(&home, b"{bad", "input:");
    mountdeny(
        &home,
        br#"{"version":1,"origin":{"runtime":"codex","namespace":"lab","session":"L"},"page":"root"}{}"#,
        "input:",
    );
    let oversized = vec![b' '; 65_537];
    mountdeny(&home, &oversized, "input:");
    mountdeny(
        &home,
        br#"{"version":2,"origin":{"runtime":"codex","namespace":"lab","session":"L"},"page":"root"}"#,
        "input:",
    );
    mountdeny(
        &home,
        br#"{"version":1,"origin":{"runtime":"codex","namespace":" ","session":"L"},"page":"root"}"#,
        "input:",
    );
    mountdeny(
        &home,
        br#"{"version":1,"origin":{"runtime":"codex","namespace":"lab","session":"L"},"page":"longf"}"#,
        "input:",
    );
    mountdeny(&home, br#"[1,["codex","lab","L"],"root",null]"#, "input:");
    mountdeny(
        &home,
        br#"{"version":1,"origin":["codex","lab","L"],"page":"root"}"#,
        "input:",
    );
    mountdeny(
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
        mountdeny(&home, dup, "duplicate field");
    }
    mountdeny(
        &home,
        br#"{"version":1,"origin":{"runtime":"codex","namespace":"lab","session":"L"},"page":"root","cursor":""}"#,
        "input:",
    );
    assert_eq!(fs::read(&ledger).expect("after"), before);

    let legacydir = tempdir().expect("legacy");
    let raw = r#"{"version":1,"revision":2,"counter":1,"templates":{},"formations":{"old":{"id":"old","goal":"g","status":"open","sequence":0,"seats":{}}},"posts":[],"cursors":{},"obligations":{},"observations":[]}"#;
    fs::write(legacydir.path().join("ledger.json"), raw).expect("write");
    let legsnap = fs::read(legacydir.path().join("ledger.json")).expect("snap");
    let legresp = mountok(
        legacydir.path(),
        &json!({"version": 1, "origin": origin, "page": "root", "cursor": null}),
    );
    assert_eq!(legresp["summary"], "0 个编组");
    assert_eq!(legresp["rows"], json!([]));
    assert_eq!(
        fs::read(legacydir.path().join("ledger.json")).expect("same"),
        legsnap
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

    let root = mountok(
        dir.path(),
        &json!({"version": 1, "origin": origin, "page": "root", "cursor": null}),
    );
    let rows = root["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0]["id"], rows[1]["id"]);
    assert_ne!(rows[0]["page"], rows[1]["page"]);
    let page1 = rows[0]["page"].as_str().expect("page1");
    let detail = mountok(
        dir.path(),
        &json!({"version": 1, "origin": origin, "page": page1}),
    );
    let postpage = detail["rows"]
        .as_array()
        .expect("detail rows")
        .iter()
        .find(|r| r["id"] == "post:1")
        .and_then(|r| r["page"].as_str())
        .expect("post 1");
    let post = mountok(
        dir.path(),
        &json!({"version": 1, "origin": origin, "page": postpage, "cursor": null}),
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
    mountdeny(dir.path(), &cross, "policy:");
    assert_eq!(fs::read(&path).expect("after"), before);
}
