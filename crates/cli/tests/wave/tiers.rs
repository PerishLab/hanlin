use super::{Env, lines, until};
use std::fs;

#[test]
fn tiersgrok() {
    let env = Env::new();
    env.run("template|set|--name|systems|--tier|light|--supply|agy:gemini-fast@low");
    env.run("template|set|--name|systems|--tier|standard|--supply|codex:gpt-6.2-sol@medium");
    env.deny(
        "template|set|--name|systems|--supply|grok:m@bogus",
        "input:",
    );
    env.deny("commission|--formation|f-miss|--goal|g|--cwd|CWD|--template|systems|--tier|heavy|--summary|t", "policy:");

    let tpl = env.run("template|set|--name|systems|--tier|heavy|--charter|tier rule|--supply|grok:grok-5@high|--supply|codex:gpt-6.2-sol@xhigh|--supply|agy:gemini-4-hydrogen@high");
    assert_eq!(tpl["tiers"]["light"].as_array().expect("l").len(), 1);
    assert_eq!(tpl["tiers"]["standard"].as_array().expect("s").len(), 1);
    assert_eq!(tpl["tiers"]["heavy"].as_array().expect("h").len(), 3);

    env.run("template|set|--name|systems|--charter| base rule ");
    env.run("commission|--formation|f-tier|--goal|ship|--cwd|CWD|--template|systems|--tier|heavy|--verify|--distinct|--summary|deliver|--idle|6");
    let done = env.wait("f-tier");
    assert!(done["unknowns"].as_array().expect("u").is_empty());
    let seats = done["seats"].as_array().expect("seats");
    let au = &seats.iter().find(|s| s["seat"] == "author").expect("au")["active"]["snapshot"];
    let ve = &seats.iter().find(|s| s["seat"] == "verifier").expect("ve")["active"]["snapshot"];
    for file in ["grok.primer", "codex.primer"] {
        let primer = fs::read_to_string(env.work.join(file)).expect(file);
        assert!(primer.ends_with("Standing seat charter:\nbase rule\n\ntier rule"));
    }
    assert_eq!(au["vendor"], "grok");
    assert_eq!(au["tier"], "heavy");
    assert_eq!(au["effort"], "high");
    assert_eq!(au["entry"], "grok-acp");
    assert_eq!(au["confirmed"], "grok-5");
    assert_eq!(ve["vendor"], "codex");
    assert_eq!(ve["tier"], "heavy");
    assert_eq!(ve["effort"], "xhigh");
    assert_eq!(
        fs::read_to_string(env.work.join("grok.eff")).expect("ge"),
        "high"
    );
    assert_eq!(
        fs::read_to_string(env.work.join("codex.eff")).expect("ce"),
        "xhigh"
    );
    env.deny("commission|--formation|f-tier|--goal|ship|--cwd|CWD|--template|systems|--tier|light|--summary|clash", "conflict:");

    let h = env.run("template|health|--name|systems|--vendor|codex|--healthy|false");
    assert_eq!(h["tiers"]["standard"][0]["healthy"], false);
    assert_eq!(h["tiers"]["heavy"][1]["healthy"], false);

    env.run("template|set|--name|heavyonly|--tier|heavy|--supply|grok:grok-5@high|--supply|agy:gemini-4-hydrogen@high");
    env.run("commission|--formation|f-h|--goal|h|--cwd|CWD|--template|heavyonly|--tier|heavy|--summary|build|--idle|0");
    let h1 = env.wait("f-h");
    assert_eq!(h1["seats"][0]["active"]["snapshot"]["confirmed"], "grok-5");
    until(|| {
        env.run("serve|--formation|f-h|--cwd|CWD|--template|heavyonly|--tier|heavy|--idle|0")
            == true
    });

    fs::write(env.work.join("empty.model"), "1").expect("empty");
    env.run("post|--formation|f-h|--author|coordinator|--key|r1|--body|q|--mention|author|--reply|--template|heavyonly|--idle|0");
    let h2 = env.wait("f-h");
    assert!(h2["seats"][0]["active"]["snapshot"]["confirmed"].is_null());
    until(|| {
        env.run("serve|--formation|f-h|--cwd|CWD|--template|heavyonly|--tier|heavy|--idle|0")
            == true
    });
    env.deny("post|--formation|f-h|--author|coordinator|--key|r2|--body|q|--mention|author|--reply|--tier|light", "policy:");

    env.run("template|health|--name|heavyonly|--vendor|grok|--healthy|false");
    env.run("obligation|assign|--formation|f-h|--seat|author|--duty|implement|--summary|late");
    let before = lines(&env.work.join("grok.prompts"));
    env.deny(
        "serve|--formation|f-h|--cwd|CWD|--template|heavyonly|--tier|heavy|--idle|1",
        "policy:",
    );
    assert_eq!(lines(&env.work.join("grok.prompts")), before);
}

