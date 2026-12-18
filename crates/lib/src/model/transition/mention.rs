use crate::model::{Callback, Caller, Formation, Ledger, Post, State, Status, Vendor};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Destination(Vendor, String, Option<String>);

impl From<&Caller> for Destination {
    fn from(caller: &Caller) -> Self {
        Self(
            caller.vendor,
            caller.target.clone(),
            caller.instance.clone(),
        )
    }
}

impl Destination {
    pub(crate) fn matches(&self, caller: &Caller) -> bool {
        self.0 == caller.vendor && self.1 == caller.target && self.2 == caller.instance
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Request {
    destination: Option<Destination>,
    at: Option<u64>,
    pub(crate) callback: Callback,
    pub(crate) failed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Signal {
    pub post: u64,
    pub author: String,
    pub binding: Option<u64>,
    pub at: Option<u64>,
    pub callback: Option<Callback>,
    pub failed: bool,
    #[serde(rename = "manual_followup")]
    pub manual: bool,
    pub summary: String,
}

impl Post {
    pub(crate) fn directed(&self) -> bool {
        self.author != "coordinator" && self.mentions.iter().any(|m| m == "coordinator")
    }
}

impl Request {
    pub(crate) fn outcome(&self, form: &Formation) -> Callback {
        if self.callback != Callback::Pending {
            return self.callback;
        }
        if form.status != Status::Open {
            return Callback::Cancelled;
        }
        let Some((target, caller)) = self.destination.as_ref().zip(form.caller.as_ref()) else {
            return Callback::Unbound;
        };
        if !target.matches(caller) {
            return Callback::Changed;
        }
        if caller.held.is_some() {
            return Callback::Withheld;
        }
        Callback::Pending
    }
}

impl Ledger {
    pub(crate) fn track(&mut self, post: &Post) {
        if post.binding.is_none() || !post.directed() {
            return;
        }
        let caller = self.formations[&post.formation].caller.as_ref();
        self.requests.insert(
            post.id,
            Request {
                destination: caller.map(Destination::from),
                at: crate::model::epoch(std::time::SystemTime::now()),
                callback: caller.map_or(Callback::Unbound, |_| Callback::Pending),
                failed: false,
            },
        );
        for ob in self
            .obligations
            .values()
            .filter(|ob| ob.formation == post.formation && ob.state == State::Blocked)
        {
            if let Some(watch) = ob.latest().and_then(|block| self.watches.get_mut(&block))
                && watch.obligation == ob.id
                && watch.acknowledged.is_some()
            {
                watch.subsequent.push(post.sequence);
            }
        }
    }

    pub(crate) fn signals(&self, form: &Formation, serving: bool) -> Vec<Signal> {
        self.posts
            .iter()
            .filter(|p| p.formation == form.id && p.binding.is_some())
            .map(|post| {
                let request = self.requests.get(&post.id);
                let callback = post
                    .directed()
                    .then(|| request.map_or(Callback::Unknown, |r| r.outcome(form)));
                let failed = request.is_some_and(|r| r.failed);
                let manual = callback.is_some_and(|c| {
                    c != Callback::Delivered && (c != Callback::Pending || !serving)
                });
                let status = match callback {
                    None => "普通留板",
                    Some(Callback::Delivered) => "协调请求，回调已接受，接手另查",
                    Some(_) if failed => "协调请求，回调失败，送达未知",
                    Some(Callback::Pending) if !serving => "协调请求待发送，服务未运行",
                    Some(c) => c.label(),
                };
                let action = if manual { "，需主动跟进" } else { "" };
                Signal {
                    post: post.sequence,
                    author: post.author.clone(),
                    binding: post.binding,
                    at: request.and_then(|r| r.at),
                    callback,
                    failed,
                    manual,
                    summary: format!("帖 #{} ({})，{status}{action}", post.sequence, post.author),
                }
            })
            .collect()
    }
}
