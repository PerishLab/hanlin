use super::config::{Config, loopback, secret};
use crate::adaptor::trace::snippet;
use crate::adaptor::{Boot, budget, deadline};
use crate::error::{Class, Fault, Outcome};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};
use ureq::Agent;
use ureq::http::Response;

const ERRLIMIT: usize = 200;
const LIMIT: u64 = 8 * 1024;
const CAP: u64 = 32 * 1024 * 1024;
const BRIEF: Duration = Duration::from_secs(2);

pub struct Reply {
    pub status: u16,
    pub body: String,
}

#[derive(Clone)]
pub struct Client {
    cfg: Config,
    agent: Agent,
    stream: Agent,
    deadline: Option<Instant>,
}

impl Client {
    pub fn new(cfg: Config) -> Self {
        let local = loopback(&cfg.base);
        let mut base = Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_global(Some(Duration::from_secs(90)));
        let mut sse = Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(10)))
            .timeout_per_read(Some(Duration::from_millis(500)));
        if local {
            base = base.proxy(None);
            sse = sse.proxy(None);
        }
        Self {
            cfg,
            agent: base.build().into(),
            stream: sse.build().into(),
            deadline: deadline(),
        }
    }

    pub fn redact(&self, text: String) -> String {
        match self.cfg.token.as_deref() {
            Some(tok) if !tok.is_empty() => text.replace(tok, "[REDACTED]"),
            _ => text,
        }
    }

    pub fn open(&self, boot: &Boot) -> Outcome<(String, Option<String>)> {
        if let Some(id) = boot.resume.as_deref() {
            let url = format!("{}/api/v1/strands/{id}/inference", self.cfg.base);
            let payload = json!({
                "scenario": boot.model,
                "reasoning_effort": boot.effort,
            });
            let reply = self.patch(&url, &payload)?;
            self.check(&reply, "patch strand inference")?;
            let parsed = serde_json::from_str::<Value>(&reply.body).ok();
            let confirmed = parsed.as_ref().and_then(scenario);
            return Ok((id.to_owned(), confirmed));
        }
        let url = format!("{}/api/v1/strands", self.cfg.base);
        let inference = match boot.effort.as_deref() {
            Some(eff) => json!({"scenario": boot.model, "reasoning_effort": eff}),
            None => json!({"scenario": boot.model}),
        };
        let reply = self.post(&url, &json!({"inference": inference}))?;
        self.check(&reply, "create strand")?;
        let parsed: Value = serde_json::from_str(&reply.body).map_err(|err| {
            Fault::new(
                Class::State,
                self.redact(format!("santi create strand json: {err}")),
            )
        })?;
        let id = nonempty(parsed.pointer("/strand/id"))
            .ok_or_else(|| Fault::new(Class::State, "santi create strand missing /strand/id"))?;
        let confirmed = scenario(&parsed);
        Ok((id, confirmed))
    }

    pub fn environ(
        &self,
        strand: &str,
        cwd: &Path,
        extra: &BTreeMap<String, String>,
        depth: &str,
    ) -> Outcome<()> {
        for (key, val) in extra {
            if secret(key) || matches!(key.as_str(), "SANTI_BASE_URL" | "SANTI_HOME") {
                continue;
            }
            self.setenv(strand, key, val)?;
        }
        self.setenv(strand, "HANLIN_DEPTH", depth)?;
        let dir = cwd.display().to_string();
        self.setenv(strand, "HANLIN_CWD", &dir)?;
        Ok(())
    }

    pub fn events(&self, strand: &str) -> Result<Response<ureq::Body>, String> {
        let url = format!("{}/api/v1/strands/{strand}/events", self.cfg.base);
        let mut req = self.stream.get(&url).header("Accept", "text/event-stream");
        if let Some(deadline) = self.deadline {
            req = req
                .config()
                .timeout_recv_response(Some(budget(Some(deadline), Duration::from_secs(10))))
                .build();
        }
        if let Some(token) = self.cfg.token.as_deref() {
            req = req.header("Authorization", &format!("Bearer {token}"));
        }
        req.call().map_err(|err| self.redact(err.to_string()))
    }

    pub fn send(&self, strand: &str, text: &str) -> Result<Reply, String> {
        let url = format!("{}/api/v1/strands/{strand}/send", self.cfg.base);
        let body = json!({"content": [{"type": "text", "text": text}]});
        self.submit(&url, &body)
    }

    pub fn receipt(&self, inbox: &str) -> Result<Reply, String> {
        let url = format!("{}/api/v1/receipts/{inbox}", self.cfg.base);
        self.fetch(&url, None)
    }

    pub fn runtime(&self, strand: &str) -> Result<Reply, String> {
        let url = format!("{}/api/v1/strands/{strand}/runtime", self.cfg.base);
        self.fetch(&url, None)
    }

    pub fn interrupt(&self, strand: &str, tracked: Option<String>) -> Option<String> {
        let deadline = Instant::now() + BRIEF;
        let turn = tracked.or_else(|| self.activity(strand))?;
        let budget = deadline.checked_duration_since(Instant::now())?;
        let url = format!("{}/api/v1/turns/{turn}/stop", self.cfg.base);
        let mut req = self
            .agent
            .post(&url)
            .header("Content-Type", "application/json")
            .config()
            .timeout_global(Some(budget))
            .build();
        if let Some(token) = self.cfg.token.as_deref() {
            req = req.header("Authorization", &format!("Bearer {token}"));
        }
        let _ = req.send("{}");
        Some(turn)
    }

    pub(super) fn activity(&self, strand: &str) -> Option<String> {
        let url = format!("{}/api/v1/strands/{strand}/activity", self.cfg.base);
        let reply = self.fetch(&url, Some(BRIEF)).ok()?;
        if !(200..300).contains(&reply.status) {
            return None;
        }
        let parsed: Value = serde_json::from_str(&reply.body).ok()?;
        nonempty(parsed.pointer("/current/turn"))
    }

    fn setenv(&self, strand: &str, key: &str, val: &str) -> Outcome<()> {
        let url = format!("{}/api/v1/strands/{strand}/environment", self.cfg.base);
        let reply = self.post(&url, &json!({"name": key, "value": val}))?;
        self.check(&reply, "set strand environment")
    }

    fn check(&self, reply: &Reply, action: &str) -> Outcome<()> {
        if (200..300).contains(&reply.status) {
            return Ok(());
        }
        let detail = brief(&self.redact(reply.body.chars().take(LIMIT as usize).collect()));
        match reply.status {
            401 | 403 => Err(Fault::new(
                Class::Policy,
                format!(
                    "santi {action} HTTP {} unauthorized: {detail}",
                    reply.status
                ),
            )),
            429 => Err(Fault::new(
                Class::Policy,
                format!("santi {action} HTTP 429 rate limited: {detail}"),
            )),
            code => Err(Fault::new(
                Class::State,
                format!("santi {action} HTTP {code}: {detail}"),
            )),
        }
    }

    fn post(&self, url: &str, payload: &Value) -> Outcome<Reply> {
        self.submit(url, payload).map_err(|err| {
            Fault::new(
                Class::State,
                self.redact(format!("santi POST failed: {err}")),
            )
        })
    }

    fn patch(&self, url: &str, payload: &Value) -> Outcome<Reply> {
        let raw = serde_json::to_string(payload)
            .map_err(|err| Fault::new(Class::State, err.to_string()))?;
        let mut req = self
            .agent
            .patch(url)
            .header("Content-Type", "application/json");
        if self.deadline.is_some() {
            req = req
                .config()
                .timeout_global(Some(budget(self.deadline, Duration::from_secs(90))))
                .build();
        }
        if let Some(token) = self.cfg.token.as_deref() {
            req = req.header("Authorization", &format!("Bearer {token}"));
        }
        let resp = req.send(raw).map_err(|err| {
            Fault::new(
                Class::State,
                self.redact(format!("santi PATCH failed: {err}")),
            )
        })?;
        finish(resp).map_err(|err| {
            Fault::new(
                Class::State,
                self.redact(format!("santi PATCH body: {err}")),
            )
        })
    }

    fn submit(&self, url: &str, payload: &Value) -> Result<Reply, String> {
        let raw = serde_json::to_string(payload).map_err(|err| err.to_string())?;
        let mut req = self
            .agent
            .post(url)
            .header("Content-Type", "application/json");
        if self.deadline.is_some() {
            req = req
                .config()
                .timeout_global(Some(budget(self.deadline, Duration::from_secs(90))))
                .build();
        }
        if let Some(token) = self.cfg.token.as_deref() {
            req = req.header("Authorization", &format!("Bearer {token}"));
        }
        let resp = req.send(raw).map_err(|err| self.redact(err.to_string()))?;
        finish(resp).map_err(|err| self.redact(err))
    }

    fn fetch(&self, url: &str, timeout: Option<Duration>) -> Result<Reply, String> {
        let mut req = self.agent.get(url);
        if let Some(time) = timeout.or(self.deadline.map(|_| Duration::from_secs(90))) {
            req = req
                .config()
                .timeout_global(Some(budget(self.deadline, time)))
                .build();
        }
        if let Some(token) = self.cfg.token.as_deref() {
            req = req.header("Authorization", &format!("Bearer {token}"));
        }
        let resp = req.call().map_err(|err| self.redact(err.to_string()))?;
        finish(resp).map_err(|err| self.redact(err))
    }
}

