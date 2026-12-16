use super::Event;
use super::prose::{cue, limited, policy, tokens, words};

const PREFIX: &str = "policy refusal";

pub(super) struct Detail<'a>(pub(super) &'a str);

impl<'a> Detail<'a> {
    pub(super) fn prefixed(&self) -> bool {
        let trimmed = self.0.trim_start();
        let head = trimmed
            .get(..PREFIX.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(PREFIX));
        let sep = trimmed
            .as_bytes()
            .get(PREFIX.len())
            .is_some_and(|ch| matches!(ch, b':' | b' '));
        head && sep
    }

    pub(super) fn strip(&self) -> &'a str {
        let trimmed = self.0.trim_start();
        let Some(rest) = self.after() else {
            return trimmed;
        };
        if let Some(tail) = rest.strip_prefix(':') {
            return tail.trim_start();
        }
        if let Some((_, tail)) = rest
            .trim_start()
            .strip_prefix('[')
            .and_then(|s| s.split_once("]:"))
        {
            return tail.trim_start();
        }
        trimmed
    }

    pub(super) fn metadata(&self) -> (Option<String>, Option<String>) {
        let Some(inner) = self
            .after()
            .and_then(|rest| rest.trim_start().strip_prefix('['))
            .and_then(|tail| tail.split_once("]:"))
            .map(|(head, _)| head)
        else {
            return (None, None);
        };
        let mut tag = None;
        let mut stage = None;
        for part in inner.split_whitespace() {
            if let Some(val) = part.strip_prefix("code=").and_then(token) {
                tag = Some(val.to_owned());
            } else if let Some(val) = part.strip_prefix("stage=").and_then(token) {
                stage = Some(val.to_owned());
            }
        }
        (tag, stage)
    }

    pub(super) fn flagged(&self) -> bool {
        let lower = self.0.to_ascii_lowercase();
        if limited(&words(&lower)) {
            return false;
        }
        let list = tokens(&lower);
        policy(&list) || (lower.contains("invalid_prompt") && cue(&list))
    }

    pub(super) fn refusal(&self, stage: Option<&str>, tag: Option<&str>) -> Event {
        let body = self.strip();
        let mut meta = Vec::new();
        if let Some(stage) = stage.and_then(token) {
            meta.push(format!("stage={stage}"));
        }
        if let Some(tag) = tag.and_then(token) {
            meta.push(format!("code={tag}"));
        }
        if meta.is_empty() {
            Event::Policy(format!("{PREFIX}: {body}"))
        } else {
            Event::Policy(format!("{PREFIX} [{}]: {body}", meta.join(" ")))
        }
    }

    fn after(&self) -> Option<&'a str> {
        let trimmed = self.0.trim_start();
        trimmed
            .get(..PREFIX.len())
            .filter(|head| head.eq_ignore_ascii_case(PREFIX))
            .and_then(|_| trimmed.get(PREFIX.len()..))
    }
}

pub(super) fn token(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return None;
    }
    trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'/' | b'.'))
        .then_some(trimmed)
}
