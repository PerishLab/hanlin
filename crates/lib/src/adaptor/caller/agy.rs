use super::{Class, Fault, Outcome, nonblank};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::{Command, Output};

pub(super) fn deliver(target: &str, title: &str, body: &str) -> Outcome<()> {
    let sub = ["agentapi", "send-message", "--title", title, target, body];
    let direct = ["send-message", "--title", title, target, body];
    let list = fallbacks(|key| std::env::var(key).ok());
    let bins: Vec<(&str, String, &[&str])> = list
        .into_iter()
        .map(|(tag, exe, nested)| {
            let args: &[&str] = if nested { &sub } else { &direct };
            (tag, exe, args)
        })
        .collect();
    attempt(&bins)
}

pub fn fallbacks<F>(lookup: F) -> Vec<(&'static str, String, bool)>
where
    F: Fn(&str) -> Option<String>,
{
    Bins { lookup }.list()
}

struct Bins<F> {
    lookup: F,
}

impl<F> Bins<F>
where
    F: Fn(&str) -> Option<String>,
{
    fn list(&self) -> Vec<(&'static str, String, bool)> {
        let mut list = Vec::new();
        let mut push = |tag: &'static str, exe: String, nested: bool| {
            if !list
                .iter()
                .any(|(_, cur, flag)| *cur == exe && *flag == nested)
            {
                list.push((tag, exe, nested));
            }
        };
        if let Some(exe) = self.nonblank("ANTIGRAVITY_AGENTAPI_EXE")
            && !obsolete(&exe)
        {
            push("agy agentapi", exe, true);
        }
        push("agentapi", "agentapi".to_owned(), false);
        push("agy agentapi", "agy".to_owned(), true);
        if let Some(bin) = self.home() {
            push("agy agentapi", bin, true);
        }
        list
    }

    fn home(&self) -> Option<String> {
        let root = self
            .nonblank("HOME")
            .or_else(|| self.nonblank("USERPROFILE"))?;
        let name = if cfg!(windows) { "agy.exe" } else { "agy" };
        let path = PathBuf::from(root).join(".local").join("bin").join(name);
        Some(path.to_string_lossy().into_owned())
    }

    fn nonblank(&self, name: &str) -> Option<String> {
        nonblank(&self.lookup, name)
    }
}

fn obsolete(path: &str) -> bool {
    path.ends_with(".old") || path.contains(".old/") || path.contains(".old\\")
}

pub fn attempt(bins: &[(&str, String, &[&str])]) -> Outcome<()> {
    let mut last = None;
    for (tag, exe, args) in bins {
        let mut cmd = Command::new(exe);
        cmd.args(*args);
        match cmd.output() {
            Ok(out) => match check(&out, tag) {
                Ok(()) => return Ok(()),
                Err(fault) => last = Some(fault),
            },
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => last = Some(Fault::new(Class::State, format!("spawn {tag}: {err}"))),
        }
    }
    Err(last
        .unwrap_or_else(|| Fault::new(Class::State, "spawn agy agentapi: executable not found")))
}

fn check(out: &Output, tag: &str) -> Outcome<()> {
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    let detail = if stderr.is_empty() {
        format!("{tag} exited with {}", out.status)
    } else {
        format!("{tag} failed: {stderr}")
    };
    Err(Fault::new(Class::State, detail))
}

pub(super) fn run(mut cmd: Command, tag: &str) -> Outcome<()> {
    let out = cmd
        .output()
        .map_err(|e| Fault::new(Class::State, format!("spawn {tag}: {e}")))?;
    check(&out, tag)
}
