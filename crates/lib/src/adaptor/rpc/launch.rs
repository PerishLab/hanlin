use crate::error::{Class, Fault, Outcome};
use crate::model::Policy;
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::path::Path;
use std::process::{Child, Command, Stdio};

pub struct Spawn<'a> {
    pub cwd: &'a Path,
    pub policy: Policy,
    pub effort: Option<&'a str>,
    pub env: &'a BTreeMap<String, String>,
    pub depth: &'static str,
}

pub(crate) fn python() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

pub fn launch(
    mock: &str,
    bin: &str,
    args: &[impl AsRef<OsStr>],
    spec: Spawn<'_>,
) -> Outcome<Child> {
    if !spec.cwd.is_dir() {
        return Err(Fault::new(
            Class::State,
            format!("working directory missing: {}", spec.cwd.display()),
        ));
    }
    let mut cmd = if let Ok(script) = env::var(mock)
        && !script.trim().is_empty()
    {
        let mut c = Command::new(python());
        c.arg("-u").arg(script);
        inject(&mut c, spec.env);
        let tag = match spec.policy {
            Policy::Autonomous => "autonomous",
            Policy::Inherit => "inherit",
        };
        c.env("PYTHONUTF8", "1").env("HANLIN_POLICY", tag);
        if let Some(eff) = spec.effort {
            c.env("HANLIN_EFFORT", eff);
        } else {
            c.env_remove("HANLIN_EFFORT");
        }
        c
    } else {
        let mut c = Command::new(bin);
        inject(&mut c, spec.env);
        #[cfg(target_os = "linux")]
        super::sandbox::apply(&mut c, spec.cwd, spec.env);
        c
    };
    cmd.args(args)
        .current_dir(spec.cwd)
        .env("HANLIN_DEPTH", spec.depth)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Fault::new(Class::State, format!("spawn {bin}: {e}")))
}

fn inject(cmd: &mut Command, vars: &BTreeMap<String, String>) {
    for (key, val) in vars {
        if !key.eq_ignore_ascii_case("HANLIN_DEPTH") {
            cmd.env(key, val);
        }
    }
}
