use super::{Delivery, Store, assign, obs, spec, task, tempdir};
use hanlin::adaptor::santi::meter::usage;
use hanlin::model::Vendor;
use hanlin::view::{Card, Probe};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const RATES: &str = "cached=1\ncache_write=3\nreasoning=2";
const EQUAL: &str = "cached=2\ncache_write=2\nreasoning=4";

fn sample() -> Value {
    json!({
        "input": 50, "cached": 0, "cache_write": 0,
        "output": 15, "reasoning": 0, "total_tokens": 70
    })
}

fn check(second: Value, included: bool, rates: &str, amount: Option<f64>) {
    let first = json!({
        "input": 100, "cached": 20, "cache_write": 5, "output": 30, "reasoning": 5
    });
    let runtime = json!({"thinking": [
        {"turn": "t", "round": {"usage": first}},
        {"turn": "t", "rounds": [{"usage": second}]},
        {"turn": "other", "round": {}}
    ]});
    let measured = usage(&runtime, &BTreeSet::from(["t".to_owned()]));
    let dir = tempdir().expect("dir");
    let home = dir.path();
    let text = format!(
        r#"[rates."santi:*"]
currency="USD"
input=2
output=4
input_includes_cached={included}
input_includes_cache_write={included}
output_includes_reasoning={included}
{rates}"#
    );
    std::fs::write(home.join("rates.toml"), text).expect("rates");
    Store::mutate(home, |s| {
        let mut template = spec();
        template.supply[0].vendor = Vendor::Santi;
        template.supply[0].model = "teamo/mimo/execution".into();
        s.define(template)?;
        s.create("f1", "g", vec![("author".into(), "author".into())])?;
        let id = s.bind(assign("f1"))?.id;
        let oid = s.assign(task("f1"))?.id;
        s.observe(obs(id, Some(oid), Delivery::Completed, measured.clone()))?;
        let probe = Probe {
            card: Card::open(home, None)?,
            ..Default::default()
        };
        let report = s.report(probe.clone())?;
        let estimate = &report.estimates["USD"];
        assert_eq!(estimate.subtotal, amount);
        assert_eq!(estimate.missing, u64::from(amount.is_none()));
        for row in [report, s.chain(probe, oid)?] {
            assert_eq!(row.stats.completed, 1);
            assert_eq!(row.stats.tokens, measured);
            assert_eq!(row.tiers[0].cost, amount);
            assert_eq!(row.costs.get("USD").copied(), amount);
        }
        Ok(())
    })
    .expect("reports");
}

#[test]
fn partial() {
    for field in ["input", "output", "cached", "cache_write", "reasoning"] {
        let mut second = sample();
        second.as_object_mut().unwrap().remove(field);
        check(second.clone(), true, RATES, None);
        check(second, false, RATES, None);
    }
    check(Value::Null, true, RATES, None);
}

#[test]
fn complete() {
    check(sample(), true, RATES, Some(0.000455));
    check(sample(), false, RATES, Some(0.000525));
    let second = json!({
        "input": 50, "cached": 10, "cache_write": 3, "output": 15, "reasoning": 2
    });
    check(second, true, RATES, Some(0.000444));
}

#[test]
fn equal() {
    let second = json!({"input": 50, "output": 15});
    check(second.clone(), true, EQUAL, Some(0.00048));
    check(second, false, EQUAL, None);
}
