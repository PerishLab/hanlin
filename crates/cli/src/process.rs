use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::Tier;
use hanlin::store::Store;
use std::env;
use std::fs::{self, OpenOptions};
use std::io;
#[cfg(windows)]
use std::io::ErrorKind;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

pub struct Boot {
    pub formation: String,
    pub cwd: PathBuf,
    pub template: String,
    pub tier: Tier,
    pub idle: u64,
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

pub fn log(home: &Path, formation: &str) -> Outcome<Stdio> {
    let dir = home.join("logs");
    fs::create_dir_all(&dir)
        .map_err(|e| Fault::new(Class::State, format!("create log dir: {e}")))?;
    let path = dir.join(format!("serve-{formation}.log"));
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| Fault::new(Class::State, format!("open serve log: {e}")))?;
    Ok(Stdio::from(file))
}

pub fn spawn(home: &Path, boot: &Boot, exe: &Path, log: Stdio) -> Outcome<()> {
    let mut cmd = Command::new(exe);
    cmd.arg("--home")
        .arg(home)
        .args(["serve", "--formation", &boot.formation, "--cwd"])
        .arg(&boot.cwd)
        .args([
            "--template",
            &boot.template,
            "--tier",
            boot.tier.tag(),
            "--idle",
            &boot.idle.to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    launch(&mut cmd).map_err(|e| Fault::new(Class::State, format!("spawn hanlin serve: {e}")))?;
    Ok(())
}

#[cfg(unix)]
fn launch(cmd: &mut Command) -> io::Result<Child> {
    cmd.process_group(0);
    cmd.spawn()
}

#[cfg(windows)]
fn launch(cmd: &mut Command) -> io::Result<Child> {
    const GROUP: u32 = 0x0000_0200;
    const HIDDEN: u32 = 0x0800_0000;
    const BREAKAWAY: u32 = 0x0100_0000;
    isolate();
    cmd.creation_flags(GROUP | HIDDEN | BREAKAWAY);
    match cmd.spawn() {
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            cmd.creation_flags(GROUP | HIDDEN);
            cmd.spawn()
        }
        other => other,
    }
}

#[cfg(windows)]
fn isolate() {
    unsafe extern "system" {
        fn GetStdHandle(kind: u32) -> isize;
        fn SetHandleInformation(handle: isize, mask: u32, flags: u32) -> i32;
    }
    const INHERIT: u32 = 1;
    for kind in [0xFFFF_FFF6u32, 0xFFFF_FFF5u32, 0xFFFF_FFF4u32] {
        unsafe {
            let handle = GetStdHandle(kind);
            if handle != 0 && handle != -1 {
                SetHandleInformation(handle, INHERIT, 0);
            }
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn launch(cmd: &mut Command) -> io::Result<Child> {
    cmd.spawn()
}
