use super::{Env, seat, stderr, until};
use hanlin::adaptor::{annotate, isolated};
use hanlin::model::Vendor;
use serde_json::{Value, json};
use std::fs;

#[test]
fn propagate() {
    let env = Env::new("f-env");
    let set =
        env.run("template|set|--name|alpha|--supply|agy:fixture-alpha|--env|FOO=bar|--env|BAZ=qux");
    assert_eq!(set["env"], json!({"FOO": "bar", "BAZ": "qux"}));

    let kept = env.run("template|set|--name|alpha|--summary|updated");
    assert_eq!(kept["env"], json!({"FOO": "bar", "BAZ": "qux"}));

    for bad in [
        "template|set|--name|alpha|--env|HANLIN_DEPTH=0",
        "template|set|--name|alpha|--env|=missing",
        "template|set|--name|alpha|--env|NOEQUALS",
    ] {
        let out = env.call(None, bad);
        assert!(!out.status.success(), "expected failure for {bad}");
        assert!(
            stderr(&out).contains("input:"),
            "unexpected stderr for {bad}: {}",
            stderr(&out)
        );
    }

    env.start("one", &env.worka, "--template|alpha");
    until(|| env.path("rec/one.json").exists());
    let view = env.status();
    let snap = &seat(&view, "one")["active"]["snapshot"];
    assert_eq!(snap["env"], json!({"FOO": "bar", "BAZ": "qux"}));

    let rec = env.record("one.json");
    assert_eq!(rec["env"]["FOO"], "bar");
    assert_eq!(rec["env"]["BAZ"], "qux");
    assert_eq!(rec["env"]["HANLIN_DEPTH"], "1");
    env.settle();

    let reset = env.run("template|set|--name|alpha|--clear-env|--env|FOO=next");
    assert_eq!(reset["env"], json!({"FOO": "next"}));

    let empty = env.run("template|set|--name|alpha|--clear-env");
    assert!(empty.get("env").is_none());
}

#[test]
fn legacy() {
    let env = Env::new("f-old");
    let path = env.path("state/ledger.json");
    fs::create_dir_all(env.path("state")).expect("state");
    let raw = r#"{
  "version": 1,
  "revision": 1,
  "counter": 2,
  "templates": {
    "old": {
      "name": "old",
      "summary": "legacy",
      "supply": [{"vendor": "agy", "model": "fixture-old", "healthy": true}],
      "cursor": 0
    }
  },
  "formations": {
    "f-old": {
      "id": "f-old",
      "goal": "legacy",
      "status": "open",
      "seats": {
        "author": {
          "name": "author",
          "role": "author",
          "current": 1,
          "history": [{
            "id": 1,
            "worker": "w1",
            "role": "author",
            "session": null,
            "lifecycle": "active",
            "activity": "idle",
            "outstanding": [],
            "snapshot": {
              "template": "old",
              "vendor": "agy",
              "model": "fixture-old",
              "entry": "agy-acp",
              "confirmed": null
            }
          }]
        }
      },
      "sequence": 0,
      "cursors": {}
    }
  },
  "posts": [],
  "cursors": {},
  "obligations": {},
  "observations": []
}"#;
    fs::write(&path, raw).expect("write");

    let list = env.run("template|list");
    let arr = list.as_array().expect("list");
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["name"], "old");
    assert!(arr[0].get("env").is_none());

    let view = env.status();
    let snap: &Value = &seat(&view, "author")["active"]["snapshot"];
    assert_eq!(snap["template"], "old");
    assert!(snap.get("env").is_none());
}

#[test]
fn diagnostic() {
    let hint = isolated(Vendor::Agy, Some(0)).expect("session 0 diagnostic");
    assert!(hint.contains("Session 0"));
    assert!(hint.contains("Windows Credential Manager"));
    assert!(hint.contains("Bagua"));
    assert!(isolated(Vendor::Agy, Some(1)).is_none());
    assert!(isolated(Vendor::Codex, Some(0)).is_none());

    let text = annotate(Vendor::Agy, Some(0), "auth approval requested".to_owned());
    assert!(text.contains("auth approval requested"));
    assert!(text.contains("Session 0"));
}
