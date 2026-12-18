use super::mention::Destination;
use crate::model::{Caller, Change, Formation, Ledger, Obligation, State, Status, Vendor};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Callback {
    Pending,
    Unbound,
    Changed,
    Withheld,
    Unknown,
    Delivered,
    Cancelled,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Reminder {
    pub post: u64,
    pub at: u64,
    pub callback: Callback,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Watch {
    pub(crate) obligation: u64,
    pub(crate) initial: Callback,
    #[serde(default)]
    pub(crate) observed: u64,
    destination: Option<Destination>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) subsequent: Vec<u64>,
    pub(crate) acknowledged: Option<u64>,
    pub(crate) reminder: Option<Reminder>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Escalation {
    pub obligation: u64,
    pub block: Option<u64>,
    pub current: bool,
    #[serde(rename = "runner_active")]
    pub serving: bool,
    #[serde(rename = "callback_available")]
    pub available: bool,
    pub initial: Option<Callback>,
    pub summary: String,
    #[serde(rename = "blocked_at")]
    pub started: Option<u64>,
    #[serde(rename = "waiting_seconds")]
    pub waiting: Option<u64>,
    #[serde(rename = "acknowledged_at")]
    pub acknowledged: Option<u64>,
    #[serde(default, rename = "acknowledged_seconds")]
    pub elapsed: Option<u64>,
    #[serde(default, rename = "subsequent_requests")]
    pub subsequent: Vec<u64>,
    #[serde(rename = "resumed_at")]
    pub resumed: Option<u64>,
    pub reminder: Option<Reminder>,
    #[serde(rename = "manual_followup")]
    pub manual: bool,
}

impl Watch {
    pub(crate) fn new(obligation: u64, caller: Option<&Caller>) -> Self {
        Self {
            obligation,
            initial: caller.map_or(Callback::Unbound, |_| Callback::Pending),
            observed: 0,
            destination: caller.map(Destination::from),
            subsequent: Vec::new(),
            acknowledged: None,
            reminder: None,
        }
    }

    pub(crate) fn matches(&self, caller: &Caller) -> bool {
        self.destination
            .as_ref()
            .is_some_and(|target| target.matches(caller))
    }

    pub(crate) fn unavailable(&self, form: &Formation) -> Option<Callback> {
        let Some(caller) = form.caller.as_ref().filter(|_| self.destination.is_some()) else {
            return Some(Callback::Unbound);
        };
        if !self.matches(caller) {
            return Some(Callback::Changed);
        }
        let suspended = caller.vendor == Vendor::Codex && caller.withheld.is_some();
        (caller.held.is_some() || suspended).then_some(Callback::Withheld)
    }

    fn outcome(&self, form: &Formation, current: bool) -> Callback {
        if self.initial != Callback::Pending {
            return self.initial;
        }
        if !current || self.acknowledged.is_some() {
            return Callback::Cancelled;
        }
        self.unavailable(form).unwrap_or(Callback::Pending)
    }
}

impl Obligation {
    pub(crate) fn latest(&self) -> Option<u64> {
        self.blocks.keys().next_back().copied()
    }

    pub(crate) fn paused(&self, block: u64) -> bool {
        self.state == State::Blocked && self.latest() == Some(block)
    }
}

impl Ledger {
    pub(crate) fn escalations(
        &self,
        form: &Formation,
        serving: bool,
        now: Option<u64>,
    ) -> Vec<Escalation> {
        let mut events = BTreeMap::new();
        let mut resumed = BTreeMap::new();
        for event in self.transitions.iter().filter(|e| {
            self.obligations
                .get(&e.obligation)
                .is_some_and(|ob| ob.formation == form.id)
        }) {
            match event.change {
                Change::Blocked if event.at != 0 => {
                    events.insert((event.obligation, event.id), event.at);
                }
                Change::Resumed {
                    block: Some(block), ..
                } => {
                    resumed.insert((event.obligation, block), event.at);
                }
                _ => {}
            }
        }
        let mut result = Vec::new();
        for ob in self
            .obligations
            .values()
            .filter(|ob| ob.formation == form.id)
        {
            let blocked = ob.state == State::Blocked && form.status == Status::Open;
            let legacy = (blocked && ob.blocks.is_empty()).then_some(None);
            for block in ob.blocks.keys().copied().map(Some).chain(legacy) {
                let current = blocked && ob.latest() == block;
                let watch = block
                    .and_then(|id| self.watches.get(&id))
                    .filter(|w| w.obligation == ob.id);
                let started = block.and_then(|id| events.get(&(ob.id, id)).copied());
                let acknowledged = watch.and_then(|w| w.acknowledged);
                let stop = block
                    .and_then(|id| resumed.get(&(ob.id, id)).copied())
                    .filter(|at| *at != 0);
                let end = acknowledged.or(stop).or(current.then_some(now).flatten());
                let elapsed = acknowledged
                    .zip(stop.or(current.then_some(now).flatten()))
                    .and_then(|(a, b)| b.checked_sub(a))
                    .map(|ms| ms / 1000);
                let waiting = started
                    .zip(end)
                    .and_then(|(a, b)| b.checked_sub(a))
                    .map(|ms| ms / 1000);
                let reminder = watch.and_then(|w| w.reminder.clone());
                let available = watch.is_some_and(|w| w.unavailable(form).is_none());
                let offline = !serving || waiting.is_none() || !available;
                let initial = watch.map(|w| w.outcome(form, current));
                let failed = initial == Some(Callback::Unknown)
                    || reminder
                        .as_ref()
                        .is_some_and(|r| r.callback != Callback::Delivered);
                let unattended = offline || failed;
                let manual = current && acknowledged.is_none() && unattended;
                let mut item = Escalation {
                    obligation: ob.id,
                    block,
                    current,
                    serving,
                    available,
                    initial,
                    summary: String::new(),
                    started,
                    waiting,
                    acknowledged,
                    elapsed,
                    subsequent: watch.map(|w| w.subsequent.clone()).unwrap_or_default(),
                    resumed: stop,
                    reminder,
                    manual,
                };
                item.summary = item.describe();
                result.push(item);
            }
        }
        result
    }
}

impl Escalation {
    fn describe(&self) -> String {
        let number =
            |value: Option<u64>| value.map_or_else(|| "未知".to_owned(), |v| v.to_string());
        let flag = |value| if value { "是" } else { "否" };
        let notice = self.reminder.as_ref().map_or_else(
            || "未追加".to_owned(),
            |r| format!("帖 #{}，回调 {}", r.post, r.callback.label()),
        );
        let acknowledged = self.acknowledged.map_or_else(
            || "未接手".to_owned(),
            |at| {
                format!(
                    "已接手 ({at})，接手后未恢复时长 {} 秒，期间编队协调请求帖 {:?}",
                    number(self.elapsed),
                    self.subsequent
                )
            },
        );
        let recovery = if self.current {
            "未恢复".to_owned()
        } else {
            format!("恢复时间 {}", number(self.resumed))
        };
        format!(
            "义务 #{} 阻塞 #{}，当前 {}，等待 {} 秒，服务运行 {}，原回调可用 {}，即时通知 {}，{}，提醒 {}，{}，原阻塞通知需主动跟进 {}。后续协调请求请按帖查看投递和跟进状态",
            self.obligation,
            number(self.block),
            flag(self.current),
            number(self.waiting),
            flag(self.serving),
            flag(self.available),
            self.initial.map_or("未知", Callback::label),
            acknowledged,
            notice,
            recovery,
            flag(self.manual)
        )
    }
}

impl Callback {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Pending => "待发送",
            Self::Unbound => "未绑定",
            Self::Changed => "目标已变更",
            Self::Withheld => "已隔离",
            Self::Unknown => "送达未知",
            Self::Delivered => "已送达",
            Self::Cancelled => "已取消",
        }
    }
}
