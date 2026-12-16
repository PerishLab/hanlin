#[cfg(test)]
mod tests;
use clap::ValueEnum;
pub use hanlin::adaptor::caller::bind as caller;
use hanlin::engine::Pin;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{Caller, Candidate, Delivery, Duty, Origin, Policy, Tier, Vendor};
use serde::Serialize;
use std::env;
use std::path::PathBuf;

#[derive(Clone, Copy, ValueEnum)]
pub enum Runtime {
    Agy,
    Codex,
    Claude,
    Grok,
    Santi,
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
    Policy,
    Limited,
    Auth,
}

#[derive(Clone, Copy, Default, ValueEnum)]
pub enum Access {
    #[default]
    Autonomous,
    Inherit,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Level {
    #[value(help = "Low uncertainty, mechanical work or strong deterministic checks")]
    Light,
    #[value(help = "Routine engineering changes")]
    Standard,
    #[value(help = "Difficult engineering with a known direction")]
    Heavy,
    #[value(help = "Unclear complexity, unknown root cause or architecture-wide investigation")]
    Leader,
}

pub const TIERING: &str = "\
Choose the tier by uncertainty and deterministic gate coverage.
Start with light for mechanical work, read-only surveys, and work strongly covered by deterministic gates.

Before using leader, ask the user unless they already authorized it for this delegation.
Explain what remains uncertain, which lower-cost investigations or splits you tried,
and how many seats need leader.";

pub fn window() -> String {
    use hanlin::model::Window;
    format!(
        "Remind the caller once from the obligation's first started observation (short {} min, medium {} min)",
        Window::Short.minutes(),
        Window::Medium.minutes()
    )
}

pub fn repairs() -> String {
    format!(
        "Maximum automatic repairs per formation (default {}, 0 escalates on the first rejection)",
        hanlin::model::allowance()
    )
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
    plumb::config::data("hanlin")
        .ok_or_else(|| Fault::new(Class::State, "resolve data home for hanlin state"))
}

pub fn pair(raw: &str) -> Outcome<Pin> {
    let Some((left, right)) = raw.split_once(':') else {
        return Err(Fault::new(Class::Input, "expected vendor:model"));
    };
    let vendor = match left {
        "agy" => Vendor::Agy,
        "codex" => Vendor::Codex,
        "claude" => Vendor::Claude,
        "grok" => Vendor::Grok,
        "santi" => Vendor::Santi,
        _ => return Err(Fault::new(Class::Input, format!("unknown vendor: {left}"))),
    };
    let (model, effort) = match right.split_once('@') {
        Some((m, e)) => (m, Some(effort(e)?)),
        None => (right, None),
    };
    if model.trim().is_empty() {
        return Err(Fault::new(Class::Input, "model must not be empty"));
    }
    if vendor == Vendor::Santi {
        Path(model).validate()?;
    }
    Ok((vendor, model.to_owned(), effort))
}

struct Path<'a>(&'a str);

impl Path<'_> {
    fn validate(&self) -> Outcome<()> {
        let segs: Vec<&str> = self.0.split('/').collect();
        let valid = match segs.as_slice() {
            [provider, family, scene] => word(provider) && word(family) && dotted(scene),
            _ => false,
        };
        if valid {
            return Ok(());
        }
        Err(Fault::new(
            Class::Input,
            format!(
                "invalid santi candidate '{}'; expected santi:<provider>/<family>/<scenario>[@effort]",
                self.0
            ),
        ))
    }
}

fn dotted(scene: &str) -> bool {
    scene.len() <= 120 && scene.split('.').count() <= 3 && scene.split('.').all(word)
}

fn word(part: &str) -> bool {
    !part.is_empty() && part.len() <= 120 && part.bytes().all(|b| b.is_ascii_lowercase())
}

pub fn candidates(supply: &[String]) -> Outcome<Vec<Candidate>> {
    supply
        .iter()
        .map(|s| {
            pair(s).map(|(vendor, model, effort)| Candidate {
                vendor,
                model,
                effort,
                healthy: true,
            })
        })
        .collect()
}

fn effort(raw: &str) -> Outcome<String> {
    if matches!(raw, "low" | "medium" | "high" | "xhigh") {
        return Ok(raw.to_owned());
    }
    Err(Fault::new(Class::Input, format!("unknown effort: {raw}")))
}

pub fn split(raw: &str) -> Outcome<(String, String)> {
    let Some((left, right)) = raw.split_once(':') else {
        return Err(Fault::new(Class::Input, "expected seat:role"));
    };
    Ok((left.to_owned(), right.to_owned()))
}

pub fn target(spec: Option<&str>) -> Outcome<Option<Caller>> {
    let Some(bound) = spec.map(caller).transpose()? else {
        return Ok(None);
    };
    if let Some(reason) = bound.unavailable {
        eprintln!("{reason}");
    }
    Ok(bound.caller)
}

pub fn origin(parts: &[String]) -> Outcome<Option<Origin>> {
    match parts {
        [] => Ok(None),
        [runtime, namespace, session] => Origin::new(runtime, namespace, session).map(Some),
        _ => Err(Fault::new(
            Class::Input,
            "--origin requires a runtime, namespace and session",
        )),
    }
}

pub fn codex() -> Option<Origin> {
    let session = env::var("CODEX_THREAD_ID").ok()?;
    let namespace = env::var("HANLIN_CODEX_NAMESPACE").ok()?;
    Origin::new("codex", &namespace, &session).ok()
}

pub fn agy() -> Option<Origin> {
    let session = env::var("ANTIGRAVITY_CONVERSATION_ID").ok()?;
    let session = session.trim();
    if session.is_empty() {
        return None;
    }
    let namespace = env::var("HANLIN_AGY_NAMESPACE").unwrap_or_default();
    let namespace = if namespace.trim().is_empty() {
        "antigravity"
    } else {
        namespace.trim()
    };
    Origin::new("agy", namespace, session).ok()
}

pub fn runtime(val: Runtime) -> Vendor {
    match val {
        Runtime::Agy => Vendor::Agy,
        Runtime::Codex => Vendor::Codex,
        Runtime::Claude => Vendor::Claude,
        Runtime::Grok => Vendor::Grok,
        Runtime::Santi => Vendor::Santi,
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
        Signal::Policy => Delivery::Policy,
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

pub fn level(val: Level) -> Tier {
    match val {
        Level::Light => Tier::Light,
        Level::Standard => Tier::Standard,
        Level::Heavy => Tier::Heavy,
        Level::Leader => Tier::Leader,
    }
}
