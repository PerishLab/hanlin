use serde_json::Value;
use std::process::{Command, Output};

struct Fixture<'a>(&'a std::path::Path);

struct Bound {
    author: u64,
    verifier: u64,
}

impl Fixture<'_> {
    fn call(&self, line: &str) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        cmd.env_remove("HANLIN_DEPTH").env_remove("HANLIN_OBSERVER");
        cmd.arg("--home")
            .arg(self.0)
            .arg("--json")
            .args(line.split('|'));
        cmd.output().expect("CLI")
    }

    fn run(&self, line: &str) -> Value {
        let out = self.call(line);
        assert!(
            out.status.success(),
            "{}: {}",
            line,
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("JSON")
    }

    fn refuse(&self, line: &str, reason: &str) {
        let out = self.call(line);
        assert!(!out.status.success(), "{line}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(reason), "{stderr}");
    }
}

fn id(value: &Value) -> u64 {
    value["id"].as_u64().expect("id")
}

#[test]
fn closure() {
    let dir = tempfile::tempdir().expect("temporary home");
    let cli = Fixture(dir.path());
    cli.run("template|set|--name|craft|--supply|codex:gpt-5");
    for (form, goal) in [("old", "Original"), ("new", "Substitute")] {
        cli.run(&format!(
            "formation|create|--id|{form}|--goal|{goal}|--seat|author:author|--seat|verifier:verifier"
        ));
        cli.run(&format!(
            "seat|bind|--formation|{form}|--seat|author|--worker|author-{form}|--template|craft|--tier|standard|--pin|codex:gpt-5"
        ));
        cli.run(&format!(
            "seat|bind|--formation|{form}|--seat|verifier|--worker|verifier-{form}|--template|craft|--tier|standard|--pin|codex:gpt-5"
        ));
    }
    let origin = Bound {
        author: binding(dir.path(), "old", "author"),
        verifier: binding(dir.path(), "old", "verifier"),
    };
    let other = Bound {
        author: binding(dir.path(), "new", "author"),
        verifier: binding(dir.path(), "new", "verifier"),
    };
    let work = id(&cli.run(
        "obligation|assign|--formation|old|--seat|author|--duty|implement|--summary|scope-187",
    ));
    cli.run(&format!(
        "obligation|submit|--obligation|{work}|--binding|{}|--artifact|object-187",
        origin.author
    ));
    let review = id(&cli.run(&format!(
        "obligation|assign|--formation|old|--seat|verifier|--duty|verify|--summary|review|--against|{work}"
    )));
    cli.run(&format!(
        "observe|--formation|old|--seat|verifier|--binding|{}|--obligation|{review}|--delivery|failed|--detail|network down",
        origin.verifier
    ));
    let alias = id(&cli.run(
        "obligation|assign|--formation|new|--seat|author|--duty|implement|--summary|scope-187",
    ));
    cli.run(&format!(
        "obligation|submit|--obligation|{alias}|--binding|{}|--artifact|object-187",
        other.author
    ));
    let proof = id(&cli.run(&format!(
        "obligation|assign|--formation|new|--seat|verifier|--duty|verify|--summary|review|--against|{alias}"
    )));
    cli.run(&format!(
        "obligation|judge|--obligation|{proof}|--binding|{}|--approved|true|--detail|independent approval",
        other.verifier
    ));
    cli.refuse(
        &format!("obligation|relieve|--obligation|{work}|--substitute|{proof}|--reason|too early|--key|delivery"),
        "required review still open",
    );
    let relief = cli.run(&format!(
        "obligation|relieve|--obligation|{review}|--substitute|{proof}|--reason|checked review|--key|review"
    ));
    assert_eq!(relief["substitute"], proof);
    assert_eq!(relief["substitute_formation"], "new");
    let repeated = cli.run(&format!(
        "obligation|relieve|--obligation|{review}|--substitute|{proof}|--reason|checked review|--key|review"
    ));
    assert_eq!(repeated["id"], relief["id"]);
    cli.run(&format!(
        "obligation|relieve|--obligation|{work}|--substitute|{proof}|--reason|checked delivery|--key|delivery"
    ));
    cli.refuse(
        &format!(
            "obligation|judge|--obligation|{review}|--binding|{}|--approved|true|--detail|forged",
            origin.verifier
        ),
        "obligation already settled",
    );
    let closed = cli.run("formation|close|--id|old");
    assert_eq!(closed["status"], "closed");
    let usage = cli.run("usage|--formation|old|--responsibility");
    let rendered = usage.to_string();
    assert!(rendered.contains("relieved"));
    assert!(rendered.contains("checked review"));
    assert!(!rendered.contains("\"approved\":1") && !rendered.contains("\"first_pass\":1"));
}

fn binding(home: &std::path::Path, form: &str, seat: &str) -> u64 {
    let book: Value =
        serde_json::from_slice(&std::fs::read(home.join("ledger.json")).expect("ledger"))
            .expect("json");
    book["formations"][form]["seats"][seat]["current"]
        .as_u64()
        .expect("binding")
}
