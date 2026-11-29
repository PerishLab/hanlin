use super::rpc::python;
use crate::error::{Class, Fault, Outcome};
use crate::model::{Caller, Vendor};
use std::env;
use std::io::ErrorKind;
use std::process::{Command, Output};

pub fn resolve(spec: &str) -> Outcome<Option<Caller>> {
    resolvewith(spec, |key| env::var(key).ok())
}

pub fn resolvewith<F>(spec: &str, lookup: F) -> Outcome<Option<Caller>>
where
    F: Fn(&str) -> Option<String>,
{
    if spec == "none" {
        return Ok(None);
    }
    if spec != "auto" {
        return parse(spec).map(Some);
    }
    if let Some(raw) = nonblank(&lookup, "HANLIN_CALLER") {
        if raw == "none" {
            return Ok(None);
        }
        return parse(&raw).map(Some);
    }
    let mocked = nonblank(&lookup, "HANLIN_MOCK_CALLER").is_some();
    let clean = nonblank(&lookup, "HANLIN_MOCK_AGY").is_none()
        && nonblank(&lookup, "HANLIN_MOCK_CODEX").is_none();
    if (mocked || clean)
        && let Some(cid) = nonblank(&lookup, "ANTIGRAVITY_CONVERSATION_ID")
    {
        return Ok(Some(Caller {
            vendor: Vendor::Agy,
            target: cid,
            cursor: 0,
            digest: None,
            error: None,
        }));
    }
    Ok(None)
}

pub fn parse(spec: &str) -> Outcome<Caller> {
    let Some((left, right)) = spec.split_once(':') else {
        return Err(Fault::new(Class::Input, "expected vendor:target"));
    };
    let vendor = match left {
        "agy" => Vendor::Agy,
        "codex" => Vendor::Codex,
        "claude" => Vendor::Claude,
        "grok" => Vendor::Grok,
        _ => return Err(Fault::new(Class::Input, format!("unknown vendor: {left}"))),
    };
    if right.trim().is_empty() {
        return Err(Fault::new(Class::Input, "caller target must not be empty"));
    }
    Ok(Caller {
        vendor,
        target: right.to_owned(),
        cursor: 0,
        digest: None,
        error: None,
    })
}

pub fn supported(caller: &Caller) -> Outcome<()> {
    if envvar("HANLIN_MOCK_CALLER").is_some() || caller.vendor == Vendor::Agy {
        return Ok(());
    }
    Err(Fault::new(
        Class::Policy,
        format!("caller callback not supported for {}", label(caller.vendor)),
    ))
}

pub fn deliver(caller: &Caller, title: &str, body: &str) -> Outcome<()> {
    if let Some(script) = envvar("HANLIN_MOCK_CALLER") {
        let mut cmd = Command::new(python());
        cmd.arg("-u")
            .arg(script)
            .env("PYTHONUTF8", "1")
            .arg(label(caller.vendor))
            .arg(&caller.target)
            .arg(title)
            .arg(body);
        return run(cmd, "mock caller");
    }
    match caller.vendor {
        Vendor::Agy => agydeliver(&caller.target, title, body),
        other => Err(Fault::new(
            Class::Policy,
            format!("caller callback not supported for {}", label(other)),
        )),
    }
}

fn agydeliver(target: &str, title: &str, body: &str) -> Outcome<()> {
    if let Some(exe) = envvar("ANTIGRAVITY_AGENTAPI_EXE") {
        let mut cmd = Command::new(exe);
        cmd.args(["agentapi", "send-message", "--title", title, target, body]);
        return run(cmd, "agy agentapi");
    }
    let mut primary = Command::new("agentapi");
    primary.args(["send-message", "--title", title, target, body]);
    match primary.output() {
        Ok(out) => check(&out, "agentapi"),
        Err(err) if err.kind() == ErrorKind::NotFound => {
            let mut fallback = Command::new("agy");
            fallback.args(["agentapi", "send-message", "--title", title, target, body]);
            run(fallback, "agy agentapi")
        }
        Err(err) => Err(Fault::new(Class::State, format!("spawn agentapi: {err}"))),
    }
}

fn run(mut cmd: Command, tag: &str) -> Outcome<()> {
    let out = cmd
        .output()
        .map_err(|e| Fault::new(Class::State, format!("spawn {tag}: {e}")))?;
    check(&out, tag)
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

fn label(vendor: Vendor) -> &'static str {
    match vendor {
        Vendor::Agy => "agy",
        Vendor::Codex => "codex",
        Vendor::Claude => "claude",
        Vendor::Grok => "grok",
    }
}

fn envvar(name: &str) -> Option<String> {
    nonblank(&|k| env::var(k).ok(), name)
}

fn nonblank<F>(lookup: &F, name: &str) -> Option<String>
where
    F: Fn(&str) -> Option<String>,
{
    let raw = lookup(name)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() { None } else { Some(raw) }
}
