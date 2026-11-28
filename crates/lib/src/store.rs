use crate::error::{Class, Fault, Outcome};
use crate::model::Ledger;
use radicula_lock::file::Gate;
use radicula_lock::{Policy, Wait};
use std::fmt::Display;
use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub struct Store {
    path: PathBuf,
    pub ledger: Ledger,
}

impl Store {
    pub fn read(home: &Path) -> Outcome<Self> {
        let path = home.join("ledger.json");
        let ledger = match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str(&raw)
                .map_err(|err| Fault::new(Class::State, format!("decode ledger: {err}")))?,
            Err(err) if err.kind() == ErrorKind::NotFound => Ledger {
                version: 1,
                revision: 0,
                counter: 0,
                ..Ledger::default()
            },
            Err(err) => return Err(Fault::new(Class::State, format!("read ledger: {err}"))),
        };
        Ok(Self { path, ledger })
    }

    pub fn query<T>(home: &Path, action: impl FnOnce(&Self) -> Outcome<T>) -> Outcome<T> {
        let lock = gate(home, Policy::EXCLUSIVE)?;
        lock.with(Wait::forever(), || action(&Self::read(home)?))
            .map_err(state)?
    }

    pub fn mutate<T>(home: &Path, action: impl FnOnce(&mut Self) -> Outcome<T>) -> Outcome<T> {
        let lock = gate(home, Policy::EXCLUSIVE)?;
        lock.with(Wait::forever(), || {
            let mut store = Self::read(home)?;
            let before = store.ledger.clone();
            let value = action(&mut store)?;
            if store.ledger != before {
                store.ledger.revision = store.ledger.revision.saturating_add(1);
                store.save()?;
            }
            Ok(value)
        })
        .map_err(state)?
    }

    pub fn allocate(&mut self) -> u64 {
        self.ledger.counter = self.ledger.counter.saturating_add(1);
        self.ledger.counter
    }

    pub fn exclusive(home: &Path, name: &str) -> Outcome<Gate> {
        named(home, name, Policy::EXCLUSIVE)
    }

    fn save(&self) -> Outcome<()> {
        let body = serde_json::to_vec_pretty(&self.ledger)
            .map_err(|err| Fault::new(Class::State, format!("encode ledger: {err}")))?;
        let temp = self.path.with_extension("tmp");
        fs::write(&temp, body)
            .map_err(|err| Fault::new(Class::State, format!("write temp ledger: {err}")))?;
        fs::rename(&temp, &self.path)
            .map_err(|err| Fault::new(Class::State, format!("replace ledger: {err}")))?;
        Ok(())
    }
}

fn gate(home: &Path, policy: Policy) -> Outcome<Gate> {
    named(home, "ledger.lock", policy)
}

fn named(home: &Path, name: &str, policy: Policy) -> Outcome<Gate> {
    fs::create_dir_all(home).map_err(state)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(home.join(name))
        .map_err(state)?;
    Gate::new(file, policy).map_err(state)
}

fn state(error: impl Display) -> Fault {
    Fault::new(Class::State, format!("lock ledger: {error}"))
}
