use super::server::{Mode, Server};
use hanlin::adaptor::santi::config::Inputs;
use hanlin::adaptor::{Boot, Session};
use hanlin::model::{Candidate, Policy, Vendor};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;

pub(super) fn boot(url: &str, cwd: PathBuf, resume: Option<String>, effort: Option<&str>) -> Boot {
    let mut env = BTreeMap::new();
    env.insert("SANTI_BASE_URL".to_owned(), url.to_owned());
    env.insert("SANTI_HOME".to_owned(), cwd.display().to_string());
    env.insert("SANTI_API_KEY".to_owned(), "secret-tok-99".to_owned());
    env.insert("CUSTOM_FLAG".to_owned(), "enabled".to_owned());
    Boot {
        vendor: Vendor::Santi,
        model: "teamo/mimo/execution".to_owned(),
        effort: effort.map(str::to_owned),
        cwd,
        primer: "Seat charter primer text.".to_owned(),
        resume,
        policy: Policy::Autonomous,
        env,
    }
}

#[test]
fn reserved() {
    let srv = Server::start(Mode::Complete {
        runtime: json!({}),
        transitions: json!([]),
    });
    let dir = tempdir().expect("dir");
    let mut cfg = boot(&srv.url, dir.path().to_path_buf(), None, None);
    cfg.env.insert("SANTI_OTHER".to_owned(), "value".to_owned());
    let err = Session::connect(cfg).err().expect("reserved variable");
    assert!(err.to_string().contains("set strand environment HTTP 400"));
}

#[test]
fn precedence() {
    let home = tempdir().expect("home");
    let dir = home.path().join(".santi").join("local");
    fs::create_dir_all(&dir).expect("mkdir");
    fs::write(
        dir.join("client.toml"),
        "[local]\nbase_url = \"http://home.example\"\ntoken = \"home-tok\"\n",
    )
    .expect("client");
    let repo = tempdir().expect("repo");
    fs::write(repo.path().join("plumb.toml"), "").expect("plumb");
    let secrets = repo.path().join(".local").join("secrets");
    fs::create_dir_all(&secrets).expect("mkdir");
    fs::write(
        secrets.join("santi.toml"),
        "[local]\nbase_url = \"http://ancestor.example\"\ntoken = \"ancestor-tok\"\n",
    )
    .expect("toml");
    let nested = repo.path().join("crates").join("sub");
    fs::create_dir_all(&nested).expect("nested");
    let env = BTreeMap::from([
        ("SANTI_BASE_URL".to_owned(), "http://env.example".to_owned()),
        ("SANTI_API_KEY".to_owned(), "env-tok".to_owned()),
    ]);
    let lookup = |key: &str| env.get(key).cloned();
    let inputs = Inputs {
        env: &lookup,
        home: Some(home.path().to_path_buf()),
    };
    let extra = BTreeMap::from([
        (
            "SANTI_BASE_URL".to_owned(),
            "http://extra.example".to_owned(),
        ),
        ("SANTI_API_KEY".to_owned(), "extra-tok".to_owned()),
    ]);
    let cfg = inputs.resolve(&nested, &extra);
    assert_eq!(cfg.base, "http://extra.example");
    assert_eq!(cfg.token.as_deref(), Some("extra-tok"));
    let cfg = inputs.resolve(&nested, &BTreeMap::new());
    assert_eq!(cfg.base, "http://env.example");
    assert_eq!(cfg.token.as_deref(), Some("env-tok"));
    let none = |_: &str| None;
    let bare = Inputs {
        env: &none,
        home: Some(home.path().to_path_buf()),
    };
    let cfg = bare.resolve(&nested, &BTreeMap::new());
    assert_eq!(cfg.base, "http://ancestor.example");
    assert_eq!(cfg.token.as_deref(), Some("ancestor-tok"));
    let solo = tempdir().expect("solo");
    fs::write(solo.path().join("plumb.toml"), "").expect("plumb");
    let leaf = solo.path().join("leaf");
    fs::create_dir_all(&leaf).expect("leaf");
    let cfg = bare.resolve(&leaf, &BTreeMap::new());
    assert_eq!(cfg.base, "http://home.example");
    assert_eq!(cfg.token.as_deref(), Some("home-tok"));
}

