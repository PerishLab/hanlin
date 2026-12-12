mod agy;
mod callback;
pub mod caller;
mod codex;
mod fault;
mod grok;
pub mod meter;
mod rpc;
pub mod santi;
mod trace;

use crate::error::{Class, Fault, Outcome};
use crate::model::{Delivery, Policy, Usage, Vendor};
use agy::Agy;
use codex::Codex;
pub(crate) use fault::classify;
use fault::{failure, prefixed, report};
use grok::Grok;
pub use rpc::{annotate, isolated};
use santi::Santi;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
pub use trace::Evidence;

type Fence = Box<dyn FnOnce() -> bool + Send>;

thread_local! {
    static DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn deadline() -> Option<Instant> {
    DEADLINE.get()
}

fn budget(deadline: Option<Instant>, max: Duration) -> Duration {
    deadline.map_or(max, |at| {
        max.min(at.saturating_duration_since(Instant::now()))
    })
}

fn layer(depth: &str) -> Outcome<()> {
    if depth == "1" {
        return Ok(());
    }
    Err(Fault::new(
        Class::Policy,
        format!(
            "adaptor rejects depth {depth}; only depth 1 sessions are opened through the ordinary entry point"
        ),
    ))
}

pub struct Boot {
    pub vendor: Vendor,
    pub model: String,
    pub effort: Option<String>,
    pub cwd: PathBuf,
    pub primer: String,
    pub resume: Option<String>,
    pub policy: Policy,
    pub env: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Event {
    Accepted(String),
    Started(String),
    Completed(Option<Usage>),
    Exhausted(Option<Usage>, Exhaustion),
    Unknown(String),
    Failed(String),
    Limited(String),
    Auth(String),
    Closed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Exhaustion {
    pub(crate) delay: Option<u64>,
}

impl std::fmt::Display for Exhaustion {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let reset = self
            .delay
            .map_or_else(|| "unknown".to_owned(), |ms| ms.to_string());
        write!(
            output,
            "agy ACP server log (HTTP 429, scope=individual, reset_after_ms={reset}): Individual quota reached."
        )
    }
}

pub enum Session {
    Agy(Agy),
    Codex(Box<Codex>),
    Grok(Grok),
    Santi(Santi),
}

impl Session {
    pub fn connect(boot: Boot) -> Outcome<Self> {
        if let Some(depth) = boot.env.get("HANLIN_DEPTH") {
            layer(depth)?;
        }
        Self::open(boot, "1")
    }

    pub(crate) fn bounded(boot: Boot, deadline: Instant) -> Outcome<Self> {
        let prior = DEADLINE.replace(Some(deadline));
        let result = Self::connect(boot);
        DEADLINE.set(prior);
        result
    }

    pub(crate) fn scout(boot: Boot) -> Outcome<Self> {
        Self::open(boot, "2")
    }

    fn open(boot: Boot, depth: &'static str) -> Outcome<Self> {
        match boot.vendor {
            Vendor::Agy => Ok(Self::Agy(Agy::connect(boot, depth)?)),
            Vendor::Codex => Ok(Self::Codex(Box::new(Codex::connect(boot, depth)?))),
            Vendor::Grok => Ok(Self::Grok(Grok::connect(boot, depth)?)),
            Vendor::Santi => Ok(Self::Santi(Santi::connect(boot, depth)?)),
            other => Err(Fault::new(
                Class::Policy,
                format!("adaptor not implemented for {other:?}"),
            )),
        }
    }

    pub fn identity(&self) -> (&str, Option<&str>) {
        match self {
            Self::Agy(s) => (&s.session, s.confirmed.as_deref()),
            Self::Codex(s) => (&s.thread, s.confirmed.as_deref()),
            Self::Grok(s) => (&s.session, s.confirmed.as_deref()),
            Self::Santi(s) => (&s.strand, s.confirmed.as_deref()),
        }
    }

    pub(crate) fn productive(&self) -> bool {
        matches!(self, Self::Agy(session) if session.productive())
    }

    pub fn busy(&self) -> bool {
        match self {
            Self::Agy(s) => s.busy(),
            Self::Codex(s) => s.busy(),
            Self::Grok(s) => s.busy(),
            Self::Santi(s) => s.busy(),
        }
    }

    pub fn send(&mut self, text: &str) -> Outcome<Delivery> {
        match self {
            Self::Agy(s) => s.send(text),
            Self::Codex(s) => s.send(text),
            Self::Grok(s) => s.send(text),
            Self::Santi(s) => s.send(text),
        }
    }

    pub(crate) fn dispatch(&mut self, text: &str, before: Fence) -> Outcome<bool> {
        match self {
            Self::Santi(s) => s.queue(text, Some(before)).map(|_| true),
            _ if before() => self.send(text).map(|_| true),
            _ => Ok(false),
        }
    }

    pub fn poll(&mut self) -> Option<Event> {
        match self {
            Self::Agy(s) => s.poll(),
            Self::Codex(s) => s.poll(),
            Self::Grok(s) => s.poll(),
            Self::Santi(s) => s.poll(),
        }
    }

    pub fn evidence(&mut self) -> Evidence {
        match self {
            Self::Agy(s) => s.evidence(),
            Self::Codex(s) => s.evidence(),
            Self::Grok(s) => s.evidence(),
            Self::Santi(s) => s.evidence(),
        }
    }

    pub fn shutdown(&mut self) {
        match self {
            Self::Agy(s) => s.shutdown(),
            Self::Codex(s) => s.shutdown(),
            Self::Grok(s) => s.shutdown(),
            Self::Santi(s) => s.shutdown(),
        }
    }
}
