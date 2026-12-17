mod delay;

use super::*;
use hanlin::model::{Delivery, Observation, Usage};
use hanlin::store::Store;
use std::process::Command;

fn item(binding: u64, oid: u64, usage: Option<Usage>, elapsed: Option<u64>) -> Observation {
    Observation {
        id: 0,
        formation: "alpha".into(),
        seat: "author".into(),
        binding,
        obligation: Some(oid),
        delivery: Delivery::Completed,
        detail: "turn completed".into(),
        usage,
        elapsed,
        at: None,
    }
}

#[test]
fn help() {
    let out = Command::new(env!("CARGO_BIN_EXE_hanlin"))
        .args(["usage", "--help"])
        .output()
        .expect("help");
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("--formation"), "{stdout}");
    assert!(stdout.contains("--since"), "{stdout}");
    assert!(stdout.contains("--until"), "{stdout}");
    assert!(stdout.contains("--vendor"), "{stdout}");
    assert!(stdout.contains("--tier"), "{stdout}");
    assert!(stdout.contains("--rates"), "{stdout}");
    assert!(stdout.contains("--responsibility"), "{stdout}");
    assert!(stdout.contains("token"), "{stdout}");
    assert!(stdout.contains("rates.toml"), "{stdout}");
    assert!(stdout.contains("known_subtotal") && stdout.contains("rate_source"));
}

#[test]
fn aggregate() {
    let h = Host::new(true);
    h.run("template|set|--name|solo|--supply|agy:gemini-4-argon-medium");
    h.run("formation|create|--id|alpha|--goal|g|--seat|author:author");
    h.run("formation|create|--id|beta|--goal|g|--seat|author:author");
    let b1 = h.run(
        "seat|bind|--tier|standard|--formation|alpha|--seat|author|--worker|w1|--template|solo|--entry|agy-acp",
    );
    let b2 = h.run(
        "seat|bind|--tier|standard|--formation|beta|--seat|author|--worker|w2|--template|solo|--entry|agy-acp",
    );
    let o1 =
        h.run("obligation|assign|--formation|alpha|--seat|author|--duty|implement|--summary|s");
    let o2 = h.run("obligation|assign|--formation|beta|--seat|author|--duty|verify|--summary|v");
    let bid1 = b1["id"].as_u64().expect("b1");
    let bid2 = b2["id"].as_u64().expect("b2");
    let oid1 = o1["id"].as_u64().expect("o1");
    let oid2 = o2["id"].as_u64().expect("o2");
    Store::mutate(&h.home, |s| {
        s.observe(item(
            bid1,
            oid1,
            Some(Usage {
                input: Some(10),
                cached: Some(2),
                output: Some(4),
                reasoning: None,
                written: None,
                total: Some(16),
            }),
            Some(80),
        ))?;
        s.observe(item(bid1, oid1, None, Some(20)))?;
        let mut other = item(bid2, oid2, None, Some(5));
        other.formation = "beta".into();
        s.observe(other)?;
        Ok(())
    })
    .expect("seed");
    let ledger = h.home.join("ledger.json");
    let before = fs::read(&ledger).expect("before");
    let rev = serde_json::from_slice::<Value>(&before).expect("j")["revision"].clone();
    let all = h.run("usage");
    assert_eq!(all["completed"], 3);
    assert_eq!(all["reported"], 1);
    assert_eq!(all["unreported"], 2);
    assert_eq!(all["elapsed_ms"], 105);
    assert_eq!(all["tokens"]["input"], 10);
    assert_eq!(all["tokens"]["total"], 16);
    assert_eq!(all["duties"]["implement"], 1);
    assert_eq!(all["duties"]["verify"], 1);
    assert_eq!(all["by_formation"]["beta"]["reported"], 0);
    assert!(all["by_formation"]["beta"]["tokens"].is_null());
    let scoped = h.run("usage|--formation|alpha");
    assert_eq!(scoped["formation"], "alpha");
    assert_eq!(scoped["completed"], 2);
    assert_eq!(scoped["reported"], 1);
    assert!(scoped.get("by_seat").is_some());
    assert!(scoped.get("by_formation").is_none());
    assert!(scoped.get("responsibility").is_none());
    assert!(scoped.get("reconciliation").is_none());
    let lock = h.home.join("ledger.lock");
    fs::remove_file(&lock).expect("remove fixture lock");
    let selected = h.run("usage|--formation|beta|--formation|alpha|--formation|alpha");
    assert!(!lock.exists());
    assert_eq!(selected["completed"], 3);
    assert_eq!(selected["tokens"], all["tokens"]);
    assert_eq!(
        selected["reconciliation"]["selected_formations"],
        serde_json::json!(["alpha", "beta"])
    );
    assert_eq!(
        selected["reconciliation"]["by_seat"]["alpha"]["author"]["completed"],
        2
    );
    assert_eq!(
        selected["reconciliation"]["by_seat"]["beta"]["author"]["unreported"],
        1
    );
    assert_eq!(selected, h.run("usage|--formation|alpha|--formation|beta"));
    let evidence = h.run("usage|--formation|alpha|--responsibility");
    assert_eq!(evidence["completed"], scoped["completed"]);
    assert_eq!(evidence["responsibility"]["enrolled"], 1);
    assert_eq!(evidence["responsibility"]["counts"]["unsettled"], 1);
    assert_eq!(evidence["responsibility"]["chains"][0]["original"], oid1);
    assert!(evidence["responsibility"]["chains"][0]["delivery"].is_null());
    h.deny("usage|--responsibility", "--formation");
    h.deny(
        "usage|--formation|beta|--formation|alpha|--responsibility",
        "exactly one",
    );
    h.deny(
        "usage|--formation|alpha|--formation|ghost",
        "unknown formation: ghost",
    );
    h.deny(
        "usage|--formation|alpha|--formation|beta|--since|20|--until|10",
        "since must be at or before until",
    );
    h.deny(
        "usage|--formation|alpha|--responsibility|--since|20|--until|10",
        "since must be at or before until",
    );
    let text = h
        .command()
        .args([
            "--home",
            s(&h.home),
            "usage",
            "--formation",
            "beta",
            "--responsibility",
        ])
        .output()
        .expect("text");
    assert!(text.status.success());
    let body = String::from_utf8_lossy(&text.stdout);
    assert!(body.contains("unreported"), "{body}");
    assert!(body.contains("by_seat"), "{body}");
    assert!(body.contains("other_obligations"), "{body}");
    estimates(&h, oid1);
    assert_eq!(fs::read(&ledger).expect("after"), before);
    let after = serde_json::from_slice::<Value>(&before).expect("j2");
    assert_eq!(after["revision"], rev);
    h.deny("usage|--formation|ghost", "unknown formation");
    h.deny("usage|--rates|/no/such/rates.toml", "missing");
    let text = h
        .command()
        .args(["--home", s(&h.home), "usage", "--pretty"])
        .output()
        .expect("pretty");
    assert!(text.status.success());
}