fn snapshot<'a>(view: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    &view["seats"]
        .as_array()
        .expect("seats")
        .iter()
        .find(|s| s["seat"] == name)
        .expect("seat")["active"]["snapshot"]
}

#[test]
fn drift() {
    let env = Env::new();
    env.run("template|set|--name|old|--tier|standard|--supply|agy:m1|--supply|codex:m2");
    env.run("template|set|--name|new|--tier|light|--supply|agy:n1|--supply|codex:n2");
    env.run("template|set|--name|old|--tier|leader|--supply|codex:lead");
    let start = env.raw("commission|--formation|f-mig|--goal|g|--cwd|CWD|--template|old|--tier|standard|--seat|one|--verify|--verifier-tier|leader|--distinct|--summary|a|--idle|8");
    assert!(start.status.success(), "{}", super::stderr(&start));
    let first = env.wait("f-mig");
    assert!(first["unknowns"].as_array().expect("u").is_empty());
    assert_eq!(snapshot(&first, "verifier-one")["tier"], "leader");
    let bid = first["seats"]
        .as_array()
        .expect("seats")
        .iter()
        .find(|s| s["seat"] == "one")
        .expect("one")["active"]["id"]
        .as_u64()
        .expect("bid");
    env.run("template|health|--name|old|--vendor|codex|--healthy|false");
    env.run(&format!(
        "seat|release|--formation|f-mig|--seat|one|--binding|{bid}"
    ));
    let out = env.raw("commission|--formation|f-mig|--goal|g|--cwd|CWD|--template|new|--tier|light|--seat|one|--verify|--verifier-tier|light|--distinct|--summary|b|--idle|8");
    assert!(out.status.success(), "{}", super::stderr(&out));
    let done = env.wait("f-mig");
    assert!(done["unknowns"].as_array().expect("u").is_empty());
    let snap = snapshot(&done, "verifier-one");
    assert_eq!(snap["template"], "new");
    assert_eq!(snap["tier"], "light");
    assert_eq!(snap["vendor"], "codex");
}

#[test]
fn required() {
    let env = Env::new();
    env.run("template|set|--name|systems|--supply|agy:fixture");
    env.run("formation|create|--id|required|--goal|g|--seat|author:author");
    let file = env.home.join("ledger.json");
    let before = fs::read(&file).expect("ledger");
    let commission =
        "commission|--formation|required|--goal|g|--cwd|CWD|--template|systems|--summary|work";
    env.deny(commission, "--tier <TIER>");
    env.deny(
        "seat|bind|--formation|required|--seat|author|--worker|w|--template|systems",
        "--tier <TIER>",
    );
    env.deny(
        &format!("{commission}|--tier|standard|--verifier-tier|light"),
        "--verify",
    );
    env.deny(
        &format!("{commission}|--tier|standard|--verify|--verifier-tier|light"),
        "tier light not configured",
    );
    assert_eq!(fs::read(&file).expect("ledger"), before);
}

#[test]
fn divergence() {
    let env = Env::new();
    env.run("template|set|--name|systems|--tier|leader|--supply|grok:grok-5@high");
    env.run("template|set|--name|systems|--tier|light|--supply|codex:review@low");
    let list = env.run("template|list");
    assert_eq!(list[0]["tiers"]["leader"][0]["model"], "grok-5");

    env.run("formation|create|--id|manual|--goal|g|--seat|author:author");
    let binding = env.run(
        "seat|bind|--formation|manual|--seat|author|--worker|w|--template|systems|--tier|leader",
    );
    assert_eq!(binding["snapshot"]["tier"], "leader");

    env.run("commission|--formation|mixed|--goal|g|--cwd|CWD|--template|systems|--tier|leader|--verify|--verifier-tier|light|--distinct|--summary|work|--idle|5");
    let done = env.wait("mixed");
    assert_eq!(done["closable"], true, "{done}");
    assert_eq!(done["reviews"].as_array().expect("reviews").len(), 2);
    assert_eq!(snapshot(&done, "author")["tier"], "leader");
    assert_eq!(snapshot(&done, "author")["vendor"], "grok");
    assert_eq!(snapshot(&done, "verifier")["tier"], "light");
    assert_eq!(snapshot(&done, "verifier")["model"], "review");
}
