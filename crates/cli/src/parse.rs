use clap::ValueEnum;
use hanlin::adaptor::caller::{resolve, supported};
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{Caller, Delivery, Duty, Policy, Vendor};
use serde::Serialize;
use std::env;
use std::path::PathBuf;

#[derive(Clone, Copy, ValueEnum)]
pub enum Runtime {
    Agy,
    Codex,
    Claude,
    Grok,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Kind {
    Implement,
    Repair,
    Verify,
    Decide,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Signal {
    Queued,
    Accepted,
    Started,
    Completed,
    Unknown,
    Failed,
    Limited,
    Auth,
}

#[derive(Clone, Copy, Default, ValueEnum)]
pub enum Access {
    #[default]
    Autonomous,
    Inherit,
}

pub fn render<T: Serialize>(value: &T, pretty: bool) -> Outcome<String> {
    if pretty {
        serde_json::to_string_pretty(value).map_err(|e| Fault::new(Class::State, e.to_string()))
    } else {
        serde_json::to_string(value).map_err(|e| Fault::new(Class::State, e.to_string()))
    }
}

pub fn home(explicit: Option<PathBuf>) -> Outcome<PathBuf> {
    if let Some(path) = explicit {
        return Ok(path);
    }
    if let Ok(raw) = env::var("HANLIN_HOME")
        && !raw.trim().is_empty()
    {
        return Ok(PathBuf::from(raw));
    }
    let root =
        env::var("HOME").map_err(|_| Fault::new(Class::State, "resolve HOME for hanlin state"))?;
    Ok(PathBuf::from(root).join(".local/share/hanlin"))
}

pub fn pair(raw: &str) -> Outcome<(Vendor, String)> {
    let Some((left, right)) = raw.split_once(':') else {
        return Err(Fault::new(Class::Input, "expected vendor:model"));
    };
    let vendor = match left {
        "agy" => Vendor::Agy,
        "codex" => Vendor::Codex,
        "claude" => Vendor::Claude,
        "grok" => Vendor::Grok,
        _ => return Err(Fault::new(Class::Input, format!("unknown vendor: {left}"))),
    };
    if right.trim().is_empty() {
        return Err(Fault::new(Class::Input, "model must not be empty"));
    }
    Ok((vendor, right.to_owned()))
}

pub fn split(raw: &str) -> Outcome<(String, String)> {
    let Some((left, right)) = raw.split_once(':') else {
        return Err(Fault::new(Class::Input, "expected seat:role"));
    };
    Ok((left.to_owned(), right.to_owned()))
}

pub fn caller(spec: &str) -> Outcome<Option<Caller>> {
    let resolved = resolve(spec)?;
    if let Some(ref item) = resolved {
        supported(item)?;
    }
    Ok(resolved)
}

pub fn runtime(val: Runtime) -> Vendor {
    match val {
        Runtime::Agy => Vendor::Agy,
        Runtime::Codex => Vendor::Codex,
        Runtime::Claude => Vendor::Claude,
        Runtime::Grok => Vendor::Grok,
    }
}

pub fn kind(val: Kind) -> Duty {
    match val {
        Kind::Implement => Duty::Implement,
        Kind::Repair => Duty::Repair,
        Kind::Verify => Duty::Verify,
        Kind::Decide => Duty::Decide,
    }
}

pub fn signal(val: Signal) -> Delivery {
    match val {
        Signal::Queued => Delivery::Queued,
        Signal::Accepted => Delivery::Accepted,
        Signal::Started => Delivery::Started,
        Signal::Completed => Delivery::Completed,
        Signal::Unknown => Delivery::Unknown,
        Signal::Failed => Delivery::Failed,
        Signal::Limited => Delivery::Limited,
        Signal::Auth => Delivery::Auth,
    }
}

pub fn policy(val: Access) -> Policy {
    match val {
        Access::Autonomous => Policy::Autonomous,
        Access::Inherit => Policy::Inherit,
    }
}