fn estimates(h: &Host, oid: u64) {
    let rates = h.home.join("rates.toml");
    let missing = h.run("usage");
    assert_eq!(missing["rate_source"], "default_missing");
    assert_eq!(missing["unpriced_turns"], 3);
    assert!(missing.get("estimates").is_none());
    fs::write(
        &rates,
        "[rates.\"agy:*\"]\ncurrency='USD'\ninput=2\ncached=1\noutput=8",
    )
    .expect("rates");
    let all = h.run("usage");
    assert_eq!(all["rate_source"], "default_loaded");
    assert_eq!(all["priced_turns"], 3);
    assert_eq!(
        all["estimates"]["USD"],
        serde_json::json!({
            "matched":3, "estimated":1, "missing":2, "known_subtotal":0.00005
        })
    );
    assert!(all.get("costs").is_none());
    assert!(all["by_tier"][0].get("cost").is_none());
    assert!(!all.to_string().contains(s(&h.home)));
    let beta = h.run("usage|--formation|beta");
    assert_eq!(beta["estimates"]["USD"]["estimated"], 0);
    assert!(beta["estimates"]["USD"]["known_subtotal"].is_null());
    let chain = h.run(&format!("usage|--original|{oid}"));
    assert!(chain.get("costs").is_none());
    assert!(chain["by_tier"][0].get("cost").is_none());
    let set = h.run("usage|--formation|alpha|--formation|beta");
    assert_eq!(set["priced_turns"], 3);
    assert!(set.get("estimates").is_none());
    assert!(set.get("costs").is_none());
    let text = h
        .command()
        .env("HANLIN_HOME", &h.home)
        .args(["usage", "--formation", "alpha"])
        .output()
        .expect("report");
    assert!(text.status.success());
    let body = String::from_utf8_lossy(&text.stdout);
    assert!(body.contains("rate_source=default_loaded"), "{body}");
    assert!(
        body.contains("estimate USD estimated=1/2 missing=1 known_subtotal=0.00005"),
        "{body}"
    );
    let extra = h.work.join("alternate.toml");
    fs::write(&extra, "[rates.\"agy:*\"]\nbilling='subscription'").expect("subscription");
    let explicit = h.run(&format!("usage|--rates|{}", s(&extra)));
    assert_eq!(explicit["rate_source"], "explicit_loaded");
    assert_eq!(explicit["subscription_turns"], 3);
    assert!(explicit.get("estimates").is_none());
    fs::write(&extra, "input = BAD_RATE").expect("bad");
    let out = h.call(&["usage", "--rates", s(&extra)]);
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("parse rate card"), "{error}");
    assert!(!error.contains("BAD_RATE") && !error.contains(s(&extra)));
}

#[test]
fn quality() {
    let h = Host::new(true);
    h.run("formation|create|--id|alpha|--goal|g|--seat|author:author|--verify-default");
    let ob =
        h.run("obligation|assign|--formation|alpha|--seat|author|--duty|implement|--summary|s");
    let id = &ob["id"];
    h.run(&format!(
        "obligation|judge|--obligation|{id}|--approved|true|--detail|approved"
    ));
    let quality = &h.run("usage|--formation|alpha")["deliveries"];
    assert_eq!(quality["unattributed"], 1);
    assert_eq!(quality["independent"], 0);
    let expected = serde_json::json!({
        "settled": 1, "approved": 1, "rejected": 0, "first_pass": 1,
        "repairs": 0, "independent": 0,
    });
    assert_eq!(quality["by_configuration"]["automatic"], expected);
    assert_eq!(quality["by_path"]["direct"], expected);
    let text = h
        .command()
        .args(["--home", s(&h.home), "usage", "--formation", "alpha"])
        .output()
        .unwrap();
    assert!(text.status.success());
    let body = String::from_utf8_lossy(&text.stdout);
    assert!(body.contains("unattributed=1 independent=0"));
    for label in ["by_configuration automatic", "by_path direct"] {
        assert!(
            body.contains(&format!(
                "{label} settled=1 approved=1 rejected=0 first_pass=1 repairs=0 independent=0"
            )),
            "{body}"
        );
    }
    let scoped = h.run(&format!("usage|--original|{id}|--vendor|agy"));
    assert_eq!(scoped["deliveries"]["settled"], 0);
}