#[test]
fn homes() {
    let process = tempdir().expect("process");
    let seat = tempdir().expect("seat");
    for (dir, host) in [(&process, "process"), (&seat, "seat")] {
        fs::write(
            dir.path().join("client.toml"),
            format!("[local]\nbase_url = \"http://{host}.example\"\n"),
        )
        .expect("client");
    }
    let inputs = Inputs {
        env: &|key| (key == "SANTI_HOME").then(|| process.path().display().to_string()),
        home: None,
    };
    let cwd = tempdir().expect("cwd");
    let mut extra = BTreeMap::new();
    assert_eq!(
        inputs.resolve(cwd.path(), &extra).base,
        "http://process.example"
    );
    extra.insert("SANTI_HOME".to_owned(), seat.path().display().to_string());
    assert_eq!(
        inputs.resolve(cwd.path(), &extra).base,
        "http://seat.example"
    );
    extra.insert(
        "SANTI_BASE_URL".to_owned(),
        "http://direct.example".to_owned(),
    );
    assert_eq!(
        inputs.resolve(cwd.path(), &extra).base,
        "http://direct.example"
    );
}

#[test]
fn discovery() {
    let srv = Server::start(Mode::Complete {
        runtime: json!({"thinking": []}),
        transitions: json!([]),
    });
    let dir = tempdir().expect("dir");
    let home = tempdir().expect("home");
    let repo = dir.path();
    fs::write(repo.join("plumb.toml"), "").expect("plumb");
    let secrets = repo.join(".local").join("secrets");
    fs::create_dir_all(&secrets).expect("mkdir");
    fs::write(
        secrets.join("santi.toml"),
        format!(
            "[local]\nbase_url = \"{}\"\ntoken = \"repo-tok-7\"\n",
            srv.url
        ),
    )
    .expect("toml");
    let nested = repo.join("crates").join("sub");
    fs::create_dir_all(&nested).expect("nested");
    let cfg = Inputs {
        env: &|_| None,
        home: Some(home.path().to_path_buf()),
    }
    .resolve(&nested, &BTreeMap::new());
    assert_eq!(cfg.base, srv.url.trim_end_matches('/'));
    assert_eq!(cfg.token.as_deref(), Some("repo-tok-7"));
    let mut sess = Session::connect(Boot {
        vendor: Vendor::Santi,
        model: "teamo/mimo/execution".to_owned(),
        effort: None,
        cwd: nested,
        primer: String::new(),
        resume: None,
        policy: Policy::Autonomous,
        env: BTreeMap::from([
            ("SANTI_BASE_URL".to_owned(), cfg.base.clone()),
            (
                "SANTI_API_KEY".to_owned(),
                cfg.token.clone().expect("token"),
            ),
        ]),
    })
    .expect("connect");
    sess.shutdown();
    let create = srv
        .calls()
        .into_iter()
        .find(|c| c.method == "POST" && c.path == "/api/v1/strands")
        .expect("create");
    assert_eq!(create.auth.as_deref(), Some("Bearer repo-tok-7"));
}

#[test]
fn legacy() {
    let cand = Candidate {
        vendor: Vendor::Santi,
        model: "teamo/mimo/execution".to_owned(),
        effort: Some("medium".to_owned()),
        healthy: true,
    };
    let text = serde_json::to_string(&cand).expect("ser");
    assert!(text.contains(r#""vendor":"santi""#));
    let back: Candidate = serde_json::from_str(&text).expect("de");
    assert_eq!(back, cand);
    let old: Candidate =
        serde_json::from_str(r#"{"vendor":"codex","model":"gpt-6.2-sol","healthy":true}"#)
            .expect("legacy");
    assert_eq!(old.vendor, Vendor::Codex);
}