fn finish(mut resp: Response<ureq::Body>) -> Result<Reply, String> {
    let status = resp.status().as_u16();
    let mut body = String::new();
    if (200..300).contains(&status) {
        resp.body_mut()
            .as_reader()
            .take(CAP + 1)
            .read_to_string(&mut body)
            .map_err(|err| err.to_string())?;
        if body.len() as u64 > CAP {
            return Err(format!("response body exceeded {CAP} bytes"));
        }
        return Ok(Reply { status, body });
    }
    match resp
        .body_mut()
        .as_reader()
        .take(LIMIT)
        .read_to_string(&mut body)
    {
        Ok(_) => Ok(Reply { status, body }),
        Err(err) => Ok(Reply {
            status,
            body: format!("truncated body: {err}"),
        }),
    }
}

pub fn brief(raw: &str) -> String {
    snippet(raw, ERRLIMIT).unwrap_or_else(|| "empty response".to_owned())
}

fn scenario(val: &Value) -> Option<String> {
    for ptr in [
        "/strand/inference/scenario",
        "/inference/scenario",
        "/scenario",
    ] {
        if let Some(text) = nonempty(val.pointer(ptr)) {
            return Some(text);
        }
    }
    None
}

pub fn nonempty(val: Option<&Value>) -> Option<String> {
    let text = val?.as_str()?.trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_owned())
    }
}
