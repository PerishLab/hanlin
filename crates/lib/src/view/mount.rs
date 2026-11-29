use super::root;
use super::token::{Codec, Target, formkey};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Formation, Origin};
use crate::store::Store;
use serde::de::{Deserializer, Error, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use std::fmt::{Formatter, Result as Fmt};

pub const VERSION: u32 = 1;
pub const MAXROWS: usize = 32;
pub const MAXBYTES: usize = 65_536;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Request {
    pub version: u32,
    pub origin: Origin,
    pub page: String,
    pub cursor: Option<String>,
}

struct Source(Origin);
struct Originreader;
struct Reqreader;

impl<'de> Visitor<'de> for Originreader {
    type Value = Source;

    fn expecting(&self, f: &mut Formatter<'_>) -> Fmt {
        f.write_str("a JSON object for mount origin")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut runtime: Option<String> = None;
        let mut namespace: Option<String> = None;
        let mut session: Option<String> = None;
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "runtime" => put(&mut runtime, map.next_value()?, "runtime")?,
                "namespace" => put(&mut namespace, map.next_value()?, "namespace")?,
                "session" => put(&mut session, map.next_value()?, "session")?,
                _ => drop(map.next_value::<IgnoredAny>()?),
            }
        }
        let runtime = runtime.ok_or_else(|| Error::missing_field("runtime"))?;
        let namespace = namespace.ok_or_else(|| Error::missing_field("namespace"))?;
        let session = session.ok_or_else(|| Error::missing_field("session"))?;
        let origin = Origin::new(&runtime, &namespace, &session).map_err(Error::custom)?;
        Ok(Source(origin))
    }
}

impl<'de> Deserialize<'de> for Source {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_map(Originreader)
    }
}

impl<'de> Visitor<'de> for Reqreader {
    type Value = Request;

    fn expecting(&self, f: &mut Formatter<'_>) -> Fmt {
        f.write_str("a JSON object for mount request")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut version: Option<u32> = None;
        let mut origin: Option<Source> = None;
        let mut page: Option<String> = None;
        let mut cursor: Option<Option<String>> = None;
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "version" => put(&mut version, map.next_value()?, "version")?,
                "origin" => put(&mut origin, map.next_value()?, "origin")?,
                "page" => put(&mut page, map.next_value()?, "page")?,
                "cursor" => put(&mut cursor, map.next_value()?, "cursor")?,
                _ => drop(map.next_value::<IgnoredAny>()?),
            }
        }
        Ok(Request {
            version: version.ok_or_else(|| Error::missing_field("version"))?,
            origin: origin.ok_or_else(|| Error::missing_field("origin"))?.0,
            page: page.ok_or_else(|| Error::missing_field("page"))?,
            cursor: cursor.flatten(),
        })
    }
}

impl<'de> Deserialize<'de> for Request {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_map(Reqreader)
    }
}

fn put<T, E: Error>(slot: &mut Option<T>, val: T, field: &'static str) -> Result<(), E> {
    if slot.is_some() {
        return Err(Error::duplicate_field(field));
    }
    *slot = Some(val);
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub id: String,
    pub text: String,
    pub page: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub version: u32,
    pub summary: String,
    pub title: String,
    pub rows: Vec<Row>,
    pub next: Option<String>,
}

pub(super) struct Scope<'a> {
    pub store: &'a Store,
    pub origin: &'a Origin,
    pub summary: String,
}

impl<'a> Scope<'a> {
    pub(super) fn scoped(&self, key: &str) -> Outcome<&'a Formation> {
        self.store
            .ledger()
            .formations
            .values()
            .find(|form| form.origin.as_ref() == Some(self.origin) && formkey(&form.id) == key)
            .ok_or_else(|| Fault::new(Class::Missing, "page not found in origin"))
    }

    pub(super) fn codec(&self) -> Codec<'a> {
        Codec::new(self.origin)
    }
}

impl Store {
    pub fn mount(&self, req: &Request) -> Outcome<Response> {
        if req.version != VERSION {
            return Err(Fault::new(
                Class::Input,
                format!("unsupported mount version: {}", req.version),
            ));
        }
        req.origin.valid()?;
        let codec = Codec::new(&req.origin);
        let target = codec.decodepage(&req.page)?;
        let offset = codec.decodecursor(&target, req.cursor.as_deref())?;
        let scope = Scope {
            store: self,
            origin: &req.origin,
            summary: root::summary(self, &req.origin)?,
        };
        match target {
            Target::Root => scope.root(offset),
            Target::Formation(ref key) => scope.formation(key, offset),
            Target::Post(ref key, seq) => scope.post(key, seq, offset),
            Target::Obligation(ref key, oid) => scope.obligation(key, oid, offset),
        }
    }
}
