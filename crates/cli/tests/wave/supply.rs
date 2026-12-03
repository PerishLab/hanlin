use super::Env;
use serde_json::Value;
use std::fs;

fn ledger(env: &Env) -> Vec<u8> {
    fs::read(env.home.join("ledger.json")).expect("ledger")
}

fn commission(form: &str, template: &str) -> String {
    format!(
        "commission|--formation|{form}|--goal|supply|--cwd|CWD|--summary|work|--template|{template}|--idle|2|--caller|none"
    )
}

#[test]
fn preferred() {
    let env = Env::new();
    env.run(
        "template|set|--name|dual|--supply|agy:fixture|--supply|codex:m@low|--supply|codex:m@high",
    );
    for (form, flag, effort) in [
        ("vendor", "--vendor|codex", "low"),
        ("pin", "--pin|codex:m@high", "high"),
    ] {
        env.run(&format!(
            "{}|--tier|standard|--verify|--distinct|{flag}",
            commission(form, "dual")
        ));
        let view = env.wait(form);
        assert_eq!(view["waiting"], serde_json::json!([]), "{view}");
        assert_eq!(view["unknowns"], serde_json::json!([]), "{view}");
        let seats = view["seats"].as_array().expect("seats");
        let author = seats
            .iter()
            .find(|s| s["seat"] == "author")
            .expect("author");
        let verifier = seats
            .iter()
            .find(|s| s["seat"] == "verifier")
            .expect("verifier");
        assert_eq!(author["active"]["snapshot"]["vendor"], "codex");
        assert_eq!(author["active"]["snapshot"]["effort"], effort);
        assert_eq!(verifier["active"]["snapshot"]["vendor"], "agy");
        assert_eq!(view["reviews"].as_array().expect("reviews").len(), 2);
        let data: Value = serde_json::from_slice(&ledger(&env)).expect("json");
        let slots = &data["formations"][form]["seats"];
        if form == "vendor" {
            assert_eq!(slots["author"]["vendor"], "codex");
        } else {
            assert_eq!(
                slots["author"]["pin"],
                serde_json::json!(["codex", "m", "high"])
            );
        }
        assert!(slots["verifier"].get("vendor").is_none());
        assert!(slots["verifier"].get("pin").is_none());
    }
}

#[test]
fn rejected() {
    let env = Env::new();
    env.run("template|set|--name|dual|--supply|agy:fixture|--supply|codex:m@low");
    env.run("template|health|--name|dual|--vendor|codex|--healthy|false");
    env.run("template|set|--name|single|--supply|agy:fixture");
    let before = ledger(&env);
    for (template, flags, reason) in [
        (
            "dual",
            "--tier|standard|--vendor|codex",
            "vendor codex not healthy in template: dual",
        ),
        (
            "dual",
            "--tier|standard|--pin|codex:m@low",
            "pinned candidate not healthy",
        ),
        (
            "dual",
            "--tier|standard|--pin|agy:fixture@low",
            "pinned candidate not healthy",
        ),
        (
            "dual",
            "--tier|light|--vendor|agy",
            "tier light not configured",
        ),
        (
            "dual",
            "--tier|standard|--vendor|agy|--pin|agy:fixture",
            "cannot be used with",
        ),
        (
            "single",
            "--tier|standard|--vendor|agy|--verify|--distinct",
            "no distinct-vendor healthy candidate",
        ),
        (
            "single",
            "--tier|standard|--pin|agy:fixture|--verify|--distinct",
            "no distinct-vendor healthy candidate",
        ),
    ] {
        env.deny(
            &format!("{}|{flags}", commission("denied", template)),
            reason,
        );
        assert_eq!(ledger(&env), before);
        assert!(!env.home.join("logs").exists());
    }
}

#[test]
fn conflict() {
    let env = Env::new();
    env.run(
        "template|set|--name|dual|--supply|agy:fixture|--supply|codex:m@low|--supply|codex:m@high",
    );
    env.run("formation|create|--id|held|--goal|g|--seat|author:author");
    let bind =
        "seat|bind|--tier|standard|--formation|held|--seat|author|--worker|holder|--template|dual";
    let binding = env.run(&format!("{bind}|--vendor|codex"));
    assert_eq!(binding["snapshot"]["vendor"], "codex");
    assert_eq!(binding["snapshot"]["effort"], "low");
    assert_eq!(env.run(&format!("{bind}|--vendor|codex")), binding);

    let before = ledger(&env);
    env.deny(
        &format!("{bind}|--vendor|agy"),
        "conflict: vendor mismatches existing binding",
    );
    env.deny(
        &format!("{bind}|--vendor|codex|--pin|codex:m@low"),
        "cannot be used with",
    );
    for (flags, reason) in [
        (
            "--vendor|agy",
            "conflict: vendor mismatches existing binding",
        ),
        (
            "--pin|codex:m@high",
            "conflict: pinned candidate mismatches existing binding",
        ),
    ] {
        env.deny(
            &format!("{}|--tier|standard|{flags}", commission("held", "dual")),
            reason,
        );
    }
    assert_eq!(ledger(&env), before);
    assert!(!env.home.join("logs").exists());
}
