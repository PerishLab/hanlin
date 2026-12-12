use super::{Host, failure, s};
use std::fs;

#[test]
fn admission() {
    let host = Host::new(false);
    for form in ["original", "other"] {
        host.run(&format!(
            "formation|create|--id|{form}|--goal|fixture|--seat|author:author|--no-observer"
        ));
    }
    let assign =
        "obligation|assign|--formation|original|--seat|author|--duty|implement|--summary|Delivery";
    let original = host.run(assign)["id"].as_u64().unwrap();
    let link = format!("{assign}|--continues|{original}|--reason|Correction needed");
    let book = host.home.join("ledger.json");
    let before = fs::read(&book).unwrap();
    host.deny(&link, "latest settled delivery");
    host.deny(&format!("{link}|--against|{original}"), "cannot be used");
    host.deny(
        &link.replace("Correction needed", "[[material:missing]]"),
        "not found in formation",
    );
    assert_eq!(fs::read(&book).unwrap(), before);
    host.run(&format!(
        "obligation|judge|--obligation|{original}|--approved|true|--detail|Approval"
    ));
    let before = fs::read(&book).unwrap();
    let denied = host
        .command()
        .env("HANLIN_DEPTH", "1")
        .args(["--home", s(&host.home), "--json"])
        .args(link.split('|'))
        .output()
        .unwrap();
    failure(denied, "nested delegation forbidden");
    host.deny(&link.replace("|original|", "|other|"), "another formation");
    host.deny(
        &link.replace("|implement|", "|verify|"),
        "requires Implement",
    );
    host.deny(
        &link.replace("Correction needed", "  "),
        "continuation reason required",
    );
    assert_eq!(fs::read(&book).unwrap(), before);
    let result = host.run(&link);
    assert_eq!(result["continuation"]["predecessor"], original);
    assert_eq!(result["continuation"]["reason"], "Correction needed");
    assert!(result["against"].is_null());
    let before = fs::read(&book).unwrap();
    host.deny(&link, "already has a continuation");
    host.deny(
        &format!("usage|--original|{original}|--formation|other"),
        "unknown original",
    );
    let source = host.run(&format!("obligation|read|--obligation|{original}"));
    assert_eq!(source["state"], "approved");
    assert_eq!(source["verdict"], "Approval");
    assert_eq!(fs::read(&book).unwrap(), before);
}
