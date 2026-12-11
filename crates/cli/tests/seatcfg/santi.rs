use std::process::Command;
use tempfile::tempdir;

#[test]
fn candidates() {
    let dir = tempdir().expect("dir");
    let home = dir.path().join("home");
    let ok = Command::new(env!("CARGO_BIN_EXE_hanlin"))
        .args([
            "--home",
            home.to_str().expect("utf8"),
            "--json",
            "template",
            "set",
            "--name",
            "china",
            "--tier",
            "standard",
            "--supply",
            "santi:teamo/mimo/execution",
            "--supply",
            "santi:teamo/deepseek/code.review@high",
            "--supply",
            "santi:teamo/kimi/a.b.c@low",
        ])
        .output()
        .expect("run");
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let body = String::from_utf8_lossy(&ok.stdout);
    assert!(body.contains(r#""vendor": "santi""#) || body.contains(r#""vendor":"santi""#));
    assert!(body.contains("teamo/deepseek/code.review"));
    for bad in [
        "santi:teamo/mimo",
        "santi:teamo/mimo/exec/extra",
        "santi:teamo/mimo/a.b.c.d",
        "santi:teamo/mimo/a..b",
        "santi:Teamo/mimo/execution",
        "santi:teamo/gpt-5/execution",
        "santi:",
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_hanlin"))
            .args([
                "--home",
                home.to_str().expect("utf8"),
                "template",
                "set",
                "--name",
                "bad",
                "--supply",
                bad,
            ])
            .output()
            .expect("run");
        assert!(!out.status.success(), "{bad} should fail");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("santi:<provider>/<family>/<scenario>[@effort]")
                || err.contains("model must not be empty"),
            "{bad}: {err}"
        );
    }
}
