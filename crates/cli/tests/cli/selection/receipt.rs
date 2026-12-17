use super::{EVIDENCE, Host, STATUS, daemon, supply};
use serde_json::{Value, json};
use std::fs;

#[test]
fn receipts() {
    for legacy in [false, true] {
        let host = Host::new(true);
        let obligation = supply(&host);
        host.run("template|health|--name|craft|--vendor|codex|--healthy|false");
        let out = daemon(&host);
        assert!(!out.status.success());

        let path = host.home.join("ledger.json");
        if legacy {
            let mut ledger: Value =
                serde_json::from_slice(&fs::read(&path).expect("ledger")).expect("JSON");
            let snap =
                &mut ledger["formations"]["trial"]["seats"]["author"]["history"][0]["snapshot"];
            snap["vendor"] = json!("codex");
            snap["model"] = json!("foreign");
            snap["effort"] = json!("high");
            fs::write(&path, serde_json::to_vec(&ledger).expect("legacy JSON")).expect("fixture");
        }
        let before = fs::read(&path).expect("before");
        let list = host.run("formation|list");
        let failed = &list[0]["seats"]["author"]["history"][0];
        for field in ["vendor", "model", "effort", "confirmed"] {
            assert_eq!(failed["snapshot"].get(field), Some(&Value::Null));
        }
        assert_eq!(
            failed["constraint"],
            json!({"pin": ["codex", "requested", "low"]})
        );
        assert_eq!(fs::read(&path).expect("read-only"), before);

        host.run("template|health|--name|craft|--vendor|codex|--healthy|true");
        let revoked = host.run("seat|revoke|--formation|trial|--seat|author");
        assert_eq!(revoked["snapshot"], failed["snapshot"]);
        assert_eq!(revoked["constraint"], failed["constraint"]);
        let bound = host.run("seat|bind|--formation|trial|--seat|author|--worker|later|--template|craft|--tier|standard|--confirmed|reported");
        host.run(&format!(
            "obligation|submit|--obligation|{obligation}|--binding|{}|--artifact|Done",
            bound["id"]
        ));
        host.run(&format!(
            "obligation|judge|--obligation|{obligation}|--approved|true|--detail|Checked"
        ));
        let closed = host.run("formation|close|--id|trial");
        let history = &closed["seats"]["author"]["history"];
        assert_eq!(closed["status"], "closed");
        assert_eq!(history[0], revoked);
        assert_eq!(history[1]["snapshot"], bound["snapshot"]);
        assert_eq!(history[1]["snapshot"]["vendor"], "codex");
        assert_eq!(history[1]["snapshot"]["model"], "requested");
        assert_eq!(history[1]["snapshot"]["effort"], "low");
        assert_eq!(history[1]["snapshot"]["confirmed"], "reported");

        let after = fs::read(&path).expect("closed ledger");
        assert_eq!(host.run("formation|close|--id|trial"), closed);
        let evidence = host.run(EVIDENCE);
        assert_eq!(evidence["bindings"][0]["id"], failed["id"]);
        assert_eq!(evidence["bindings"][0]["constraint"], failed["constraint"]);
        assert_eq!(evidence["bindings"][1]["confirmed_model"], "reported");
        assert_eq!(evidence["observations"][0]["delivery"], "failed");
        assert_eq!(fs::read(path).expect("still closed"), after);
    }
}

#[test]
fn reassignment() {
    let host = Host::new(true);
    let obligation = supply(&host);
    host.run("template|health|--name|craft|--vendor|codex|--healthy|false");
    let out = daemon(&host);
    assert!(!out.status.success());
    let failed = host.run(STATUS)["seats"][0]["active"]["id"].clone();
    host.run("template|health|--name|craft|--vendor|codex|--healthy|true");
    let command =
        format!("obligation|reassign|--obligation|{obligation}|--binding|{failed}|--vendor|codex");
    let path = host.home.join("ledger.json");
    let before = fs::read(&path).expect("before preview");
    let plan = host.run(&format!("{command}|--preview"));
    assert_eq!(plan.get("previous_candidate"), Some(&Value::Null));
    assert_eq!(plan["candidate"], json!(["codex", "requested", "low"]));
    assert_eq!(fs::read(&path).expect("after preview"), before);
    let token = plan["confirmation"].as_str().expect("confirmation");
    let command = format!("{command}|--confirm|{token}");
    let receipt = host.run(&command);
    assert_eq!(receipt.get("previous_candidate"), Some(&Value::Null));
    assert_eq!(receipt["last_delivery"], "failed");
    assert_eq!(host.run(&command), receipt);
    assert_eq!(host.run(STATUS)["reassignments"][0], receipt);
    let report = host.run(super::SUPPLY);
    let next = &report["bindings"][1];
    assert_eq!(next["recorded"]["pin"], plan["candidate"]);
    assert_eq!(next["selection"]["constraint"], json!({"vendor": "codex"}));
    assert_eq!(next["selection"]["source"], "reassignment");
    assert_eq!(next["selection"]["previous"], failed);
    assert_eq!(report["summary"]["known"], 1);
    assert_eq!(report["summary"]["unselected"], 1);
    let stored: Value = serde_json::from_slice(&fs::read(&path).expect("ledger")).expect("JSON");
    assert_eq!(
        stored["reassignments"][token]["previous_candidate"],
        json!(["agy", "", null])
    );
}
