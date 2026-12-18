use crate::error::{Class, Fault, Outcome};
use crate::model::{Caller, Vendor};
use std::env;

mod agy;
mod entry;
mod shape;

pub use agy::{attempt, fallbacks};
pub use entry::resolve;
use shape::{blank, envvar, label, missing, nonblank};

pub fn standalone() -> Outcome<()> {
    if let Some(raw) = env::var_os("HANLIN_DEPTH") {
        let text = raw.to_string_lossy();
        if !text.trim().is_empty() && text != "0" {
            return Err(Fault::new(
                Class::Policy,
                "nested delegation forbidden inside worker seat (max depth 1). Use post --mention coordinator to request assistance",
            ));
        }
    }
    Ok(())
}

#[derive(Debug)]
pub struct Bound {
    pub caller: Option<Caller>,
    pub unavailable: Option<String>,
}

struct Spec<'a>(&'a str);

impl<'a> Spec<'a> {
    fn resolve(self) -> Outcome<Option<Caller>> {
        self.discover(|key| env::var(key).ok())
    }

    fn discover<F>(self, lookup: F) -> Outcome<Option<Caller>>
    where
        F: Fn(&str) -> Option<String>,
    {
        Env { lookup }.pick(self.0)
    }

    fn parse(self) -> Outcome<Caller> {
        let Some((left, right)) = self.0.split_once(':') else {
            return Err(Fault::new(Class::Input, "expected vendor:target"));
        };
        let vendor = match left {
            "agy" => Vendor::Agy,
            "codex" => Vendor::Codex,
            "claude" => Vendor::Claude,
            "grok" => Vendor::Grok,
            "santi" => Vendor::Santi,
            _ => return Err(Fault::new(Class::Input, format!("unknown vendor: {left}"))),
        };
        if right.trim().is_empty() {
            return Err(Fault::new(Class::Input, "caller target must not be empty"));
        }
        Ok(blank(vendor, right.to_owned()))
    }

    fn bind(self) -> Outcome<Bound> {
        self.attach(|key| env::var(key).ok())
    }

    fn attach<F>(self, lookup: F) -> Outcome<Bound>
    where
        F: Fn(&str) -> Option<String>,
    {
        Env { lookup }.bind(self.0)
    }
}

pub fn bind(spec: &str) -> Outcome<Bound> {
    Spec(spec).bind()
}

pub fn attach<F>(spec: &str, lookup: F) -> Outcome<Bound>
where
    F: Fn(&str) -> Option<String>,
{
    Spec(spec).attach(lookup)
}

pub fn discover<F>(spec: &str, lookup: F) -> Outcome<Option<Caller>>
where
    F: Fn(&str) -> Option<String>,
{
    Spec(spec).discover(lookup)
}

pub fn supported(caller: &Caller) -> Outcome<()> {
    if envvar("HANLIN_MOCK_CALLER").is_some()
        || matches!(caller.vendor, Vendor::Agy | Vendor::Codex)
    {
        return Ok(());
    }
    Err(Fault::new(
        Class::Policy,
        format!("caller callback not supported for {}", label(caller.vendor)),
    ))
}

pub fn deliver(caller: &Caller, title: &str, body: &str) -> Outcome<()> {
    if let Some(script) = envvar("HANLIN_MOCK_CALLER") {
        let mut cmd = std::process::Command::new(super::rpc::python());
        cmd.arg("-u")
            .arg(script)
            .env("PYTHONUTF8", "1")
            .arg(label(caller.vendor))
            .arg(&caller.target)
            .arg(title)
            .arg(body);
        return agy::run(cmd, "mock caller");
    }
    match caller.vendor {
        Vendor::Agy => agy::deliver(&caller.target, title, body),
        Vendor::Codex => super::callback::send(caller, title, body),
        other => Err(Fault::new(
            Class::Policy,
            format!("caller callback not supported for {}", label(other)),
        )),
    }
}

struct Env<F> {
    lookup: F,
}

