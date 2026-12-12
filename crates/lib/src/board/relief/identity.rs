use super::scan::fault;
use crate::error::{Class, Outcome};
use crate::model::{Ledger, Obligation};

impl Ledger {
    pub(super) fn asked(&self, ob: &Obligation) -> Outcome<String> {
        let (seq, author, body) =
            parts(&ob.summary).ok_or_else(|| fault(Class::Input, "reminder evidence missing"))?;
        let post = self
            .posts
            .iter()
            .find(|post| post.formation == ob.formation && post.sequence == seq && post.reply)
            .ok_or_else(|| fault(Class::Input, "reminder evidence missing"))?;
        let mentioned = post.mentions.iter().any(|seat| seat == &ob.seat);
        if post.author != author || post.body != body || !mentioned {
            return Err(fault(Class::Input, "reminder evidence missing"));
        }
        self.placed(&ob.formation, body)
    }

    pub(super) fn fitted(&self, left: &Obligation, right: &Obligation) -> Outcome<bool> {
        let source = self.stable(&left.formation, &left.summary)?;
        let other = self.stable(&right.formation, &right.summary)?;
        Ok(source == other && alike(&left.summary, &right.summary))
    }

    fn placed(&self, formation: &str, body: &str) -> Outcome<String> {
        let mut rest = body;
        let mut out = String::new();
        while let Some((head, tail)) = rest.split_once("[[material:") {
            out.push_str(head);
            let (reference, after) = tail
                .split_once("]]")
                .ok_or_else(|| fault(Class::Input, "reminder evidence missing"))?;
            let token = format!("[[material:{reference}]]");
            let found = self
                .stable(formation, &token)
                .map_err(|_| fault(Class::Input, "reminder evidence missing"))?;
            let [item] = found[..] else {
                return Err(fault(Class::Input, "reminder evidence missing"));
            };
            out.push_str(item);
            rest = after;
        }
        out.push_str(rest);
        Ok(out)
    }
}

pub(super) fn alike(left: &str, right: &str) -> bool {
    let left = left.trim();
    let right = right.trim();
    if left.is_empty() {
        return false;
    }
    if left == right {
        return true;
    }
    match (inner(left), inner(right)) {
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

fn parts(summary: &str) -> Option<(u64, &str, &str)> {
    let rest = summary.strip_prefix("Reply to post #")?;
    let (seq, rest) = rest.split_once(' ')?;
    if seq.is_empty() || !seq.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let seq = seq.parse().ok()?;
    let rest = rest.strip_prefix("from ")?;
    let (author, body) = rest.split_once(": ")?;
    if author.is_empty() || body.trim().is_empty() {
        return None;
    }
    Some((seq, author, body))
}

fn inner(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("Independently verify obligation #")?;
    let (id, scope) = rest.split_once(" (")?;
    let scope = scope.strip_suffix(')')?;
    if id.is_empty() || scope.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(scope)
}
