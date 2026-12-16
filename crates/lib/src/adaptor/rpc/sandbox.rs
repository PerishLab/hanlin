use std::collections::BTreeMap;
use std::env;
use std::ffi::{CString, c_char, c_int, c_long, c_uint, c_void};
use std::fs;
use std::io;
use std::mem::size_of;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(test)]
mod tests;

const CREATE: c_long = 444;
const ADD: c_long = 445;
const RESTRICT: c_long = 446;
const NONEWPRIVS: c_int = 38;
const VERSION: c_uint = 1;
const BENEATH: c_uint = 1;
const OPATH: c_int = 0x200000;
const OCLOEXEC: c_int = 0x80000;
const FILEMASK: u64 = (1 << 0) | (1 << 1) | (1 << 2) | (1 << 14);
const READEXEC: u64 = (1 << 0) | (1 << 2) | (1 << 3);

const SYSTEMRO: &[&str] = &[
    "/usr", "/bin", "/sbin", "/lib", "/lib64", "/etc", "/opt", "/run", "/sys", "/proc",
];
const SYSTEMRW: &[&str] = &["/tmp", "/var/tmp", "/dev"];
const HOMERO: &[&str] = &[
    ".local",
    ".cargo",
    ".rustup",
    ".agents",
    ".config",
    ".gitconfig",
    ".gitignore",
    ".npmrc",
    ".profile",
    ".bashrc",
    "Projects",
];
const HOMERW: &[&str] = &[
    ".cache",
    ".cargo/registry",
    ".cargo/git",
    ".simplex",
    ".plumb",
    ".ectropy",
    ".hanlin",
    ".santi",
    ".codex",
    ".gemini",
    ".claude",
    ".claude.json",
    ".grok",
    ".xai",
    ".config/antigravity",
    ".config/gcloud",
    ".local/state",
    ".local/share/hanlin",
];

#[repr(C)]
struct Ruleset {
    handled: u64,
}

#[repr(C, packed)]
struct Beneath {
    access: u64,
    fd: c_int,
}

struct Rule {
    path: CString,
    access: u64,
}

unsafe extern "C" {
    fn syscall(num: c_long, ...) -> c_long;
    fn open(path: *const c_char, flags: c_int) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn prctl(option: c_int, ...) -> c_int;
}

pub(super) fn apply(cmd: &mut Command, cwd: &Path, vars: &BTreeMap<String, String>) {
    let roots: Vec<&Path> = SYSTEMRW.iter().map(Path::new).collect();
    scoped(cmd, cwd, vars, &roots);
}

fn scoped(cmd: &mut Command, cwd: &Path, vars: &BTreeMap<String, String>, writable: &[&Path]) {
    if disabled(vars) {
        return;
    }
    let abi = unsafe { syscall(CREATE, std::ptr::null::<c_void>(), 0usize, VERSION) };
    if abi <= 0 {
        return;
    }
    let handled = mask(abi);
    let rules = collect(cwd, vars, handled, writable);
    if rules.is_empty() {
        return;
    }
    unsafe {
        cmd.pre_exec(move || enforce(handled, &rules));
    }
}

fn disabled(vars: &BTreeMap<String, String>) -> bool {
    let val = vars
        .get("HANLIN_SANDBOX")
        .cloned()
        .or_else(|| env::var("HANLIN_SANDBOX").ok());
    val.is_some_and(|v| v.trim().eq_ignore_ascii_case("off"))
}

fn mask(abi: c_long) -> u64 {
    match abi {
        1 => (1u64 << 13) - 1,
        2 => (1u64 << 14) - 1,
        _ => (1u64 << 15) - 1,
    }
}

fn lookup(vars: &BTreeMap<String, String>, key: &str) -> Option<PathBuf> {
    vars.get(key)
        .cloned()
        .or_else(|| env::var(key).ok())
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
}

