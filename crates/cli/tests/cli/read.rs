use super::*;
#[test]
fn readpost() {
    let h = Host::new(true);
    h.run("template|set|--name|solo|--supply|agy:gemini-4-argon-medium");
    h.run("formation|create|--id|f1|--goal|g1|--seat|author:author|--seat|verifier:verifier");
    h.run("formation|create|--id|f2|--goal|g2|--seat|alpha:author");
    let b1 =
        h.run("seat|bind|--tier|standard|--formation|f1|--seat|author|--worker|w1|--template|solo|--entry|agy-acp");
    let ob = h.run("obligation|assign|--formation|f1|--seat|author|--duty|implement|--summary|s");
    h.run(&format!(
        "obligation|submit|--obligation|{}|--binding|{}|--artifact|a1",
        ob["id"], b1["id"]
    ));
    let v1 = h.run(&format!(
        "obligation|assign|--formation|f1|--seat|verifier|--duty|verify|--summary|v|--against|{}",
        ob["id"]
    ));
    let bv = h.run(
        "seat|bind|--tier|standard|--formation|f1|--seat|verifier|--worker|wv|--template|solo|--entry|agy-acp",
    );
    h.run(&format!(
        "obligation|judge|--obligation|{}|--binding|{}|--approved|true|--detail|ok",
        v1["id"], bv["id"]
    ));
    h.run("post|--formation|f2|--author|coordinator|--key|o1|--body|other one");
    let o2 = h.run("post|--formation|f2|--author|alpha|--key|o2|--body|other two");
    checkpost(&o2, 2, "alpha", "other two");
    h.run("post|--formation|f1|--author|coordinator|--key|m1|--body|main one");
    let m2 = h.run("post|--formation|f1|--author|coordinator|--key|m2|--body|main two");
    assert!(m2["id"].as_u64().expect("id") > 2);
    checkpost(&m2, 2, "coordinator", "main two");
    let peek = h.run("inbox|--formation|f1|--reader|verifier");
    checkpost(&peek["posts"][1], 2, "coordinator", "main two");
    let ack = h.run("inbox|--formation|f1|--reader|verifier|--ack");
    assert_eq!(ack["cursor"], 2);
    let empty = h.run("inbox|--formation|f1|--reader|verifier");
    assert!(empty["posts"].as_array().expect("p").is_empty());
    let snap = fs::read(h.home.join("ledger.json")).expect("ledger");
    let r1 = h.run("read|--formation|f1|--sequence|#1");
    let r2 = h.run("read|--formation|f1|--sequence|#2");
    checkpost(&r1, 1, "coordinator", "main one");
    checkpost(&r2, 2, "coordinator", "main two");
    assert_eq!(r2, h.run("read|--formation|f1|--sequence|2"));
    let ro = h.run("read|--formation|f2|--sequence|#2");
    checkpost(&ro, 2, "alpha", "other two");
    assert_eq!(fs::read(h.home.join("ledger.json")).expect("same"), snap);
    h.deny("read|--formation|f1|--sequence|#99", "unknown post #99");
    h.deny("read|--formation|ghost|--sequence|1", "unknown formation");
    for bad in ["0", "#0", "abc"] {
        h.deny(&format!("read|--formation|f1|--sequence|{bad}"), "input:");
    }
    h.run("formation|close|--id|f1");
    let closed = fs::read(h.home.join("ledger.json")).expect("snap");
    h.deny(
        "obligation|assign|--formation|f1|--seat|author|--duty|implement|--summary|x",
        "policy:",
    );
    h.deny(
        "post|--formation|f1|--author|coordinator|--key|c1|--body|nope",
        "policy:",
    );
    h.deny(
        "seat|bind|--tier|standard|--formation|f1|--seat|author|--worker|w9|--template|solo|--entry|agy-acp",
        "policy:",
    );
    assert_eq!(fs::read(h.home.join("ledger.json")).expect("same"), closed);
    h.run("seat|bind|--tier|standard|--formation|f2|--seat|alpha|--worker|w2|--template|solo|--entry|agy-acp");
    let cross = format!(
        "obligation|assign|--formation|f2|--seat|alpha|--duty|verify|--summary|x|--against|{}",
        ob["id"]
    );
    h.deny(&cross, "policy:");
}

#[cfg(unix)]
pub(super) fn badutf8(h: &Host) {
    let name = OsString::from_vec(b"bad-\xff-dir".to_vec());
    let raw = h._dir.path().join("raw").join(name);
    fs::create_dir_all(&raw).expect("rawdir");
    checkerr(h.comm("f1", &raw, "sick", &[]), "utf-8");
}
