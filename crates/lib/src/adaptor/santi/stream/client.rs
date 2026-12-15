use super::Open;
use crate::adaptor::Event;
use crate::adaptor::santi::http::{Client, Reply, brief};
use crate::adaptor::santi::sse::Stream;
use serde_json::Value;
use std::io::Read;

const LIMIT: u64 = 8 * 1024;

impl Client {
    pub(super) fn scrub(&self, event: Event) -> Event {
        match event {
            Event::Accepted(d) => Event::Accepted(self.redact(d)),
            Event::Started(d) => Event::Started(self.redact(d)),
            Event::Completed(u) => Event::Completed(u),
            event @ Event::Exhausted(..) => event,
            Event::Unknown(d) => Event::Unknown(self.redact(d)),
            Event::Failed(d) => Event::Failed(self.redact(d)),
            Event::Limited(d) => Event::Limited(self.redact(d)),
            Event::Auth(d) => Event::Auth(self.redact(d)),
            Event::Closed => Event::Closed,
        }
    }

    pub(super) fn rejected(&self, reply: &Reply) -> Option<Event> {
        let body = self.redact(reply.body.chars().take(LIMIT as usize).collect());
        match reply.status {
            200..=299 => None,
            401 | 403 => Some(Event::Auth(format!(
                "santi send HTTP {}: {}",
                reply.status,
                brief(&body)
            ))),
            429 => Some(Event::Limited(format!(
                "santi send HTTP 429: {}",
                brief(&body)
            ))),
            code => Some(Event::Failed(format!(
                "santi send HTTP {code}: {}",
                brief(&body)
            ))),
        }
    }

    pub(super) fn listen(&self, strand: &str) -> Open {
        let Ok(mut resp) = self.events(strand) else {
            return Open::Ready(None);
        };
        let status = resp.status().as_u16();
        match status {
            200..=299 => Open::Ready(Some(Stream::new(resp.into_body().into_reader()))),
            401 | 403 => {
                let body = self.redact(Self::read(resp.body_mut()));
                Open::Halt(Event::Auth(format!(
                    "santi events HTTP {status}: {}",
                    brief(&body)
                )))
            }
            429 => {
                let body = self.redact(Self::read(resp.body_mut()));
                Open::Halt(Event::Limited(format!(
                    "santi events HTTP 429: {}",
                    brief(&body)
                )))
            }
            _ => Open::Ready(None),
        }
    }

    fn read(body: &mut ureq::Body) -> String {
        let mut text = String::new();
        let _ = body.as_reader().take(LIMIT).read_to_string(&mut text);
        text
    }

    pub(super) fn snapshot(&self, strand: &str) -> Option<Value> {
        let reply = self.runtime(strand).ok()?;
        if !(200..300).contains(&reply.status) {
            return None;
        }
        serde_json::from_str(&reply.body).ok()
    }
}
