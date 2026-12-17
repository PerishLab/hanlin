use super::{Host, Value, fs, s};
use serde_json::json;

struct Cycle {
    root: Value,
    verify: Value,
    event: Value,
    repair: Value,
}

fn reject(host: &Host, name: &str, delay: Option<u64>) -> Cycle {
    host.run(&format!(
        "formation|create|--id|{name}|--goal|g|--seat|author:author|--seat|verifier:verifier"
    ));
    let assign = format!("obligation|assign|--formation|{name}|--summary|private");
    let root = host.run(&format!("{assign}|--seat|author|--duty|implement"))["id"].clone();
    let verify = host.run(&format!(
        "{assign}|--seat|verifier|--duty|verify|--against|{root}"
    ))["id"]
        .clone();
    host.run(&format!(
        "obligation|judge|--obligation|{verify}|--approved|false|--detail|private reason"
    ));
    let repair = delay.map_or(Value::Null, |_| {
        host.run(&format!(
            "{assign}|--seat|author|--duty|repair|--against|{verify}"
        ))["id"]
            .clone()
    });
    let path = host.home.join("ledger.json");
    let mut book: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let event = book["transitions"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap();
    event["at"] = json!(1000);
    let id = event["id"].clone();
    book["obligations"][root.to_string()]["created"] = json!(10);
    if let Some(ms) = delay {
        book["obligations"][repair.to_string()]["created"] = json!(1000 + ms);
    }
    fs::write(path, serde_json::to_vec(&book).unwrap()).unwrap();
    Cycle {
        root,
        verify,
        event: id,
        repair,
    }
}

#[test]
fn selection() {
    let h = Host::new(true);
    let Cycle {
        root,
        verify,
        event,
        repair,
    } = reject(&h, "alpha", Some(27818392));
    reject(&h, "beta", Some(0));
    reject(&h, "gamma", None);
    reject(&h, "outside", Some(99999999));
    let path = h.home.join("ledger.json");
    let before = fs::read(&path).unwrap();
    let multi = "usage|--formation|gamma|--formation|alpha|--formation|beta|--formation|alpha";
    let report = h.run(&format!(
        "{multi}|--since|10|--until|10|--vendor|agy|--tier|standard"
    ));
    let summary = &report["rejection_to_repair"];
    assert_eq!(summary["rejected_verifies"], 3);
    assert_eq!(summary["computed"], 2);
    assert_eq!(summary["unpaired"], 1);
    assert_eq!(summary["coverage"], json!(2.0 / 3.0));
    assert_eq!(summary["p50_ms"], 0);
    assert_eq!(summary["p90_ms"], 27818392);
    assert_eq!(summary["max_ms"], 27818392);
    let rows = &summary["intervals"];
    assert_eq!(rows[0]["formation"], "alpha");
    assert_eq!(rows[0]["original"], root);
    assert_eq!(rows[0]["verify"], verify);
    assert_eq!(rows[0]["start"], json!({"id":event, "at":1000}));
    assert_eq!(rows[0]["end"], json!({"id":repair, "at":27819392}));
    assert_eq!(rows[1]["duration_ms"], 0);
    assert_eq!(rows[1]["state"], "computed");
    assert_eq!(rows[2]["state"], "unpaired");
    assert_eq!(rows[2]["duration_ms"], Value::Null);
    let single = h.run(&format!("usage|--original|{root}"));
    assert_eq!(single["rejection_to_repair"]["intervals"], json!([rows[0]]));
    let empty = h.run(&format!("{multi}|--until|9"));
    assert_eq!(empty["rejection_to_repair"]["rejected_verifies"], 0);
    assert_eq!(empty["rejection_to_repair"]["max_ms"], Value::Null);
    let out = h
        .command()
        .args([
            "--home",
            s(&h.home),
            "usage",
            "--original",
            &root.to_string(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains(&format!("original=#{root} verify=#{verify}")));
    assert!(text.contains(&format!(
        "interval=rejection_to_repair start=#{event}@1000 end=#{repair}@27819392 state=computed duration_ms=27818392"
    )));
    assert!(!text.contains("private"));
    assert_eq!(fs::read(path).unwrap(), before);
}
