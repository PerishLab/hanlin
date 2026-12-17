mod rounds;

use super::{assign, obs, spec, task, tokens};
use hanlin::model::{Delivery, Usage};
use hanlin::store::Store;
use tempfile::tempdir;

fn measured(input: u64, cached: u64, output: u64) -> Usage {
    Usage {
        cached: Some(cached),
        written: Some(0),
        reasoning: Some(0),
        ..tokens(input, output, input + output)
    }
}

#[test]
fn rates() {
    let dir = tempdir().expect("dir");
    let home = dir.path();
    Store::mutate(home, |s| {
        s.define(spec())?;
        s.create("f1", "g", vec![("author".into(), "author".into())])?;
        let id = s.bind(assign("f1"))?.id;
        let oid = s.assign(task("f1"))?.id;
        let usage = measured(1, 0, 1);
        s.observe(obs(id, Some(oid), Delivery::Completed, Some(usage)))?;
        for (rates, amount) in [
            ("", None),
            ("input=2", None),
            ("output=3", None),
            ("input=0\noutput=0", Some(0.0)),
            ("input=0.001\noutput=0", Some(1e-9)),
        ] {
            let text = format!("[rates.\"agy:*\"]\ncurrency='USD'\n{rates}");
            std::fs::write(home.join("rates.toml"), text).expect("rates");
            let probe = hanlin::view::Probe {
                card: hanlin::view::Card::open(home, None)?,
                ..Default::default()
            };
            let report = s.report(probe.clone())?;
            let estimate = &report.estimates["USD"];
            assert_eq!(estimate.subtotal, amount);
            assert_eq!(estimate.missing, u64::from(amount.is_none()));
            let original = s.chain(probe, oid)?;
            for row in [&report, &original] {
                assert_eq!(row.tiers[0].cost, amount);
                assert_eq!(row.costs.get("USD").copied(), amount);
            }
            if amount == Some(1e-9) {
                assert!(report.render().contains("known_subtotal=0.000000001"));
                assert!(original.render().contains("estimated_cost=0.000000001"));
                assert!(
                    original
                        .render()
                        .contains("estimated costs USD=0.000000001")
                );
            }
        }
        Ok(())
    })
    .expect("rates");
}

#[test]
fn fallback() {
    let dir = tempdir().expect("dir");
    let home = dir.path();
    let usage = Usage {
        written: Some(1),
        reasoning: Some(1),
        ..measured(2, 1, 1)
    };
    for (rates, sample, amount) in [
        ("", measured(0, 0, 0), Some(0.0)),
        ("input=2", measured(1, 0, 0), Some(0.000002)),
        ("output=3", measured(0, 0, 1), Some(0.000003)),
        ("input=2\noutput=3", usage.clone(), Some(0.000007)),
        ("cached=1\nreasoning=2", usage.clone(), None),
        (
            "cached=1\ncache_write=3\nreasoning=2",
            usage,
            Some(0.000006),
        ),
    ] {
        let text = format!(
            "[rates.\"agy:*\"]\ncurrency='USD'\ninput_includes_cache_write=true\noutput_includes_reasoning=true\n{rates}"
        );
        std::fs::write(home.join("rates.toml"), text).expect("rates");
        let card = hanlin::view::Card::open(home, None).expect("card");
        let rule = card.pick(hanlin::model::Vendor::Agy, "test").expect("rule");
        assert_eq!(rule.cost(&sample), amount);
    }
}

