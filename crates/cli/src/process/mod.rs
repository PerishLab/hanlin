#[cfg(windows)]
mod broker;
#[cfg(windows)]
mod detach;
#[cfg(windows)]
mod job;
#[cfg(windows)]
mod variant;

use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::Tier;
use hanlin::store::Store;
use std::env;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
#[cfg(windows)]
use std::io::ErrorKind;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub struct Boot {
    pub formation: String,
    pub cwd: PathBuf,
    pub template: String,
    pub tier: Tier,
    pub idle: u64,
}

impl Boot {
    fn arguments(&self, home: &Path, capture: bool) -> Vec<OsString> {
        let mut items = vec![
            OsString::from("--home"),
            home.as_os_str().to_os_string(),
            OsString::from("serve"),
            OsString::from("--formation"),
            OsString::from(&self.formation),
            OsString::from("--cwd"),
            self.cwd.as_os_str().to_os_string(),
            OsString::from("--template"),
            OsString::from(&self.template),
            OsString::from("--tier"),
            OsString::from(self.tier.tag()),
            OsString::from("--idle"),
            OsString::from(self.idle.to_string()),
        ];
        if capture {
            items.push(OsString::from("--capture"));
        }
        items
    }
    #[cfg(windows)]
    fn recover(&self, mut cmd: Command, home: &Path, exe: &Path) -> io::Result<()> {
        const GROUP: u32 = 0x0000_0200;
        const HIDDEN: u32 = 0x0800_0000;
        match job::inspect() {
            job::Scope::Free => {
                cmd.creation_flags(GROUP | HIDDEN);
                cmd.spawn().map(|_| ())
            }
            scope => {
                drop(cmd);
                let items = self.arguments(home, true);
                detach::launch(exe, &items)
                    .map_err(|cause| io::Error::other(format!("{}: {cause}", scope.label())))
            }
        }
    }
}

pub fn resolve(cwd: &Path) -> Outcome<PathBuf> {
    if let Ok(canon) = fs::canonicalize(cwd) {
        return Ok(normalize(canon));
    }
    if cwd.is_absolute() {
        return Ok(cwd.to_path_buf());
    }
    let base =
        env::current_dir().map_err(|e| Fault::new(Class::State, format!("current_dir: {e}")))?;
    Ok(base.join(cwd))
}

#[cfg(windows)]
pub(crate) fn normalize(path: PathBuf) -> PathBuf {
    let Some(raw) = path.to_str() else {
        return path;
    };
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path
}

#[cfg(not(windows))]
fn normalize(path: PathBuf) -> PathBuf {
    path
}

pub fn validcwd(cwd: &Path) -> Outcome<()> {
    if !cwd.exists() {
        return Err(Fault::new(
            Class::Input,
            format!("cwd does not exist: {}", cwd.display()),
        ));
    }
    if !cwd.is_dir() {
        return Err(Fault::new(
            Class::Input,
            format!("cwd is not a directory: {}", cwd.display()),
        ));
    }
    if cwd.to_str().is_none() {
        return Err(Fault::new(
            Class::Input,
            format!("cwd is not valid utf-8: {}", cwd.display()),
        ));
    }
    Ok(())
}

pub fn validtpl(store: &Store, template: &str, tier: Tier) -> Outcome<()> {
    let tpl = store
        .ledger()
        .templates
        .get(template)
        .ok_or_else(|| Fault::new(Class::Missing, format!("unknown template: {template}")))?;
    let pool = tpl.pool(tier);
    if pool.is_empty() {
        return Err(Fault::new(
            Class::Policy,
            format!("tier {} not configured in template: {template}", tier.tag()),
        ));
    }
    if !pool.iter().any(|c| c.healthy) {
        return Err(Fault::new(
            Class::Policy,
            format!("no healthy candidate in template: {template}"),
        ));
    }
    Ok(())
}

pub fn verify(
    store: &Store,
    formation: &str,
    template: &str,
    explicit: Option<Tier>,
) -> Outcome<()> {
    if let Some(t) = explicit {
        return validtpl(store, template, t);
    }
    let tpl = store
        .ledger()
        .templates
        .get(template)
        .ok_or_else(|| Fault::new(Class::Missing, format!("unknown template: {template}")))?;
    if tpl.pool(Tier::Standard).iter().any(|c| c.healthy) {
        return Ok(());
    }
    if let Some(form) = store.ledger().formations.get(formation)
        && form
            .seats
            .values()
            .filter_map(|s| s.tier)
            .any(|t| tpl.pool(t).iter().any(|c| c.healthy))
    {
        return Ok(());
    }
    validtpl(store, template, Tier::Standard)
}

pub fn binary() -> Outcome<PathBuf> {
    env::current_exe().map_err(|e| Fault::new(Class::State, format!("current_exe: {e}")))
}

fn open(path: &Path) -> Outcome<File> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .map_err(|e| Fault::new(Class::State, format!("create log dir: {e}")))?;
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| Fault::new(Class::State, format!("open serve log: {e}")))
}

pub fn log(home: &Path, formation: &str) -> Outcome<Stdio> {
    let path = home.join("logs").join(format!("serve-{formation}.log"));
    Ok(Stdio::from(open(&path)?))
}

pub fn attach(home: &Path, formation: &str) -> Outcome<()> {
    let path = home.join("logs").join(format!("serve-{formation}.log"));
    let file = open(&path)?;
    #[cfg(windows)]
    {
        job::redirect(file)
            .map_err(|e| Fault::new(Class::State, format!("redirect serve log: {e}")))?;
    }
    #[cfg(not(windows))]
    {
        let _ = file;
    }
    Ok(())
}

pub fn spawn(home: &Path, boot: &Boot, exe: &Path, log: Stdio) -> Outcome<()> {
    let mut cmd = Command::new(exe);
    cmd.args(boot.arguments(home, false))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    launch(cmd, home, boot, exe)
        .map_err(|e| Fault::new(Class::State, format!("spawn hanlin serve: {e}")))
}

#[cfg(unix)]
fn launch(mut cmd: Command, _: &Path, _: &Boot, _: &Path) -> io::Result<()> {
    cmd.process_group(0);
    cmd.spawn().map(|_| ())
}

#[cfg(windows)]
fn launch(mut cmd: Command, home: &Path, boot: &Boot, exe: &Path) -> io::Result<()> {
    const GROUP: u32 = 0x0000_0200;
    const HIDDEN: u32 = 0x0800_0000;
    const BREAKAWAY: u32 = 0x0100_0000;
    job::isolate();
    cmd.creation_flags(GROUP | HIDDEN | BREAKAWAY);
    match cmd.spawn() {
        Ok(_) => Ok(()),
        Err(err) if err.kind() == ErrorKind::PermissionDenied => boot.recover(cmd, home, exe),
        Err(err) => Err(err),
    }
}

#[cfg(not(any(unix, windows)))]
fn launch(mut cmd: Command, _: &Path, _: &Boot, _: &Path) -> io::Result<()> {
    cmd.spawn().map(|_| ())
}
