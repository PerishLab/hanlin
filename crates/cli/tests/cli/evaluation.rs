use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

struct Fixture<'a>(&'a Path);

impl Fixture<'_> {
    fn call(&self, line: &str, scope: Option<(&str, &str)>) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        cmd.env_remove("HANLIN_DEPTH").env_remove("HANLIN_OBSERVER");
        if let Some((name, value)) = scope {
            cmd.env(name, value);
        }
        cmd.arg("--home")
            .arg(self.0)
            .arg("--json")
            .args(line.split('|'));
        cmd.output().expect("CLI")
    }

    fn run(&self, line: &str) -> Value {
        let out = self.call(line, None);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("JSON")
    }

    fn refuse(&self, line: &str, scope: Option<(&str, &str)>, reason: &str) {
        let out = self.call(line, scope);
        assert!(!out.status.success());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(reason), "{stderr}");
    }

    fn assign(&self) -> Value {
        self.run("obligation|assign|--formation|trial|--seat|author|--duty|implement|--summary|Isolated work")
    }

    fn bind(&self) -> u64 {
        self.run("template|set|--name|craft|--supply|codex:requested");
        self.run("formation|create|--id|trial|--goal|Validation|--seat|author:author");
        id(&self.run("seat|bind|--formation|trial|--seat|author|--worker|local|--template|craft|--tier|standard"))
    }
}

fn id(value: &Value) -> u64 {
    value["id"].as_u64().expect("id")
}

#[test]
fn lifecycle() {
    let dir = tempfile::tempdir().expect("temporary home");
    let f = Fixture(dir.path());
    let binding = f.bind();
    let assigned = f.assign();
    let normal = id(&assigned);
    f.run(&format!(
        "obligation|submit|--obligation|{normal}|--binding|{binding}|--artifact|result"
    ));
    f.run(&format!(
        "obligation|judge|--obligation|{normal}|--approved|true|--detail|Reviewed"
    ));
    let historical = id(&f.assign());
    let idle = id(&f.assign());
    f.run(&format!("observe|--formation|trial|--seat|author|--binding|{binding}|--obligation|{idle}|--delivery|queued|--detail|Enqueued"));
    let quota = id(&f.assign());
    f.run(&format!("observe|--formation|trial|--seat|author|--binding|{binding}|--obligation|{quota}|--delivery|completed|--detail|Backend ended"));
    f.run(&format!("observe|--formation|trial|--seat|author|--binding|{binding}|--obligation|{quota}|--delivery|limited|--detail|Quota exhausted"));
    let ledger = dir.path().join("ledger.json");
    let mut book: Value =
        serde_json::from_slice(&fs::read(&ledger).expect("ledger")).expect("state");
    let fields = book["obligations"][historical.to_string()]
        .as_object_mut()
        .expect("obligation");
    fields.remove("dispatcher");
    fields.remove("created");
    fs::write(&ledger, serde_json::to_vec(&book).expect("legacy state")).expect("isolated fixture");
    let before = fs::read(&ledger).expect("before read");
    let report = f.run("obligation|evaluations|--formation|trial");
    assert_eq!(report["counts"]["default_pass"], 1);
    assert_eq!(report["counts"]["explicit_praise"], 0);
    assert_eq!(report["counts"]["historical"], 1);
    assert_eq!(report["counts"]["not_performed"], 2);
    assert!(
        report["counts"]["events"]
            .as_object()
            .expect("no findings")
            .is_empty()
    );
    assert_eq!(report["samples"][0]["band"]["actual_model"], Value::Null);
    assert_eq!(before, fs::read(&ledger).expect("read is byte-identical"));
    let at = assigned["created"].as_u64().expect("clock");
    let window = f.run(&format!(
        "obligation|evaluations|--original|{normal}|--since|{at}|--until|{at}"
    ));
    assert_eq!(window["counts"]["default_pass"], 1);
    let window = f.run(&format!(
        "obligation|evaluations|--formation|trial|--since|{at}"
    ));
    assert_eq!(window["unknown_enrollment"][0], historical);
    let base = format!(
        "obligation|judge|--obligation|{normal}|--subject|{binding}|--classification|defect|--defect-type|scope|--key|scope|--detail|Missed scope"
    );
    f.refuse(
        &format!("{base}|--proof|submission|--binding|{binding}"),
        None,
        "direct dispatcher",
    );
    f.refuse(
        &format!("{base}|--proof|submission"),
        Some(("HANLIN_DEPTH", "1")),
        "evaluation write failed",
    );
    f.refuse(
        &format!("{base}|--proof|submission"),
        Some(("HANLIN_OBSERVER", "999")),
        "observer may only read",
    );
    f.refuse(
        &format!("{base}|--proof|999"),
        None,
        "evaluation write failed",
    );
    assert_eq!(
        before,
        fs::read(&ledger).expect("refusals have no side effects")
    );
    let edition = format!("{base}|--proof|submission");
    let temporary = dir.path().join("ledger.tmp");
    fs::create_dir(&temporary).expect("simulate unavailable ledger writer");
    f.refuse(&edition, None, "evaluation write failed: write temp ledger");
    assert_eq!(
        before,
        fs::read(&ledger).expect("write failure preserves ledger")
    );
    fs::remove_dir(&temporary).expect("restore ledger writer");
    let finding = f.run(&edition);
    let after = fs::read(&ledger).expect("created");
    assert_eq!(finding, f.run(&edition));
    assert_eq!(after, fs::read(&ledger).expect("exact retry"));
    f.refuse(
        &edition.replace("Missed scope", "Different finding"),
        None,
        "key or correction base",
    );
    let report = f.run("obligation|evaluations|--formation|trial");
    assert_eq!(report["counts"]["affected_by_defects"], 1);
    assert_eq!(report["counts"]["events"]["defect"], 1);
    assert_eq!(report["counts"]["defect_types"]["scope"], 1);
    let revision = format!(
        "{}|--supersedes|{}",
        edition.replace("--defect-type|scope", "--defect-type|omitted-check"),
        id(&finding)
    );
    let corrected = f.run(&revision);
    assert_eq!(corrected, f.run(&revision));
    assert_eq!(finding, f.run(&edition));
    let report = f.run("obligation|evaluations|--formation|trial");
    assert_eq!(report["counts"]["affected_by_defects"], 1);
    assert_eq!(
        report["counts"]["defect_types"],
        serde_json::json!({"omitted-check": 1})
    );
    assert_eq!(
        report["samples"][0]["assessments"],
        serde_json::json!([finding, corrected])
    );
    let delivery = f.run("usage|--formation|trial");
    assert_eq!(delivery["deliveries"]["approved"], 1);
    assert_eq!(delivery["deliveries"]["first_pass"], 1);
    let mut legacy: Value =
        serde_json::from_slice(&fs::read(&ledger).expect("ledger")).expect("state");
    legacy["assessments"][1]
        .as_object_mut()
        .expect("active defect")
        .remove("defect_type");
    fs::write(&ledger, serde_json::to_vec(&legacy).expect("legacy")).expect("isolated fixture");
    let report = f.run("obligation|evaluations|--formation|trial");
    assert_eq!(report["counts"]["untyped_defects"], 1);
    assert_eq!(report["counts"]["defect_types"], serde_json::json!({}));
    assert_eq!(report["counts"]["events"]["defect"], 1);
    let retry = f.run(&revision.replace("|--defect-type|omitted-check", ""));
    assert_eq!(id(&retry), id(&corrected));
}

