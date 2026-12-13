use super::Env;
use serde_json::Value;
use std::fs;

fn commission(seat: &str) -> String {
    format!(
        "commission|--formation|policy|--goal|g|--cwd|CWD|--template|delivery|--tier|standard|--seat|{seat}|--summary|work-{seat}|--caller|none|--no-origin|--no-serve"
    )
}

fn seat<'a>(view: &'a Value, name: &str) -> &'a Value {
    view["seats"]
        .as_array()
        .expect("seats")
        .iter()
        .find(|slot| slot["seat"] == name)
        .unwrap_or(&Value::Null)
}

fn work<'a>(view: &'a Value, name: &str) -> &'a Value {
    view["waiting"]
        .as_array()
        .expect("waiting")
        .iter()
        .find(|item| item["seat"] == name)
        .expect("work")
}

#[test]
fn profiles() {
    let env = Env::new();
    env.run("template|set|--name|delivery|--supply|agy:gemini-fixture|--supply|codex:gpt-fixture");
    env.run("template|set|--name|inspection|--tier|light|--supply|grok:grok-fixture");
    env.run("template|set|--name|same|--tier|light|--supply|codex:gpt-review");
    env.run(&commission("a"));
    let b = env.run(&format!("{}|--verify|--verifier-template|inspection|--verifier-tier|light|--distinct|--vendor|codex", commission("b")));
    assert_eq!(b["distinct"], true);
    assert_eq!(work(&b, "a")["verification"]["mode"], "manual");
    assert!(seat(&b, "verifier-a").is_null());
    assert_eq!(work(&b, "b")["verification"]["profile"]["tier"], "light");
    let c = env.run(&commission("c"));
    assert_eq!(work(&c, "c")["verification"]["mode"], "manual");
    assert!(seat(&c, "verifier-c").is_null());
    let file = env.home.join("ledger.json");
    let before = fs::read(&file).expect("ledger");
    env.deny(
        &format!("{}|--verify|--verifier-template|missing", commission("b")),
        "unknown template",
    );
    env.deny(
        &format!("{}|--verify|--verifier-template|same", commission("b")),
        "no distinct-vendor healthy candidate",
    );
    assert_eq!(fs::read(&file).expect("ledger"), before);
    env.run(&format!("{}|--verify", commission("b")));
    let queried = env.run("seat|verify|--formation|policy|--seat|b");
    assert_eq!(queried["verification"]["source"], "seat");
    assert_eq!(queried["verification"]["template"], "inspection");
    assert_eq!(queried["verification"]["tier"], "light");

    let enabled = env.run("formation|verify|--id|policy|--enable");
    assert_eq!(seat(&enabled, "a")["verification"]["source"], "formation");
    assert_eq!(work(&enabled, "a")["verification"]["mode"], "manual");
    assert_eq!(work(&enabled, "c")["verification"]["mode"], "manual");
    let d = env.run(&commission("d"));
    assert_eq!(work(&d, "d")["verification"]["seat"], "verifier-d");
    let reset = env.run("seat|verify|--formation|policy|--seat|b|--inherit-verify");
    assert_eq!(reset["verification"]["source"], "formation");
    assert_eq!(reset["verification"]["template"], "delivery");
    assert_eq!(reset["verification"]["tier"], "standard");
    let disabled = env.run("formation|verify|--id|policy|--disable");
    assert_eq!(disabled["distinct"], true);
    assert_eq!(work(&disabled, "d")["verification"]["seat"], "verifier-d");
    assert_eq!(
        work(&disabled, "b")["verification"]["profile"]["template"],
        "inspection"
    );

    assert_eq!(
        env.run("serve|--formation|policy|--cwd|CWD|--template|delivery|--idle|1"),
        true
    );
    let end = env.wait("policy");
    assert_eq!(end["unknowns"], serde_json::json!([]));
    let reviews = end["reviews"].as_array().expect("reviews");
    assert_eq!(
        reviews.iter().filter(|ob| ob["duty"] == "verify").count(),
        3
    );
    let binding = &seat(&end, "verifier-b")["active"]["snapshot"];
    assert_eq!(binding["template"], "inspection");
    assert_eq!(binding["tier"], "light");
    assert_eq!(binding["vendor"], "grok");
    assert!(
        reviews
            .iter()
            .filter(|ob| ob["seat"] == "verifier-b")
            .all(|ob| ob["state"] == "approved" && ob["artifact"] == "artifact:b")
    );
}

