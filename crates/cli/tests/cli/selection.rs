mod history;
mod receipt;

use super::{Host, s};
use serde_json::{Value, json};
use std::fs;

const SUPPLY: &str = "formation|supply|--id|trial";
const STATUS: &str = "status|--formation|trial";
const EVIDENCE: &str = "formation|review-evidence|--id|trial";
const EVALUATIONS: &str = "obligation|evaluations|--formation|trial";
const USAGE: &str = "usage|--formation|trial";

fn supply(host: &Host) -> Value {
    host.run("template|set|--name|standby|--supply|codex:spare");
    host.run("template|set|--name|craft|--supply|codex:requested@low");
    let out = host.comm(
        "trial",
        &host.work,
        "craft",
        &[
            "--no-serve",
            "--caller",
            "none",
            "--no-origin",
            "--pin",
            "codex:requested@low",
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice::<Value>(&out.stdout).expect("commission")["waiting"][0]["id"].clone()
}

fn daemon(host: &Host) -> std::process::Output {
    let absent = host.home.join("absent.py");
    host.command()
        .env("HANLIN_MOCK_CODEX", host.home.join("codex.py"))
        .env("HANLIN_MOCK_AGY", &absent)
        .env("HANLIN_MOCK_GROK", &absent)
        .args([
            "--home",
            s(&host.home),
            "--json",
            "serve",
            "--formation",
            "trial",
            "--cwd",
            s(&host.work),
            "--template",
            "standby",
            "--idle",
            "1",
        ])
        .output()
        .expect("serve")
}

#[test]
fn unselected() {
    for (changes, reason, legacy) in [
        (
            &[
                "template|remove|--name|craft",
                "template|set|--name|craft|--tier|light|--supply|codex:other",
            ][..],
            "tier standard not configured",
            json!({"vendor": "agy", "model": "", "effort": null}),
        ),
        (
            &["template|set|--name|craft|--supply|grok:foreign"][..],
            "pinned candidate not healthy",
            json!({"vendor": "grok", "model": "foreign", "effort": null}),
        ),
        (
            &["template|health|--name|craft|--vendor|codex|--healthy|false"][..],
            "pinned candidate not healthy",
            json!({"vendor": "codex", "model": "requested", "effort": "low"}),
        ),
    ] {
        let host = Host::new(true);
        let obligation = supply(&host);
        for change in changes {
            host.run(change);
        }
        let out = daemon(&host);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && stderr.contains(reason), "{stderr}");

        host.run("formation|create|--id|control|--goal|Control|--seat|author:author");
        let path = host.home.join("ledger.json");
        let mut ledger: Value =
            serde_json::from_slice(&fs::read(&path).expect("ledger")).expect("ledger JSON");
        let current = &host.run(STATUS)["seats"][0]["active"];
        assert_eq!(
            current["constraint"],
            json!({"pin": ["codex", "requested", "low"]})
        );
        let binding = &mut ledger["formations"]["trial"]["seats"]["author"]["history"][0];
        assert_eq!(binding["snapshot"]["model"], "");
        assert_eq!(binding["snapshot"]["effort"], Value::Null);
        check(&host, &obligation, "not_performed");

        binding
            .as_object_mut()
            .expect("binding")
            .remove("constraint");
        for (field, value) in legacy.as_object().expect("legacy candidate") {
            binding["snapshot"][field] = value.clone();
        }
        ledger["obligations"][obligation.to_string()]
            .as_object_mut()
            .expect("original")
            .remove("dispatcher");
        let old = serde_json::to_vec(&ledger).expect("legacy ledger");
        fs::write(&path, &old).expect("isolated legacy ledger");
        check(&host, &obligation, "historical");
        assert_eq!(fs::read(path).expect("read-only ledger"), old);
    }
}

fn check(host: &Host, obligation: &Value, result: &str) {
    let status = host.run(STATUS);
    serde_json::from_value::<hanlin::model::View>(status.clone()).expect("typed status");
    let current = &status["seats"][0]["active"];
    let choices = host.run(SUPPLY);
    assert_eq!(choices["summary"]["known"], 0);
    assert_eq!(choices["summary"]["unselected"], 1);
    assert_eq!(choices["summary"]["ratio"], Value::Null);
    let row = &choices["bindings"][0];
    assert_eq!(row["candidate"], Value::Null);
    assert_eq!(row["recorded"], current["constraint"]);
    assert_eq!(row["selection"], Value::Null);
    let snapshot = &current["snapshot"];
    assert_eq!(snapshot["entry"], "unstarted");
    assert_eq!(snapshot["template"], "craft");
    assert_eq!(snapshot["tier"], "standard");
    for field in ["vendor", "model", "effort", "confirmed"] {
        assert_eq!(snapshot.get(field), Some(&Value::Null));
    }
    let receipt = &status["unknowns"][0];
    assert_eq!(receipt["binding"], current["id"]);
    assert_eq!(receipt["obligation"], *obligation);
    assert_eq!(receipt["delivery"], "failed");
    assert_eq!(
        status["progress"][0]["current_failure"]["id"],
        receipt["id"]
    );
    let waiting = host.run("wait|--formation|trial|--settled|--timeout|1");
    assert_eq!(waiting["unknowns"][0]["id"], receipt["id"]);
    let evidence = host.run(EVIDENCE);
    assert_eq!(evidence["comparisons"], json!([]));
    let bound = &evidence["bindings"][0];
    assert_eq!(bound["id"], current["id"]);
    assert_eq!(bound["constraint"], current["constraint"]);
    assert_eq!(bound["tier"], "standard");
    for field in ["vendor", "request_model", "effort", "confirmed_model"] {
        assert_eq!(bound.get(field), Some(&Value::Null));
    }
    assert_eq!(evidence["observations"][0], *receipt);

    let report = host.run(EVALUATIONS);
    assert_eq!(report["enrolled"], 1);
    assert_eq!(report["counts"]["samples"], 1);
    assert_eq!(report["counts"]["performed"], 0);
    assert_eq!(report["counts"]["default_pass"], 0);
    assert_eq!(report["slices"], json!([]));
    let sample = &report["samples"][0];
    assert_eq!(sample["binding"], current["id"]);
    assert_eq!(sample["original"], *obligation);
    assert_eq!(sample["result"], result);
    assert_eq!(sample["band"], Value::Null);
    assert_eq!(sample["evidence"]["receipts"][0]["id"], receipt["id"]);

    let usage = host.run(USAGE);
    assert_eq!(usage["failed"], 1);
    assert_eq!(usage["tokens"], Value::Null);
    assert_eq!(usage["by_tier"], json!([]));
    assert_eq!(usage["by_vendor"].as_object().expect("vendor").len(), 1);
    assert_eq!(usage["by_vendor"]["unknown"]["failed"], 1);
    assert_eq!(host.run(&format!("{USAGE}|--tier|standard"))["failed"], 1);
    for vendor in ["agy", "grok", "codex"] {
        assert_eq!(host.run(&format!("{USAGE}|--vendor|{vendor}"))["failed"], 0);
    }
    let chain = host.run(&format!("usage|--original|{obligation}"));
    assert_eq!(chain["by_binding"][current["id"].to_string()]["failed"], 1);
    assert_eq!(chain["by_tier"], json!([]));
    let shared = host.run(&format!("{USAGE}|--formation|control"));
    assert_eq!(shared["by_formation"]["trial"]["failed"], 1);
    assert_eq!(shared["by_vendor"], usage["by_vendor"]);
    assert_eq!(shared["reconciliation"]["meters"], json!([]));
}

#[test]
fn selected() {
    let host = Host::new(true);
    let obligation = supply(&host);
    host.run("template|set|--name|craft|--supply|grok:foreign|--supply|codex:requested@low");
    daemon(&host);
    let status = host.run(STATUS);
    let receipt = &status["unknowns"][0];
    assert_eq!(receipt["delivery"], "failed", "{status}");
    let binding = &status["seats"][0]["active"];
    assert_eq!(receipt["binding"], binding["id"]);
    assert_eq!(receipt["obligation"], obligation);
    assert_eq!(binding["snapshot"]["vendor"], "codex");
    assert_eq!(binding["snapshot"]["model"], "requested");
    let evidence = host.run(EVIDENCE);
    assert_eq!(evidence["bindings"][0]["vendor"], "codex");
    assert_eq!(evidence["bindings"][0]["request_model"], "requested");
    assert_eq!(evidence["bindings"][0]["effort"], "low");
    assert_eq!(evidence["bindings"][0]["confirmed_model"], Value::Null);

    let choices = host.run(SUPPLY);
    let evidence = &choices["bindings"][0]["selection"];
    assert_eq!(evidence["source"], "seat");
    assert_eq!(
        evidence["constraint"],
        json!({"pin": ["codex", "requested", "low"]})
    );
    assert_eq!(evidence["excluded"], json!({"pin": 1}));
    assert_eq!(choices["summary"]["known"], 1);
    let failed = host.run(EVALUATIONS);
    let slice = &failed["slices"][0];
    assert_eq!(slice["band"]["requested_model"], "requested");
    assert_eq!(slice["band"]["actual_model"], Value::Null);
    assert_eq!(slice["counts"]["not_performed"], 1);
    let usage = host.run(USAGE);
    assert_eq!(usage["failed"], 1);
    assert_eq!(usage["by_vendor"]["codex"]["failed"], 1);

    host.run(&format!(
        "seat|release|--formation|trial|--seat|author|--binding|{}",
        binding["id"]
    ));
    let next = host.run("seat|bind|--formation|trial|--seat|author|--worker|next|--template|craft|--tier|standard|--confirmed|reported");
    for delivery in ["started", "completed"] {
        host.run(&format!("observe|--formation|trial|--seat|author|--obligation|{obligation}|--binding|{}|--delivery|{delivery}|--detail|backend receipt", next["id"]));
    }
    let report = host.run(EVALUATIONS);
    assert_eq!(report["enrolled"], 1);
    assert_eq!(report["counts"]["samples"], 2);
    assert_eq!(report["counts"]["performed"], 1);
    assert_eq!(report["counts"]["default_pass"], 1);
    assert_eq!(report["slices"][0], *slice);
    assert_eq!(report["slices"][1]["band"]["actual_model"], "reported");
    assert_eq!(report["slices"][1]["counts"]["performed"], 1);
    let usage = host.run(USAGE);
    assert_eq!(usage["by_tier"][0]["failed"], 1);
    assert_eq!(usage["by_tier"][0]["completed"], 1);
    assert_eq!(usage["by_tier"][0]["unreported"], 1);
    assert_eq!(usage["by_tier"][0]["tokens"], Value::Null);
}