#[test]
fn coverage() {
    let dir = tempdir().expect("dir");
    let home = dir.path();
    std::fs::write(
        home.join("rates.toml"),
        r#"
[rates."agy:*"]
currency = "CNY"
input = 2
cached = 0.2
cache_write = 0
output = 8
input_includes_cached = true
input_includes_cache_write = true
output_includes_reasoning = true
"#,
    )
    .expect("rates");
    Store::mutate(home, |s| {
        s.define(spec())?;
        s.create("f1", "g", vec![("author".into(), "author".into())])?;
        let id = s.bind(assign("f1"))?.id;
        let oid = Some(s.assign(task("f1"))?.id);
        for u in [
            measured(1_000_000, 100_000, 500_000),
            measured(100_000, 100_000, 0),
        ] {
            s.observe(obs(id, oid, Delivery::Completed, Some(u)))?;
        }
        s.observe(obs(id, oid, Delivery::Completed, None))?;
        s.observe(obs(id, oid, Delivery::Failed, None))?;
        s.observe(obs(id, oid, Delivery::Unknown, None))?;
        Ok(())
    })
    .expect("seed");
    let probe = hanlin::view::Probe {
        card: hanlin::view::Card::open(home, None).expect("card"),
        ..Default::default()
    };
    let path = home.join("ledger.json");
    let mut ledger: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
    let mut first = ledger["observations"][0].clone();
    first.as_object_mut().expect("object").remove("at");
    ledger["observations"]
        .as_array_mut()
        .expect("array")
        .insert(0, first);
    let write = |ledger: &serde_json::Value| {
        let bytes = serde_json::to_vec(ledger).expect("encode");
        std::fs::write(&path, &bytes).expect("legacy");
        let report = Store::read(home)
            .expect("store")
            .report(probe.clone())
            .expect("report");
        assert_eq!(std::fs::read(&path).expect("after"), bytes);
        report
    };
    let partial = write(&ledger);
    assert_eq!(
        (partial.priced, partial.stats.failed, partial.stats.unknown),
        (3, 1, 1)
    );
    assert!(partial.costs.is_empty() && partial.tiers[0].cost.is_none());
    assert!(
        partial
            .render()
            .contains("estimated=2/3 missing=1 known_subtotal=5.84")
    );
    for invalid in [
        measured(10, 11, 0),
        Usage {
            written: Some(2),
            ..measured(10, 9, 0)
        },
        Usage {
            reasoning: Some(2),
            ..measured(10, 1, 1)
        },
        Usage {
            cached: None,
            ..measured(10, 0, 1)
        },
        Usage {
            output: None,
            ..measured(10, 0, 1)
        },
    ] {
        ledger["observations"][3]["usage"] = serde_json::json!(invalid);
        assert_eq!(write(&ledger).estimates, partial.estimates);
    }
    ledger["observations"][3]["usage"] = serde_json::json!(measured(0, 0, 0));
    let full = write(&ledger);
    assert_eq!(full.estimates["CNY"].estimated, 3);
    assert_eq!(full.costs["CNY"], 5.84);
}

#[test]
fn currencies() {
    let dir = tempdir().expect("dir");
    let home = dir.path();
    std::fs::write(
        home.join("rates.toml"),
        r#"
[rates."agy:*"]
currency = "USD"
input = 0
input_includes_cached = false
output = 0
[rates."agy:gemini-4-hydrogen-high"]
currency = "CNY"
input = 2
cached = 1
cache_write = 3
output = 8
reasoning = 4
input_includes_cached = false
input_includes_cache_write = false
output_includes_reasoning = false
"#,
    )
    .expect("rates");
    Store::mutate(home, |s| {
        s.define(spec())?;
        s.create("f1", "g", vec![("author".into(), "author".into())])?;
        let oid = Some(s.assign(task("f1"))?.id);
        for model in ["gemini-4-hydrogen-high", "gemini-4-argon-medium"] {
            let mut template = spec();
            template.supply[0].model = model.into();
            s.define(template)?;
            let id = s.bind(assign("f1"))?.id;
            let usage = Usage {
                written: Some(2),
                reasoning: Some(3),
                ..measured(1, 2, 1)
            };
            s.observe(obs(id, oid, Delivery::Completed, Some(usage)))?;
            s.release("f1", "author", id)?;
        }
        let report = s.report(hanlin::view::Probe {
            card: hanlin::view::Card::open(home, None)?,
            formation: Some("f1".into()),
            ..Default::default()
        })?;
        assert_eq!(report.costs["CNY"], 0.00003);
        assert_eq!(report.costs["USD"], 0.0);
        Ok(())
    })
    .expect("currencies");
}