#[test]
fn legacy() {
    let env = Env::new();
    env.run("template|set|--name|delivery|--supply|agy:gemini-fixture|--supply|codex:gpt-fixture");
    env.run("template|set|--name|delivery|--tier|light|--supply|grok:grok-fixture");
    env.run("formation|create|--id|policy|--goal|g|--seat|a:author|--seat|verifier:verifier");
    let start = env.run(&commission("a"));
    let id = work(&start, "a")["id"].as_u64().expect("obligation");
    let file = env.home.join("ledger.json");
    let mut book: Value = serde_json::from_slice(&fs::read(&file).expect("ledger")).expect("json");
    book["obligations"][id.to_string()]
        .as_object_mut()
        .expect("obligation")
        .remove("verification");
    book["formations"]["policy"]["seats"]["verifier"]["review"] = serde_json::json!("light");
    fs::write(&file, serde_json::to_vec(&book).expect("json")).expect("legacy ledger");
    let old = env.status("policy");
    assert_eq!(seat(&old, "a")["verification"]["source"], "legacy");
    assert_eq!(seat(&old, "a")["verification"]["tier"], "light");

    env.run("formation|verify|--id|policy|--enable");
    let current = env.run(&commission("a"));
    let assignments = current["waiting"].as_array().expect("work");
    assert_eq!(assignments[0]["verification"]["seat"], "verifier");
    assert_eq!(assignments[0]["verification"]["profile"]["tier"], "light");
    assert_eq!(assignments[1]["verification"]["seat"], "verifier-a");
    assert_eq!(
        assignments[1]["verification"]["profile"]["tier"],
        Value::Null
    );
    assert_eq!(
        env.run("serve|--formation|policy|--cwd|CWD|--template|delivery|--idle|1"),
        true
    );
    let end = env.wait("policy");
    assert_eq!(end["closable"], true);
    assert_eq!(
        seat(&end, "verifier")["active"]["snapshot"]["tier"],
        "light"
    );
    assert_eq!(
        seat(&end, "verifier-a")["active"]["snapshot"]["tier"],
        "standard"
    );
}

#[test]
fn occupied() {
    let env = Env::new();
    env.run("template|set|--name|delivery|--supply|codex:gpt-fixture");
    env.run("template|set|--name|inspection|--supply|grok:grok-fixture");
    env.run("template|set|--name|replacement|--supply|agy:gemini-fixture");
    let stub = super::GROK.replace(
        "        t = m[\"params\"][\"prompt\"][0][\"text\"]",
        "        import time\n        for _ in range(500):\n            if os.path.exists(\"review.release\"): break\n            time.sleep(0.02)\n        t = m[\"params\"][\"prompt\"][0][\"text\"]",
    );
    fs::write(env.dir.path().join("grok.py"), stub).expect("mock reviewer");
    env.run(&format!(
        "{}|--verify|--verifier-template|inspection|--distinct",
        commission("b")
    ));
    let mut serve = env
        .cmd("serve|--formation|policy|--cwd|CWD|--template|delivery|--idle|1")
        .spawn()
        .expect("serve");
    super::until(|| env.work.join("grok.prompts").exists());
    let before = env.status("policy");
    let previous = &seat(&before, "verifier-b")["active"];
    assert_eq!(previous["snapshot"]["template"], "inspection");
    env.run("seat|verify|--formation|policy|--seat|b|--verify|--verifier-template|replacement");
    env.deny("seat|bind|--formation|policy|--seat|verifier-b|--worker|intruder|--template|replacement|--tier|standard", "required profile");
    let after = env.run(&commission("b"));
    assert_eq!(seat(&after, "verifier-b")["active"]["id"], previous["id"]);
    fs::write(env.work.join("review.release"), "").expect("release turn");
    assert!(serve.wait().expect("serve").success());

    let end = env.wait("policy");
    assert_eq!(end["closable"], true);
    assert_eq!(
        seat(&end, "verifier-b")["active"]["snapshot"]["template"],
        "replacement"
    );
    let reviews = end["reviews"].as_array().expect("reviews");
    let judges: Vec<_> = reviews.iter().filter(|ob| ob["duty"] == "verify").collect();
    assert_eq!(judges.len(), 2);
    assert_eq!(judges[0]["judged"], previous["id"]);
    assert_ne!(judges[0]["judged"], judges[1]["judged"]);
}
