use crate::error::{Class, Fault, Outcome};
use crate::model::{Inbox, Obligation, Post, State};
use crate::store::Store;

pub fn sequence(raw: &str) -> Outcome<u64> {
    let trimmed = raw.trim();
    let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Fault::new(
            Class::Input,
            format!("invalid post reference: {raw}"),
        ));
    }
    let parsed = digits
        .parse::<u64>()
        .map_err(|_| Fault::new(Class::Input, format!("invalid post reference: {raw}")))?;
    if parsed == 0 {
        return Err(Fault::new(
            Class::Input,
            format!("post sequence must be positive: {raw}"),
        ));
    }
    Ok(parsed)
}

impl Store {
    pub fn lookup(&self, formation: &str, reference: &str) -> Outcome<Post> {
        let seq = sequence(reference)?;
        if !self.ledger.formations.contains_key(formation) {
            return Err(Fault::new(
                Class::Missing,
                format!("unknown formation: {formation}"),
            ));
        }
        self.ledger
            .posts
            .iter()
            .find(|p| p.formation == formation && p.sequence == seq)
            .cloned()
            .ok_or_else(|| {
                Fault::new(
                    Class::Missing,
                    format!("unknown post #{seq} in formation {formation}"),
                )
            })
    }

    pub fn inbox(&mut self, formation: &str, reader: &str, ack: bool) -> Outcome<Inbox> {
        let form = self
            .ledger
            .formations
            .get(formation)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown formation"))?;
        let sequence = form.sequence;
        let tag = format!("{formation}:{reader}");
        let cursor = self.ledger.cursors.get(&tag).copied().unwrap_or(0);
        let posts = self
            .ledger
            .posts
            .iter()
            .filter(|p| p.formation == formation && p.sequence > cursor)
            .cloned()
            .collect();
        let obligations = self
            .ledger
            .obligations
            .values()
            .filter(|ob| due(ob, formation, reader))
            .cloned()
            .collect();
        let updated = if ack {
            self.ledger.cursors.insert(tag, sequence);
            sequence
        } else {
            cursor
        };
        Ok(Inbox {
            revision: self.ledger.revision,
            formation: formation.to_owned(),
            reader: reader.to_owned(),
            cursor: updated,
            sequence,
            posts,
            obligations,
        })
    }
}

fn due(ob: &Obligation, formation: &str, reader: &str) -> bool {
    ob.formation == formation
        && ob.seat == reader
        && matches!(ob.state, State::Pending | State::Blocked)
}