fn collect(
    cwd: &Path,
    vars: &BTreeMap<String, String>,
    handled: u64,
    writable: &[&Path],
) -> Vec<Rule> {
    let mut rules = Vec::new();
    let ro = READEXEC & handled;
    for path in SYSTEMRO {
        push(&mut rules, Path::new(path), ro, handled);
    }
    for path in writable {
        push(&mut rules, path, handled, handled);
    }
    let work = fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    push(&mut rules, &work, handled, handled);
    for git in gitdirs(&work) {
        push(&mut rules, &git, handled, handled);
    }
    if let Some(home) = lookup(vars, "HOME") {
        for rel in HOMERO {
            push(&mut rules, &home.join(rel), ro, handled);
        }
        for rel in HOMERW {
            push(&mut rules, &home.join(rel), handled, handled);
        }
    }
    for key in ["CARGO_TARGET_DIR", "TMPDIR"] {
        if let Some(dir) = lookup(vars, key) {
            push(&mut rules, &dir, handled, handled);
        }
    }
    rules
}

fn push(rules: &mut Vec<Rule>, path: &Path, access: u64, handled: u64) {
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    let effective = if meta.is_dir() {
        access & handled
    } else {
        access & FILEMASK & handled
    };
    if effective == 0 {
        return;
    }
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Ok(cstr) = CString::new(target.as_os_str().as_bytes()) {
        rules.push(Rule {
            path: cstr,
            access: effective,
        });
    }
}

fn gitdirs(start: &Path) -> Vec<PathBuf> {
    let mut cur = Some(start);
    while let Some(dir) = cur {
        let dot = dir.join(".git");
        if dot.is_dir() {
            return vec![dot];
        }
        if dot.is_file() {
            return linked(&dot, dir);
        }
        cur = dir.parent();
    }
    Vec::new()
}

fn linked(dot: &Path, base: &Path) -> Vec<PathBuf> {
    let Some(dir) = gitdir(dot, base) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(root) = common(&dir) {
        out.push(root);
    }
    out.push(dir);
    out
}

fn gitdir(file: &Path, base: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(file).ok()?;
    let raw = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("gitdir:"))?
        .trim();
    if raw.is_empty() {
        return None;
    }
    let path = PathBuf::from(raw);
    let resolved = if path.is_absolute() {
        path
    } else {
        base.join(path)
    };
    Some(fs::canonicalize(&resolved).unwrap_or(resolved))
}

fn common(dir: &Path) -> Option<PathBuf> {
    let raw = fs::read_to_string(dir.join("commondir")).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = PathBuf::from(trimmed);
    let resolved = if path.is_absolute() {
        path
    } else {
        dir.join(path)
    };
    Some(fs::canonicalize(&resolved).unwrap_or(resolved))
}

fn enforce(handled: u64, rules: &[Rule]) -> io::Result<()> {
    let res = unsafe { prctl(NONEWPRIVS, 1usize, 0usize, 0usize, 0usize) };
    if res < 0 {
        return Err(io::Error::last_os_error());
    }
    let attr = Ruleset { handled };
    let fd = unsafe {
        syscall(
            CREATE,
            &attr as *const Ruleset,
            size_of::<Ruleset>(),
            0 as c_uint,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let rfd = fd as c_int;
    for rule in rules {
        let pfd = unsafe { open(rule.path.as_ptr(), OPATH | OCLOEXEC) };
        if pfd < 0 {
            continue;
        }
        let item = Beneath {
            access: rule.access,
            fd: pfd,
        };
        let added = unsafe { syscall(ADD, rfd, BENEATH, &item as *const Beneath, 0 as c_uint) };
        unsafe { close(pfd) };
        if added < 0 {
            let err = io::Error::last_os_error();
            unsafe { close(rfd) };
            return Err(err);
        }
    }
    let restricted = unsafe { syscall(RESTRICT, rfd, 0 as c_uint) };
    unsafe { close(rfd) };
    if restricted < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
