mod fixture;

use fixture::seed;
use hanlin::model::{Tier, Vendor};
use hanlin::store::Store;
use hanlin::view::{Card, Probe};
use serde_json::Value;
use std::fs;
use tempfile::tempdir;

#[test]
fn reconciliation() {
    let dir = tempdir().expect("tempdir");
    let home = dir.path();
    seed(home).expect("seed");
    fs::write(
        home.join("rates.toml"),
        r#"
[[rates]]
match = "agy:gemini-*"
billing = "metered"
currency = "CNY"
input = 2.0
input_includes_cached = false
input_includes_cache_write = false
output_includes_reasoning = false

[[rates]]
match = "codex:*"
billing = "subscription"
"#,
    )
    .expect("rates");
    let path = home.join("ledger.json");
    let mut fixture: Value =
        serde_json::from_slice(&fs::read(&path).expect("ledger")).expect("json");
    let observations = fixture["observations"]
        .as_array_mut()
        .expect("observations");
    let duplicate = observations[4].clone();
    observations.insert(5, duplicate);
    let mut legacy = observations
        .iter()
        .find(|item| item["at"] == 20)
        .expect("missing")
        .clone();
    legacy["at"] = Value::Null;
    legacy["binding"] = 0.into();
    legacy["obligation"] = observations[0]["obligation"].clone();
    legacy["id"] = 900.into();
    observations.push(legacy.clone());
    legacy["at"] = 15.into();
    legacy["id"] = 901.into();
    observations.push(legacy);
    let before = serde_json::to_vec(&fixture).expect("fixture");
    fs::write(&path, &before).expect("write fixture");
    let store = Store::read(home).expect("read");
    let selected = || {
        ["f1", "f2", "empty"]
            .map(str::to_owned)
            .into_iter()
            .collect()
    };
    let probe = Probe {
        since: Some(10),
        until: Some(20),
        card: Card::open(home, None).expect("card"),
        ..Probe::default()
    };
    let report = store.reconcile(probe.clone(), selected()).expect("report");
    let text = report.render();
    assert!(
        text.contains("by_seat f2") && text.contains("upstream_reason=unknown"),
        "{text}"
    );
    assert!(
        text.contains("handoff") && text.contains("busy_appends="),
        "{text}"
    );
    assert!(
        !text.contains("private") && !text.contains("outside"),
        "{text}"
    );
    let report = serde_json::to_value(report).expect("json");
    let audit = &report["reconciliation"];
    let turns = audit["turns"].as_array().expect("turns");
    assert_eq!(report["completed"], 8);
    assert_eq!(report["reported"], 5);
    assert_eq!(report["unreported"], 3);
    assert_eq!(report["failed"], 2);
    assert_eq!(report["tokens"]["input"], 660);
    assert_eq!(report["tokens"]["cached"], 315);
    assert_eq!(report["tokens"]["total"], 369);
    assert_eq!(report["by_formation"]["empty"]["completed"], 0);
    assert_eq!(report["by_vendor"]["unknown"]["completed"], 1);
    assert_eq!(report["by_duty"]["verify"]["completed"], 2);
    assert_eq!(report["by_duty"]["unknown"]["completed"], 1);
    assert_eq!(report["deliveries"]["approved"], 1);
    assert_eq!(audit["by_delivery_state"]["approved"]["completed"], 4);
    assert_eq!(audit["excluded"]["duplicate_observations"], 1);
    assert_eq!(audit["excluded"]["completed_without_time"], 1);
    assert_eq!(report["accounting"]["raw_field_turns"]["total"], 3);
    assert_eq!(report["accounting"]["raw_field_turns"]["reasoning"], 4);
    assert_eq!(
        report["by_vendor"]["codex"]["accounting"]["comparable"]["input"]["tokens"],
        350
    );
    assert_eq!(
        audit["by_delivery_state"]["approved"]["accounting"]["comparable"]["input"]["tokens"],
        250
    );
    assert_eq!(
        report["by_duty"]["verify"]["accounting"]["comparable"]["output"]["tokens"],
        10
    );
    let accounting = &report["accounting"]["comparable"];
    assert_eq!(
        accounting["input"],
        serde_json::json!({"tokens":450,"turns":4})
    );
    assert_eq!(
        accounting["output"],
        serde_json::json!({"tokens":82,"turns":5})
    );
    assert_eq!(
        accounting["uncached"],
        serde_json::json!({"tokens":80,"turns":3})
    );
    assert_eq!(turns[0]["comparable"]["input"], 100);
    assert_eq!(turns[0]["comparable"]["output"], 10);
    assert_eq!(turns[0]["billing"], "priced");
    assert_eq!(turns[1]["comparable"]["input"], 100);
    assert_eq!(turns[1]["comparable"]["output"], 30);
    assert_eq!(turns[1]["attribution"]["kind"], "handoff");
    assert_eq!(turns[1]["billing"], "subscription");
    assert_eq!(turns[2]["attribution"]["kind"], "reminder");
    assert_eq!(turns[2]["missing"]["observation"], "no_token_fields");
    assert_eq!(turns[2]["missing"]["upstream_reason"], "unknown");
    assert_eq!(turns[3]["attribution"]["kind"], "retry");
    assert!(turns[3]["comparable"]["uncached"].is_null());
    assert_eq!(turns[4]["attribution"]["kind"], "unattributed");
    assert_eq!(
        turns[4]["attribution"]["busy_appends"]
            .as_array()
            .expect("evidence")
            .len(),
        1
    );
    assert_eq!(turns[5]["billing"], "unpriced");
    assert!(turns[5]["comparable"]["input"].is_null());
    assert_eq!(turns[6]["missing"]["observation"], "usage_absent");
    assert!(report.get("costs").is_none());
    assert!(
        report["by_tier"]
            .as_array()
            .expect("tiers")
            .iter()
            .all(|row| row.get("cost").is_none())
    );

    let filtered = store
        .reconcile(
            Probe {
                vendor: Some(Vendor::Codex),
                tier: Some(Tier::Heavy),
                ..probe
            },
            selected(),
        )
        .expect("filtered");
    let filtered = serde_json::to_value(filtered).expect("json");
    assert_eq!(filtered["completed"], 4);
    assert_eq!(
        filtered["reconciliation"]["excluded"]["completed_without_binding"],
        1
    );
    assert_eq!(
        filtered["reconciliation"]["turns"][0]["attribution"]["kind"],
        "handoff"
    );
    let all = store.reconcile(Probe::default(), selected()).expect("full");
    let all = serde_json::to_value(all).expect("json");
    let invalid = &all["reconciliation"]["turns"][5];
    assert_eq!(invalid["usage"]["cached"], 9);
    assert!(invalid["comparable"]["input"].is_null() && invalid["comparable"]["output"].is_null());
    assert_eq!(fs::read(path).expect("read back"), before);
}
