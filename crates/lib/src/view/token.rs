use super::hash::{digest, digest256};
use super::text::Text;
use crate::error::{Class, Fault, Outcome};
use crate::model::Origin;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Target {
    Root,
    Formation(String),
    Post(String, u64),
    Obligation(String, u64),
}

pub(super) struct Codec<'a> {
    origin: &'a Origin,
}

impl<'a> Codec<'a> {
    pub(super) fn new(origin: &'a Origin) -> Self {
        Self { origin }
    }

    pub(super) fn encodepage(&self, target: &Target) -> String {
        let tag = self.tag();
        match target {
            Target::Root => "root".to_owned(),
            Target::Formation(key) => format!("v1:{tag}:f:{key}"),
            Target::Post(key, seq) => format!("v1:{tag}:p:{key}:{seq}"),
            Target::Obligation(key, oid) => format!("v1:{tag}:o:{key}:{oid}"),
        }
    }

    pub(super) fn decodepage(&self, raw: &str) -> Outcome<Target> {
        if raw == "root" {
            return Ok(Target::Root);
        }
        let parts: Vec<&str> = raw.split(':').collect();
        if parts.len() < 4 || parts[0] != "v1" {
            return Err(Fault::new(Class::Input, "invalid mount page"));
        }
        if parts[1] != self.tag() {
            return Err(Fault::new(Class::Policy, "page does not belong to origin"));
        }
        match parts.as_slice() {
            ["v1", _, "f", key] => Ok(Target::Formation(decodekey(key)?)),
            ["v1", _, "p", key, seq] => {
                Ok(Target::Post(decodekey(key)?, positive(seq, "sequence")?))
            }
            ["v1", _, "o", key, oid] => Ok(Target::Obligation(
                decodekey(key)?,
                positive(oid, "obligation")?,
            )),
            _ => Err(Fault::new(Class::Input, "invalid mount page")),
        }
    }

    pub(super) fn encodecursor(&self, target: &Target, offset: usize) -> String {
        let tag = self.tag();
        match target {
            Target::Root => format!("c1:{tag}:root:{offset}"),
            Target::Formation(key) => format!("c1:{tag}:f:{key}:{offset}"),
            Target::Post(key, seq) => format!("c1:{tag}:p:{key}:{seq}:{offset}"),
            Target::Obligation(key, oid) => format!("c1:{tag}:o:{key}:{oid}:{offset}"),
        }
    }

    pub(super) fn decodecursor(&self, target: &Target, raw: Option<&str>) -> Outcome<usize> {
        let Some(token) = raw else {
            return Ok(0);
        };
        let parts: Vec<&str> = token.split(':').collect();
        if parts.len() < 4 || parts[0] != "c1" {
            return Err(Fault::new(Class::Input, "invalid mount cursor"));
        }
        if parts[1] != self.tag() {
            return Err(Fault::new(
                Class::Policy,
                "cursor does not belong to origin",
            ));
        }
        let (parsed, tail) = match parts.as_slice() {
            ["c1", _, "root", off] => (Target::Root, *off),
            ["c1", _, "f", key, off] => (Target::Formation(decodekey(key)?), *off),
            ["c1", _, "p", key, seq, off] => (
                Target::Post(decodekey(key)?, positive(seq, "sequence")?),
                *off,
            ),
            ["c1", _, "o", key, oid, off] => (
                Target::Obligation(decodekey(key)?, positive(oid, "obligation")?),
                *off,
            ),
            _ => return Err(Fault::new(Class::Input, "invalid mount cursor")),
        };
        if &parsed != target {
            return Err(Fault::new(Class::Input, "cursor does not match page"));
        }
        let offset = positive(tail, "cursor")?;
        usize::try_from(offset).map_err(|_| Fault::new(Class::Input, "invalid mount cursor"))
    }

    fn tag(&self) -> String {
        let r = self.origin.runtime();
        let n = self.origin.namespace();
        let s = self.origin.session();
        let raw = format!("{}:{r}\0{}:{n}\0{}:{s}", r.len(), n.len(), s.len());
        digest(raw.as_bytes())
    }
}

pub(super) fn formkey(id: &str) -> String {
    digest256(id.as_bytes())
}

pub(super) fn stableid(prefix: &str, raw: &str) -> String {
    let clean = Text(raw).inline();
    if !clean.is_empty() && clean == raw && raw.len() <= 64 {
        return format!("{prefix}:{raw}");
    }
    format!("{prefix}#{}", digest(raw.as_bytes()))
}

fn decodekey(raw: &str) -> Outcome<String> {
    let valid = raw.len() == 64 && raw.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !valid {
        return Err(Fault::new(Class::Input, "invalid page identifier"));
    }
    Ok(raw.to_owned())
}

fn positive(raw: &str, label: &str) -> Outcome<u64> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Fault::new(Class::Input, format!("invalid {label}")));
    }
    let parsed = raw
        .parse::<u64>()
        .map_err(|_| Fault::new(Class::Input, format!("invalid {label}")))?;
    if parsed == 0 {
        return Err(Fault::new(Class::Input, format!("invalid {label}")));
    }
    Ok(parsed)
}