#[test]
fn distinctions() {
    let dir = tempfile::tempdir().expect("temporary home");
    let f = Fixture(dir.path());
    let binding = f.bind();
    let normal = id(&f.assign());
    let explicit = id(&f.assign());
    let idle = id(&f.assign());
    for obligation in [normal, explicit] {
        f.run(&format!(
            "obligation|submit|--obligation|{obligation}|--binding|{binding}|--artifact|result"
        ));
        f.run(&format!(
            "obligation|judge|--obligation|{obligation}|--approved|true|--detail|Reviewed"
        ));
    }
    let base = format!(
        "obligation|judge|--obligation|{explicit}|--subject|{binding}|--key|clarity|--proof|submission|--detail|Explained the boundary"
    );
    let praise = format!("{base}|--classification|praise");
    f.refuse(
        &praise.replace(
            &format!("--obligation|{explicit}"),
            &format!("--obligation|{idle}"),
        ),
        None,
        "evidence must substantiate",
    );
    f.refuse(
        &format!("{praise}|--binding|{binding}"),
        None,
        "direct dispatcher",
    );
    f.refuse(
        &format!("{praise}|--defect-type|scope"),
        None,
        "applies only to defects",
    );
    f.refuse(
        &format!("{base}|--classification|defect"),
        None,
        "defect requires --defect-type",
    );
    f.refuse(
        &format!("{base}|--classification|defect|--defect-type|Invalid Type"),
        None,
        "defect requires --defect-type",
    );
    let record = f.run(&praise);
    assert_eq!(record, f.run(&praise));
    let report = f.run("obligation|evaluations|--formation|trial");
    assert_eq!(report["counts"]["default_pass"], 1);
    assert_eq!(report["counts"]["explicit_praise"], 1);
    assert_eq!(report["counts"]["events"]["praise"], 1);
    assert_eq!(report["samples"][0]["result"], "default_pass");
    assert_eq!(report["samples"][1]["result"], "explicit_praise");
    let correction = format!(
        "{base}|--classification|exploration|--supersedes|{}",
        id(&record)
    );
    let revised = f.run(&correction);
    let report = f.run("obligation|evaluations|--formation|trial");
    assert_eq!(report["counts"]["explicit_praise"], 0);
    assert_eq!(report["counts"]["default_pass"], 1);
    assert_eq!(
        report["samples"][1]["assessments"],
        serde_json::json!([record, revised])
    );
}
