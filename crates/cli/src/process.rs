use hanlin::error::{Class, Fault, Outcome};
use hanlin::store::Store;
use std::env;
use std::fs::{self, OpenOptions};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub struct Boot {
    pub formation: String,
    pub cwd: PathBuf,
    pub template: String,
    pub idle: u64,
}

pub fn resolve(cwd: &Path) -> Outcome<PathBuf> {
    if let Ok(canon) = fs::canonicalize(cwd) {
        return Ok(canon);
    }
    if cwd.is_absolute() {
        return Ok(cwd.to_path_buf());
    }
    let base =
        env::current_dir().map_err(|e| Fault::new(Class::State, format!("current_dir: {e}")))?;
    Ok(base.join(cwd))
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

pub fn validtpl(store: &Store, template: &str) -> Outcome<()> {
    let tpl = store
        .ledger()
        .templates
        .get(template)
        .ok_or_else(|| Fault::new(Class::Missing, format!("unknown template: {template}")))?;
    if !tpl.supply.iter().any(|c| c.healthy) {
        return Err(Fault::new(
            Class::Policy,
            format!("no healthy candidate in template: {template}"),
        ));
    }
    Ok(())
}

pub fn binary() -> Outcome<PathBuf> {
    env::current_exe().map_err(|e| Fault::new(Class::State, format!("current_exe: {e}")))
}

pub fn stderrlog(home: &Path, formation: &str) -> Outcome<Stdio> {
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

pub fn spawnserve(home: &Path, boot: &Boot, exe: &Path, log: Stdio) -> Outcome<()> {
    let mut cmd = Command::new(exe);
    cmd.arg("--home")
        .arg(home)
        .args(["serve", "--formation", &boot.formation, "--cwd"])
        .arg(&boot.cwd)
        .args([
            "--template",
            &boot.template,
            "--idle",
            &boot.idle.to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    detach(&mut cmd);
    cmd.spawn()
        .map_err(|e| Fault::new(Class::State, format!("spawn hanlin serve: {e}")))?;
    Ok(())
}

#[cfg(unix)]
fn detach(cmd: &mut Command) {
    cmd.process_group(0);
}

#[cfg(not(unix))]
fn detach(_: &mut Command) {}