impl<F> Env<F>
where
    F: Fn(&str) -> Option<String>,
{
    fn pick(&self, spec: &str) -> Outcome<Option<Caller>> {
        if spec == "none" {
            return Ok(None);
        }
        if spec != "auto" {
            return Spec(spec).parse().map(Some);
        }
        if let Some(raw) = self.nonblank("HANLIN_CALLER") {
            if raw == "none" {
                return Ok(None);
            }
            return Spec(&raw).parse().map(Some);
        }
        let mocked = self.nonblank("HANLIN_MOCK_CALLER").is_some();
        let clean = self.nonblank("HANLIN_MOCK_AGY").is_none()
            && self.nonblank("HANLIN_MOCK_CODEX").is_none();
        if (mocked || clean)
            && let Some(cid) = self.nonblank("ANTIGRAVITY_CONVERSATION_ID")
        {
            return Ok(Some(blank(Vendor::Agy, cid)));
        }
        Ok(None)
    }

    fn bind(&self, spec: &str) -> Outcome<Bound> {
        if spec == "none"
            || (spec == "auto" && self.nonblank("HANLIN_CALLER").as_deref() == Some("none"))
        {
            return Ok(Bound {
                caller: None,
                unavailable: None,
            });
        }
        let explicit = self.forced(spec);
        if let Some(mut caller) = self.pick(spec)? {
            return self.prepare(&mut caller, explicit);
        }
        if spec != "auto" {
            return Ok(Bound {
                caller: None,
                unavailable: None,
            });
        }
        self.codexauto()
    }

    fn prepare(&self, caller: &mut Caller, explicit: bool) -> Outcome<Bound> {
        if caller.vendor != Vendor::Codex {
            if self.nonblank("HANLIN_MOCK_CALLER").is_some() || caller.vendor == Vendor::Agy {
                return Ok(Bound {
                    caller: Some(caller.clone()),
                    unavailable: None,
                });
            }
            return Err(Fault::new(
                Class::Policy,
                format!("caller callback not supported for {}", label(caller.vendor)),
            ));
        }
        if self.nonblank("HANLIN_MOCK_CALLER").is_some() {
            return Ok(Bound {
                caller: Some(caller.clone()),
                unavailable: None,
            });
        }
        match super::callback::confirm(caller) {
            Ok(()) => Ok(Bound {
                caller: Some(caller.clone()),
                unavailable: None,
            }),
            Err(err) if explicit => Err(err),
            Err(err) => Ok(Bound {
                caller: None,
                unavailable: Some(err.detail),
            }),
        }
    }

    fn codexauto(&self) -> Outcome<Bound> {
        let Some(thread) = self.nonblank("CODEX_THREAD_ID") else {
            return Ok(Bound {
                caller: None,
                unavailable: None,
            });
        };
        if !self.codexopen() {
            return Ok(Bound {
                caller: None,
                unavailable: None,
            });
        }
        let Some(endpoint) = self.endpoint() else {
            return Ok(Bound {
                caller: None,
                unavailable: Some(missing(&thread)),
            });
        };
        let mut caller = blank(Vendor::Codex, format!("{endpoint}|{thread}"));
        self.prepare(&mut caller, false)
    }

    fn codexopen(&self) -> bool {
        let mocked = self.nonblank("HANLIN_MOCK_CALLER").is_some();
        let clean = self.nonblank("HANLIN_MOCK_AGY").is_none()
            && self.nonblank("HANLIN_MOCK_CODEX").is_none();
        mocked || clean || self.nonblank("HANLIN_CODEX_ENDPOINT").is_some()
    }

    fn endpoint(&self) -> Option<String> {
        if let Some(raw) = self.nonblank("HANLIN_CODEX_ENDPOINT") {
            return Some(raw);
        }
        let root = self.nonblank("CODEX_HOME").or_else(|| self.codexhome())?;
        let path = format!("{root}/app-server-control/app-server-control.sock");
        if std::path::Path::new(&path).try_exists().unwrap_or(true) {
            Some(format!("unix://{path}"))
        } else {
            None
        }
    }

    fn codexhome(&self) -> Option<String> {
        let base = self
            .nonblank("HOME")
            .or_else(|| self.nonblank("USERPROFILE"))?;
        Some(format!("{base}/.codex"))
    }

    fn forced(&self, spec: &str) -> bool {
        if spec != "auto" {
            return true;
        }
        match self.nonblank("HANLIN_CALLER").as_deref() {
            None | Some("auto") | Some("none") => false,
            Some(_) => true,
        }
    }

    fn nonblank(&self, name: &str) -> Option<String> {
        nonblank(&self.lookup, name)
    }
}
