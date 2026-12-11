use super::{Caller, Vendor};
use std::env;

pub(super) fn blank(vendor: Vendor, target: impl Into<String>) -> Caller {
    Caller {
        vendor,
        target: target.into(),
        cursor: 0,
        digest: None,
        error: None,
        instance: None,
        held: None,
        withheld: None,
    }
}

pub(super) fn missing(thread: &str) -> String {
    format!(
        "codex callback unavailable: thread {thread} has no addressable app-server. Default TUI uses the daemon control socket; stdio app-server, codex exec, and --no-daemon have no inbound endpoint. Set HANLIN_CODEX_ENDPOINT or pass --caller none."
    )
}

pub(super) fn label(vendor: Vendor) -> &'static str {
    match vendor {
        Vendor::Agy => "agy",
        Vendor::Codex => "codex",
        Vendor::Claude => "claude",
        Vendor::Grok => "grok",
        Vendor::Santi => "santi",
    }
}

pub(super) fn envvar(name: &str) -> Option<String> {
    nonblank(&|key| env::var(key).ok(), name)
}

pub(super) fn nonblank<F>(lookup: &F, name: &str) -> Option<String>
where
    F: Fn(&str) -> Option<String>,
{
    let raw = lookup(name)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() { None } else { Some(raw) }
}
