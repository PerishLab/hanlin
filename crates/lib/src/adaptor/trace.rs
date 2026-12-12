use crate::model::Vendor;
use serde_json::Value;

const MAXBUF: usize = 2048;
const STOPLIMIT: usize = 64;
const ERRLIMIT: usize = 200;
const OUTLIMIT: usize = 240;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Evidence {
    pub vendor: Option<Vendor>,
    pub session: Option<String>,
    pub stop: Option<String>,
    pub exit: Option<String>,
    pub stderr: Option<String>,
    pub output: Option<String>,
}

impl Evidence {
    pub fn format(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(stop) = self.stop.as_deref().and_then(|s| snippet(s, STOPLIMIT)) {
            parts.push(format!("stop={stop}"));
        }
        if let Some(exit) = self.exit.as_deref().and_then(|s| snippet(s, STOPLIMIT)) {
            parts.push(format!("exit={exit}"));
        }
        if let Some(sid) = self.session.as_deref().and_then(|s| snippet(s, STOPLIMIT)) {
            match self.vendor {
                Some(v) => parts.push(format!("session={}:{sid}", v.tag())),
                None => parts.push(format!("session={sid}")),
            }
        }
        if let Some(err) = self.stderr.as_deref().and_then(|s| snippet(s, ERRLIMIT)) {
            parts.push(format!("stderr=\"{}\"", quote(&err)));
        }
        if let Some(out) = self.output.as_deref().and_then(|s| snippet(s, OUTLIMIT)) {
            parts.push(format!("last=\"{}\"", quote(&out)));
        }
        (!parts.is_empty()).then(|| parts.join("; "))
    }

    pub fn attach(&self, base: String) -> String {
        match self.format() {
            Some(extra) => format!("{base} ({extra})"),
            None => base,
        }
    }
}

#[derive(Default)]
pub struct Trace {
    stop: Option<String>,
    turn: String,
    last: Option<String>,
    exit: Option<String>,
}

impl Trace {
    pub fn begin(&mut self) {
        self.stop = None;
        self.turn.clear();
    }

    pub fn stop(&mut self, reason: Option<&str>) {
        if let Some(val) = reason.map(str::trim).filter(|s| !s.is_empty()) {
            self.stop = Some(val.to_owned());
        }
    }

    pub fn exit(&mut self, status: Option<String>) {
        if status.is_some() {
            self.exit = status;
        }
    }

    pub fn push(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.turn.push_str(text);
        bound(&mut self.turn, MAXBUF);
        if !self.turn.trim().is_empty() {
            self.last = Some(self.turn.clone());
        }
    }

    pub fn replace(&mut self, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        self.turn.clear();
        self.turn.push_str(text);
        bound(&mut self.turn, MAXBUF);
        self.last = Some(self.turn.clone());
    }

    pub(super) fn responded(&self) -> bool {
        !self.turn.trim().is_empty()
    }

    pub fn acp(&mut self, msg: &Value) {
        if msg.get("method").and_then(Value::as_str) == Some("session/update") {
            let Some(update) = msg.pointer("/params/update") else {
                return;
            };
            let kind = update.get("sessionUpdate").and_then(Value::as_str);
            if matches!(kind, Some("agent_message_chunk" | "agent_message"))
                && let Some(content) = update.get("content")
            {
                let text = extract(content);
                self.push(&text);
            }
            return;
        }
        let Some(result) = msg.get("result") else {
            return;
        };
        self.stop(result.get("stopReason").and_then(Value::as_str));
        if self.turn.trim().is_empty()
            && let Some(text) = result
                .get("text")
                .or_else(|| result.get("output"))
                .and_then(Value::as_str)
        {
            self.push(text);
        }
    }

    pub fn codex(&mut self, msg: &Value, thread: &str) {
        if let Some(tid) = msg.pointer("/params/threadId").and_then(Value::as_str)
            && tid != thread
        {
            return;
        }
        let Some(method) = msg.get("method").and_then(Value::as_str) else {
            return;
        };
        match method {
            "item/agentMessage/delta" => {
                if let Some(delta) = msg.pointer("/params/delta").and_then(Value::as_str) {
                    self.push(delta);
                }
            }
            "item/completed" => {
                if msg.pointer("/params/item/type").and_then(Value::as_str) == Some("agentMessage")
                    && let Some(item) = msg.pointer("/params/item")
                {
                    let text = item
                        .get("text")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .unwrap_or_else(|| item.get("content").map(extract).unwrap_or_default());
                    self.replace(&text);
                }
            }
            "codex/event/agent_message" => {
                if let Some(text) = msg.pointer("/params/msg/message").and_then(Value::as_str) {
                    self.replace(text);
                }
            }
            _ => {}
        }
    }

    pub fn evidence(
        &self,
        vendor: Vendor,
        session: &str,
        stderr: Option<String>,
        exit: Option<String>,
    ) -> Evidence {
        Evidence {
            vendor: Some(vendor),
            session: (!session.trim().is_empty()).then(|| session.to_owned()),
            stop: self.stop.clone(),
            exit: self.exit.clone().or(exit),
            stderr: stderr.and_then(|s| snippet(&s, ERRLIMIT)),
            output: self.last.as_deref().and_then(|s| snippet(s, OUTLIMIT)),
        }
    }
}

fn extract(val: &Value) -> String {
    if let Some(s) = val.as_str() {
        return s.to_owned();
    }
    if let Some(arr) = val.as_array() {
        let parts: Vec<String> = arr.iter().map(extract).filter(|s| !s.is_empty()).collect();
        return parts.join("");
    }
    val.get("text")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_default()
}

fn bound(buf: &mut String, limit: usize) {
    if buf.len() <= limit {
        return;
    }
    let cut = buf.len() - limit;
    let mut idx = cut;
    while idx < buf.len() && !buf.is_char_boundary(idx) {
        idx += 1;
    }
    buf.drain(..idx);
}

fn quote(raw: &str) -> String {
    raw.replace('"', "'")
}

pub(crate) fn snippet(raw: &str, limit: usize) -> Option<String> {
    let mut clean = String::new();
    let mut space = true;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !space {
                clean.push(' ');
                space = true;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        clean.push(ch);
        space = false;
    }
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() <= limit {
        return Some(trimmed.to_owned());
    }
    let budget = limit.saturating_sub(3);
    let mut end = 0;
    for (idx, ch) in trimmed.char_indices() {
        let next = idx + ch.len_utf8();
        if next > budget {
            break;
        }
        end = next;
    }
    let mut out = trimmed[..end].to_owned();
    out.push_str("...");
    Some(out)
}
