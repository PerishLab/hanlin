use serde::{Deserialize, Serialize};
use std::str::FromStr;
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Window {
    Short,
    Medium,
}

impl Window {
    pub fn minutes(self) -> u64 {
        match self {
            Self::Short => 15,
            Self::Medium => 45,
        }
    }
}

impl FromStr for Window {
    type Err = &'static str;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw {
            "short" => Ok(Self::Short),
            "medium" => Ok(Self::Medium),
            _ => Err("expected short or medium"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Timing {
    pub window: Window,
    pub started: Option<SystemTime>,
    pub notice: Option<u64>,
}

impl Timing {
    pub(crate) fn new(window: Window) -> Self {
        Self {
            window,
            started: None,
            notice: None,
        }
    }

    pub(crate) fn elapsed(self, now: SystemTime) -> Option<u64> {
        let seconds = now.duration_since(self.started?).ok()?.as_secs();
        (self.notice.is_none() && seconds >= self.window.minutes() * 60).then_some(seconds)
    }
}
