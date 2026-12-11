use super::super::santi::until;
use super::super::{cand, form2, spec, sub, task};
use super::{Mode, Server};
use hanlin::daemon::{Config, serve};
use hanlin::error::Outcome;
use hanlin::model::{Duty, Policy, Tier, Vendor};
use hanlin::store::Store;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::thread;
use tempfile::tempdir;

impl Server {
    pub fn serve(&self, home: &Path, formation: &str) -> (u64, thread::JoinHandle<Outcome<bool>>) {
        let id = Store::mutate(home, |s| {
            let pool = vec![cand(Vendor::Santi, "teamo/mimo/execution", true)];
            s.define(spec("solo", "santi", pool, Policy::Autonomous))?;
            let env = BTreeMap::from([("SANTI_BASE_URL".to_owned(), self.url.clone())]);
            s.environ("solo", env, false)?;
            form2(s, formation, "observe the active turn");
            Ok(s.assign(task(formation, "author", Duty::Decide, None))?.id)
        })
        .expect("prepare formation");
        let cfg = Config {
            home: home.to_path_buf(),
            formation: formation.to_owned(),
            cwd: home.to_path_buf(),
            template: "solo".to_owned(),
            tier: Tier::Standard,
            exe: PathBuf::from("hanlin"),
            idle: 30,
        };
        (id, thread::spawn(move || serve(cfg)))
    }
}

#[test]
fn retire() {
    for revoke in [true, false] {
        let srv = Server::start(Mode::Driving);
        let dir = tempdir().expect("dir");
        let home = dir.path();
        let (id, daemon) = srv.serve(home, "retire");
        until(|| {
            srv.calls()
                .iter()
                .any(|c| c.path.starts_with("/api/v1/receipts/"))
        });
        Store::mutate(home, |s| {
            let seat = &s.ledger().formations["retire"].seats["author"];
            let binding = seat.current.expect("author binding");
            s.submit(sub(id, binding, "done"))?;
            if revoke {
                return s.revoke("retire", "author").map(|_| ());
            }
            s.close("retire").map(|_| ())
        })
        .expect("retire binding");
        until(|| srv.stopped());
        assert!(!srv.calls().iter().any(|c| c.method == "DELETE"));
        if revoke {
            Store::mutate(home, |s| s.close("retire")).expect("close");
        }
        assert!(daemon.join().expect("serve thread").expect("serve"));
    }
}
