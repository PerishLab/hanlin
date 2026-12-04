mod agy;
mod callback;
pub mod caller;
mod codex;
mod grok;
mod meter;
mod rpc;
mod trace;

use crate::error::{Class, Fault, Outcome};
use crate::model::{Delivery, Policy, Usage, Vendor};
use agy::Agy;
use codex::Codex;
use grok::Grok;
use std::path::PathBuf;
pub use trace::Evidence;

pub struct Boot {
    pub vendor: Vendor,
    pub model: String,
    pub effort: Option<String>,
    pub cwd: PathBuf,
    pub primer: String,
    pub resume: Option<String>,
    pub policy: Policy,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Event {
    Accepted(String),
    Started(String),
    Completed(Option<Usage>),
    Unknown(String),
    Failed(String),
    Limited(String),
    Auth(String),
    Closed,
}

pub enum Session {
    Agy(Agy),
    Codex(Box<Codex>),
    Grok(Grok),
}

impl Session {
    pub fn connect(boot: Boot) -> Outcome<Self> {
        match boot.vendor {
            Vendor::Agy => Ok(Self::Agy(Agy::connect(boot)?)),
            Vendor::Codex => Ok(Self::Codex(Box::new(Codex::connect(boot)?))),
            Vendor::Grok => Ok(Self::Grok(Grok::connect(boot)?)),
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
        }
    }

    pub fn busy(&self) -> bool {
        match self {
            Self::Agy(s) => s.busy(),
            Self::Codex(s) => s.busy(),
            Self::Grok(s) => s.busy(),
        }
    }

    pub fn send(&mut self, text: &str) -> Outcome<Delivery> {
        match self {
            Self::Agy(s) => s.send(text),
            Self::Codex(s) => s.send(text),
            Self::Grok(s) => s.send(text),
        }
    }

    pub fn poll(&mut self) -> Option<Event> {
        match self {
            Self::Agy(s) => s.poll(),
            Self::Codex(s) => s.poll(),
            Self::Grok(s) => s.poll(),
        }
    }

    pub fn evidence(&mut self) -> Evidence {
        match self {
            Self::Agy(s) => s.evidence(),
            Self::Codex(s) => s.evidence(),
            Self::Grok(s) => s.evidence(),
        }
    }

    pub fn shutdown(&mut self) {
        match self {
            Self::Agy(s) => s.shutdown(),
            Self::Codex(s) => s.shutdown(),
            Self::Grok(s) => s.shutdown(),
        }
    }
}

pub(crate) fn classify(detail: String) -> Event {
    let lower = detail.to_ascii_lowercase();
    if lower.contains("quota") || lower.contains("rate") || lower.contains("429") {
        return Event::Limited(detail);
    }
    if lower.contains("auth") || lower.contains("login") || lower.contains("401") {
        return Event::Auth(detail);
    }
    Event::Failed(detail)
}
