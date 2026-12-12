use super::{Env, denied, read, value};
use std::io::Write;
use std::process::Stdio;

#[test]
fn race() {
    let env = Env::new();
    env.formation("wave");
    env.run(&[
        "material",
        "create",
        "--formation",
        "wave",
        "--name",
        "design",
        "--author",
        "coordinator",
        "--body",
        "original",
    ]);
    let mut first = env.command(&[
        "material",
        "update",
        "--formation",
        "wave",
        "--name",
        "design",
        "--author",
        "coordinator",
        "--base",
        "1",
    ]);
    let mut start = || {
        first
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start concurrent update")
    };
    let (mut a, mut b) = (start(), start());
    for (child, body) in [(&mut a, "candidate A"), (&mut b, "candidate B")] {
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(body.as_bytes())
            .expect("write");
    }
    let (a, b) = (
        a.wait_with_output().expect("first"),
        b.wait_with_output().expect("second"),
    );
    let (winner, loser, body) = if a.status.success() {
        (a, b, "candidate A")
    } else {
        (b, a, "candidate B")
    };
    assert_eq!(value(winner)["reference"], "design@2");
    denied(loser, "material revision conflict: base 1, current 2");
    assert_eq!(read(&env, "wave", "design")["body"], body);
    assert_eq!(read(&env, "wave", "design@1")["body"], "original");
}
