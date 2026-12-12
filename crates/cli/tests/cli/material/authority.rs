use super::{Env, denied, value};
use serde_json::{Value, json};
use std::process::Stdio;

#[test]
fn designation() {
    let env = Env::new();
    env.formation("wave");
    env.formation("other");
    env.template();
    let binding = env.bind("alpha", "writer");
    let default = json!({"generation": 0, "reference": null});
    let initial = env.ledger();
    assert_eq!(show(&env), default);
    assert_eq!(env.ledger(), initial);
    let book: Value = serde_json::from_slice(&initial).expect("legacy shape");
    assert!(book["formations"]["wave"].get("decision").is_none());

    for (formation, name, binding) in [
        ("wave", "draft", Some(binding.as_str())),
        ("wave", "alternate", None),
        ("other", "elsewhere", None),
    ] {
        let seat = binding.map_or("coordinator", |_| "alpha");
        let mut args = vec![
            "material",
            "create",
            "--formation",
            formation,
            "--name",
            name,
            "--author",
            seat,
            "--body",
            name,
        ];
        if let Some(binding) = binding {
            args.extend(["--binding", binding]);
        }
        env.run(&args);
    }
    env.deny(&set("elsewhere@1", "0"), "not found in formation");
    env.deny(&set("draft", "0"), "use a fixed NAME@REV reference");
    let before = env.ledger();
    denied(
        env.command(&set("draft@1", "0"))
            .env("HANLIN_DEPTH", "1")
            .output()
            .expect("try worker designation"),
        "nested delegation forbidden",
    );
    assert_eq!(env.ledger(), before);

    let selected = env.run(&set("draft@1", "0"));
    assert_eq!(selected, json!({"generation": 1, "reference": "draft@1"}));
    let mut edit = [
        "material",
        "update",
        "--formation",
        "wave",
        "--name",
        "draft",
        "--author",
        "alpha",
        "--binding",
        &binding,
        "--base",
        "1",
        "--body",
        "revision two",
    ]
    .to_vec();
    env.deny(&edit, "only the coordinator may revise");
    edit.drain(8..10);
    edit[7] = "coordinator";
    env.run(&edit);
    assert_eq!(show(&env)["reference"], "draft@2");
    env.deny(&set("draft@1", "1"), "decision material changed");

    let first = env
        .command(&set("alternate@1", "1"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("first change");
    let second = env.command(&clear("1")).output().expect("second change");
    let first = first.wait_with_output().expect("collect first change");
    assert_ne!(first.status.success(), second.status.success());
    let (won, lost) = if first.status.success() {
        (first, second)
    } else {
        (second, first)
    };
    denied(lost, "decision generation conflict");
    assert_eq!(show(&env), value(won));
    assert_eq!(show(&env)["generation"], 2);

    env.run(&clear("2"));
    assert!(show(&env)["reference"].is_null());
    env.deny(&set("draft@2", "1"), "decision generation conflict");
    env.run(&set("draft@2", &show(&env)["generation"].to_string()));
    env.run(&["formation", "close", "--id", "wave"]);
    let closed = env.ledger();
    let state = show(&env);
    assert_eq!(state["reference"], "draft@2");
    assert_eq!(env.ledger(), closed);
    env.deny(
        &clear(&state["generation"].to_string()),
        "formation is closed",
    );
    env.deny(
        &set("draft@2", &state["generation"].to_string()),
        "formation is closed",
    );
}

#[test]
fn basis() {
    let env = Env::new();
    env.formation("wave");
    env.template();
    let binding = env.bind("alpha", "writer");
    env.run(&[
        "material",
        "create",
        "--formation",
        "wave",
        "--author",
        "coordinator",
        "--name",
        "notes",
        "--body",
        "evidence",
    ]);
    let id = env.run(&[
        "obligation",
        "assign",
        "--formation",
        "wave",
        "--seat",
        "alpha",
        "--duty",
        "implement",
        "--summary",
        "inspect",
    ])["id"]
        .to_string();
    let submit = [
        "obligation",
        "submit",
        "--obligation",
        &id,
        "--binding",
        &binding,
        "--artifact",
        "tree",
    ];
    for (reference, error) in [
        ("notes", "use a fixed NAME@REV reference"),
        ("notes@0", "material revision must be a positive integer"),
        ("unknown@1", "not found in formation"),
    ] {
        env.deny(&[&submit[..], &["--basis", reference]].concat(), error);
    }
    let result = env.run(&[&submit[..], &["--basis", "notes@1", "--basis", "notes@01"]].concat());
    assert_eq!(
        result["decision_basis"],
        json!({
            "declared": ["notes@1"],
            "current_at_submission": null
        })
    );
}

fn show(env: &Env) -> Value {
    env.run(&["material", "decision", "show", "--formation", "wave"])
}

fn set<'a>(reference: &'a str, base: &'a str) -> [&'a str; 9] {
    [
        "material",
        "decision",
        "set",
        "--formation",
        "wave",
        "--reference",
        reference,
        "--base",
        base,
    ]
}

fn clear(base: &str) -> [&str; 7] {
    [
        "material",
        "decision",
        "clear",
        "--formation",
        "wave",
        "--base",
        base,
    ]
}
