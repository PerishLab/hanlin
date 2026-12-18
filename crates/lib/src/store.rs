use crate::error::{Class, Fault, Outcome};
use crate::model::wire::{VERSION, decode, encode};
use crate::model::{Caller, Change, Formation, Held, Ledger, Status, Transition, epoch};
use radicula_lock::file::{Gate, Permit};
use radicula_lock::{Policy, Wait};
use std::fmt::Display;
use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Store {
    pub(crate) path: PathBuf,
    pub(crate) ledger: Ledger,
}

impl Store {
    pub fn ledger(&self) -> &Ledger {
        &self.ledger
    }

    pub fn read(home: &Path) -> Outcome<Self> {
        Self::load(home).map(|(store, _)| store)
    }

    fn load(home: &Path) -> Outcome<(Self, Option<String>)> {
        let path = home.join("ledger.json");
        let (mut ledger, raw) = match fs::read_to_string(&path) {
            Ok(raw) => (decode(&raw)?, Some(raw)),
            Err(err) if err.kind() == ErrorKind::NotFound => (
                Ledger {
                    version: VERSION,
                    ..Ledger::default()
                },
                None,
            ),
            Err(err) => return Err(Fault::new(Class::State, format!("read ledger: {err}"))),
        };
        for post in &mut ledger.posts {
            if post.reference.trim().is_empty() {
                post.reference = format!("#{}", post.sequence);
            }
        }
        Ok((Self { path, ledger }, raw))
    }

    pub fn query<T>(home: &Path, action: impl FnOnce(&Self) -> Outcome<T>) -> Outcome<T> {
        let lock = gate(home, Policy::EXCLUSIVE)?;
        lock.with(Wait::forever(), || action(&Self::read(home)?))
            .map_err(state)?
    }

    pub fn mutate<T>(home: &Path, action: impl FnOnce(&mut Self) -> Outcome<T>) -> Outcome<T> {
        let lock = gate(home, Policy::EXCLUSIVE)?;
        lock.with(Wait::forever(), || {
            let (mut store, raw) = Self::load(home)?;
            let before = store.ledger.clone();
            let value = action(&mut store)?;
            if store.ledger != before {
                store.ledger.revision = store.ledger.revision.saturating_add(1);
                store.save(raw.as_deref(), &before)?;
            }
            Ok(value)
        })
        .map_err(state)?
    }

    pub fn allocate(&mut self) -> u64 {
        self.ledger.counter = self.ledger.counter.saturating_add(1);
        self.ledger.counter
    }

    pub(crate) fn transition(
        &mut self,
        obligation: u64,
        binding: Option<u64>,
        change: Change,
    ) -> Outcome<u64> {
        let at = epoch(std::time::SystemTime::now())
            .ok_or_else(|| Fault::new(Class::State, "transition time unavailable"))?;
        let id = self.allocate();
        self.ledger.transitions.push(Transition {
            id,
            obligation,
            binding,
            at,
            change,
        });
        Ok(id)
    }

    pub fn exclusive(home: &Path, name: &str) -> Outcome<Gate> {
        named(home, name, Policy::EXCLUSIVE)
    }

    pub fn seize(home: &Path, formation: &str) -> Outcome<Option<(Gate, Permit)>> {
        let lock = gate(home, Policy::EXCLUSIVE)?;
        lock.with(Wait::forever(), || {
            let serve = named(home, &format!("serve-{formation}.lock"), Policy::EXCLUSIVE)?;
            Ok(serve
                .acquire(Wait::immediate())
                .ok()
                .map(|held| (serve, held)))
        })
        .map_err(state)?
    }

    pub fn reclaim(home: &Path, formation: &str) {
        let path = home.join("ledger.lock");
        let Ok(file) = OpenOptions::new().read(true).write(true).open(&path) else {
            return;
        };
        let Ok(lock) = Gate::new(file, Policy::EXCLUSIVE) else {
            return;
        };
        let _ = lock.with(Wait::forever(), || {
            if let Ok(store) = Self::read(home) {
                store.sweep(formation);
            }
        });
    }

    pub fn vacant(home: &Path, formation: &str) -> bool {
        let Ok(lock) = gate(home, Policy::EXCLUSIVE) else {
            return false;
        };
        lock.with(Wait::forever(), || {
            let path = home.join(format!("serve-{formation}.lock"));
            !path.is_file() || claim(home, formation).is_some()
        })
        .unwrap_or(false)
    }

    pub fn serving(&self, formation: &str) -> bool {
        self.path.parent().is_some_and(|home| {
            claim(home, formation).is_none()
                && home.join(format!("serve-{formation}.lock")).is_file()
        })
    }

