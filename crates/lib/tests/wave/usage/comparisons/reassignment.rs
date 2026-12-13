use super::{AUTHOR, Fixture, Work, assign, metric, read, row, spec, task};
use crate::candidate;
use hanlin::engine::Reassign;
use hanlin::model::{Constraint, Vendor};
use hanlin::store::Store;
use serde_json::{Value, json};
use std::fs;
use tempfile::tempdir;

struct Seed {
    original: u64,
    retired: u64,
    replacement: u64,
    unrelated: u64,
    legacy: u64,
    partial: u64,
}

#[test]
fn receipt() {
    let dir = tempdir().expect("home");
    let work = tempdir().expect("separate worktree");
    let home = dir.path();
    let Seed {
        original,
        retired,
        replacement,
        unrelated,
        legacy,
        partial,
    } = Store::mutate(home, |s| {
        let mut fx = Fixture(s);
        fx.start()?;
        let mut supply = spec();
        supply.supply.push(candidate(Vendor::Codex, "stream"));
        fx.0.define(supply)?;
        let original = fx.0.assign(task("f1"))?.id;
        let mut request = assign("f1");
        request.cwd = Some(work.path().to_owned());
        request.pin = Some((Vendor::Agy, "gemini-4-hydrogen-high".into(), None));
        let retired = fx.0.bind(request)?.id;
        let initial = Work {
            seat: AUTHOR,
            binding: retired,
            obligation: original,
        };
        fx.turn(initial, 100, 12, 20)?;
        let change = Reassign {
            obligation: original,
            binding: retired,
            supply: Constraint::Vendor(Vendor::Codex),
        };
        let plan = fx.0.preview(&change)?;
        let replacement = fx.0.reassign(&change, &plan.confirmation)?.binding;
        let current = Work {
            binding: replacement,
            ..initial
        };
        fx.turn(current, 120, 13, 25)?;
        let evidence = fx.0.evidence("f1", None)?;
        let comparison = row(&evidence, "reassignment");
        assert_eq!(metric(comparison, "elapsed_ms")["change"]["amount"], 1);
        assert!(metric(comparison, "total")["change"].is_null());
        fx.begin(current, 140, "reminder")?;
        let partial = fx.finish(current, 140, 2, 4)?;
        let legacy = fx.finish(current, 150, 3, 5)?;
        fx.0.release("f1", AUTHOR, replacement)?;
        let unrelated = fx.bind(AUTHOR, "plain replacement")?;
        Ok(Seed {
            original,
            retired,
            replacement,
            unrelated,
            legacy,
            partial,
        })
    })
    .expect("seed");

    let path = home.join("ledger.json");
    let mut book: Value = serde_json::from_slice(&fs::read(&path).expect("ledger")).expect("JSON");
    let reassignments = book["reassignments"].as_object_mut().expect("records");
    let native = reassignments
        .values()
        .next()
        .expect("native reassignment")
        .clone();
    let mut skipped = native.clone();
    skipped["binding"] = unrelated.into();
    reassignments.insert("skips-intermediate-binding".into(), skipped);
    let observations = book["observations"].as_array_mut().expect("observations");
    for obs in observations
        .iter_mut()
        .filter(|obs| obs["id"] == legacy || obs["id"] == partial)
    {
        let missing = obs["id"] == legacy;
        let fields = obs.as_object_mut().expect("object");
        fields.remove("usage");
        if missing {
            fields.remove("at");
            fields.remove("elapsed_ms");
        }
    }
    fs::write(&path, serde_json::to_vec(&book).expect("serialize")).expect("fixture");

    let evidence = read(home);
    let comparisons = evidence["comparisons"].as_array().expect("array");
    assert_eq!(
        comparisons
            .iter()
            .filter(|row| row["kind"] == "reassignment")
            .count(),
        1
    );
    let comparison = row(&evidence, "reassignment");
    assert_eq!(comparison["original"], original);
    assert_eq!(comparison["before"]["binding"], retired);
    assert_eq!(comparison["after"]["binding"], replacement);
    assert_eq!(comparison["after"]["completed_turns"], 3);
    assert_eq!(comparison["after"]["unattributed_turns"], 1);
    let total = metric(comparison, "total");
    assert_eq!(total["before"], json!({"value":20,"reported_turns":1}));
    assert_eq!(total["after"], json!({"value":25,"reported_turns":1}));
    assert!(total["change"].is_null());
    let elapsed = metric(comparison, "elapsed_ms");
    assert_eq!(elapsed["after"], json!({"value":15,"reported_turns":2}));
    assert!(elapsed["change"].is_null());
    let repeated = row(&evidence, "repeat");
    assert_eq!(metric(repeated, "elapsed_ms")["change"]["amount"], 11);
    assert!(metric(repeated, "total")["after"]["value"].is_null());

    book["formations"]["f1"]["seats"][AUTHOR]["history"][0]["snapshot"]["entry"] =
        "unstarted".into();
    fs::write(path, serde_json::to_vec(&book).expect("serialize")).expect("fixture");
    let evidence = read(home);
    let comparison = row(&evidence, "reassignment");
    assert!(comparison["before"]["token_meter"].is_null());
    assert!(metric(comparison, "total")["before"]["value"].is_null());
}