    pub fn warning(formation: &str, serving: bool) -> Option<String> {
        (!serving).then(|| format!("hanlin serve --formation {formation} ..."))
    }

    pub(crate) fn sweep(&self, formation: &str) {
        let Some(home) = self.path.parent() else {
            return;
        };
        let closed = self
            .ledger
            .formations
            .get(formation)
            .is_some_and(|item| item.status == Status::Closed);
        if closed && let Some(pair) = claim(home, formation) {
            let path = home.join(format!("serve-{formation}.lock"));
            if cfg!(windows) {
                drop(pair);
                let _ = fs::remove_file(path);
            } else {
                let _ = fs::remove_file(&path);
                drop(pair);
            }
        }
    }

    pub fn attach(
        &mut self,
        formation: &str,
        caller: Option<Caller>,
        replace: bool,
    ) -> Outcome<Formation> {
        let form = self.open(formation)?;
        match (&mut form.caller, caller) {
            (_, None) if replace => form.caller = None,
            (None, Some(next)) => form.caller = Some(next),
            (Some(cur), Some(next)) if replace && !matching(cur, &next) => *cur = next,
            _ => {}
        }
        Ok(form.clone())
    }

    pub fn advance(&mut self, formation: &str, target: &Caller, sequence: u64) -> Outcome<()> {
        if let Some(form) = self.ledger.formations.get_mut(formation)
            && let Some(caller) = &mut form.caller
            && matching(caller, target)
        {
            caller.cursor = caller.cursor.max(sequence);
            if caller
                .held
                .as_ref()
                .is_some_and(|item| item.event == sequence)
            {
                caller.held = None;
            }
            caller.error = outstanding(caller);
        }
        Ok(())
    }

    pub fn stamped(&mut self, formation: &str, target: &Caller, digest: &str) -> Outcome<()> {
        if let Some(form) = self.ledger.formations.get_mut(formation)
            && let Some(caller) = &mut form.caller
            && matching(caller, target)
        {
            caller.digest = Some(digest.to_owned());
            if caller.withheld.as_ref().is_some_and(|item| {
                item.event == digest || caller.vendor == crate::model::Vendor::Agy
            }) {
                caller.withheld = None;
            }
            caller.error = outstanding(caller);
        }
        Ok(())
    }

    pub fn quarantine(
        &mut self,
        formation: &str,
        target: &Caller,
        sequence: u64,
        detail: &str,
    ) -> Outcome<()> {
        if let Some(form) = self.ledger.formations.get_mut(formation)
            && let Some(caller) = &mut form.caller
            && matching(caller, target)
        {
            caller.held = Some(Held {
                event: sequence,
                reason: detail.to_owned(),
            });
            caller.error = Some(detail.to_owned());
        }
        Ok(())
    }

    pub fn suspend(
        &mut self,
        formation: &str,
        target: &Caller,
        digest: &str,
        detail: &str,
    ) -> Outcome<()> {
        if let Some(form) = self.ledger.formations.get_mut(formation)
            && let Some(caller) = &mut form.caller
            && matching(caller, target)
        {
            caller.withheld = Some(Held {
                event: digest.to_owned(),
                reason: detail.to_owned(),
            });
            caller.error = Some(detail.to_owned());
        }
        Ok(())
    }

    pub fn unreachable(&mut self, formation: &str, target: &Caller, detail: &str) -> Outcome<()> {
        if let Some(form) = self.ledger.formations.get_mut(formation)
            && let Some(caller) = &mut form.caller
            && matching(caller, target)
        {
            caller.error = Some(detail.to_owned());
        }
        Ok(())
    }

    fn save(&self, raw: Option<&str>, before: &Ledger) -> Outcome<()> {
        let body = encode(raw, before, &self.ledger)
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

fn claim(home: &Path, formation: &str) -> Option<(Gate, Permit)> {
    let path = home.join(format!("serve-{formation}.lock"));
    if !path.is_file() {
        return None;
    }
    let file = OpenOptions::new().read(true).write(true).open(&path).ok()?;
    let gate = Gate::new(file, Policy::EXCLUSIVE).ok()?;
    let held = gate.acquire(Wait::immediate()).ok()?;
    Some((gate, held))
}

fn outstanding(caller: &Caller) -> Option<String> {
    caller
        .held
        .as_ref()
        .map(|held| held.reason.clone())
        .or_else(|| caller.withheld.as_ref().map(|held| held.reason.clone()))
}

fn matching(left: &Caller, right: &Caller) -> bool {
    left.vendor == right.vendor && left.target == right.target && left.instance == right.instance
}

fn state(error: impl Display) -> Fault {
    Fault::new(Class::State, format!("lock ledger: {error}"))
}
