use super::Runner;
use crate::adaptor::caller::deliver;
use crate::error::Outcome;
use crate::model::{Caller, OBSERVER, Post, Vendor, View};
use crate::store::Store;
use crate::view::settled;
use std::fmt::Write;
use std::path::Path;

impl Runner {
    pub(super) fn notify(&mut self) -> bool {
        let m = self.mentions();
        let q = self.quiescent();
        m || q
    }

    fn callback(
        &mut self,
        caller: &Caller,
        event: Notice<'_>,
        title: &str,
        body: &str,
    ) -> Outcome<bool> {
        if caller.vendor == Vendor::Codex
            && !self.record(
                caller,
                &event,
                "pending: callback acknowledgement outstanding",
            )?
        {
            return Ok(false);
        }
        if self.closed()? {
            return Ok(false);
        }
        if let Err(error) = deliver(caller, title, body) {
            return if self.record(caller, &event, &error.to_string())? {
                Err(error)
            } else {
                Ok(false)
            };
        }
        Ok(true)
    }

    fn record(&mut self, caller: &Caller, event: &Notice<'_>, detail: &str) -> Outcome<bool> {
        self.update(|store, id| match (caller.vendor, event) {
            (Vendor::Codex, Notice::Mention(sequence)) => {
                store.quarantine(id, caller, *sequence, detail)
            }
            (Vendor::Codex, Notice::Settlement(digest)) => {
                store.suspend(id, caller, digest, detail)
            }
            _ => store.unreachable(id, caller, detail),
        })
    }

    fn mentions(&mut self) -> bool {
        let mut sent = false;
        loop {
            let Ok((caller, post, progress)) = Store::query(&self.cfg.home, |s| {
                let caller = current(s, &self.cfg.formation);
                let post = caller.as_ref().and_then(|c| self.mention(s, c));
                let progress = if post.as_ref().is_some_and(|post| post.author == OBSERVER) {
                    let form = s.opened(&self.cfg.formation)?;
                    let rows = s
                        .ledger
                        .progress(form, crate::model::epoch(std::time::SystemTime::now()));
                    Some(serde_json::json!(rows))
                } else {
                    None
                };
                Ok((caller, post, progress))
            }) else {
                return sent;
            };
            let (Some(caller), Some(post)) = (caller, post) else {
                return sent;
            };
            let title = format!("Hanlin · {}", self.cfg.formation);
            let mut body = format!(
                "Formation `{}` post {} from `{}`: {}",
                self.cfg.formation, post.reference, post.author, post.body
            );
            if let Some(progress) = progress {
                let _ = write!(
                    body,
                    "\n\nCurrent obligation progress from the ledger (in addition to the observer's report)\n{progress}"
                );
            }
            match self.callback(&caller, Notice::Mention(post.sequence), &title, &body) {
                Ok(true) => sent = true,
                Ok(false) => return sent,
                Err(err) => {
                    eprintln!("caller notify post #{}: {err}", post.sequence);
                    self.failures
                        .mentions
                        .insert((caller.vendor, caller.target, post.sequence));
                    return sent;
                }
            }
            if let Err(err) = self.update(|s, id| s.advance(id, &caller, post.sequence)) {
                eprintln!("caller advance cursor: {err}");
                return sent;
            }
        }
    }

    fn quiescent(&mut self) -> bool {
        let Ok((view, caller)) = Store::query(&self.cfg.home, |s| {
            Ok((
                s.inspect(&self.cfg.formation)?,
                current(s, &self.cfg.formation),
            ))
        }) else {
            return false;
        };
        let Some(caller) = caller else {
            return false;
        };
        if view.blocked.is_empty() && !settled(&view) {
            return false;
        }
        let digest = fingerprint(&view);
        if caller.digest.as_deref() == Some(digest.as_str()) || caller.withheld.is_some() {
            return false;
        }
        if self.failures.settlements.contains(&(
            caller.vendor,
            caller.target.clone(),
            digest.clone(),
        )) {
            return false;
        }
        let (title, body) = summary(&view, &self.cfg.home);
        match self.callback(&caller, Notice::Settlement(&digest), &title, &body) {
            Ok(true) => {}
            Ok(false) => return false,
            Err(err) => {
                eprintln!("caller notify settlement: {err}");
                self.failures
                    .settlements
                    .insert((caller.vendor, caller.target, digest));
                return false;
            }
        }
        if let Err(err) = self.update(|s, id| s.stamped(id, &caller, &digest)) {
            eprintln!("caller stamp digest: {err}");
        }
        true
    }

    pub(super) fn unnotified(&self, store: &Store) -> Outcome<bool> {
        let Some(caller) = current(store, &self.cfg.formation) else {
            return Ok(false);
        };
        if self.mention(store, &caller).is_some() {
            return Ok(true);
        }
        let view = store.inspect(&self.cfg.formation)?;
        if view.blocked.is_empty() && !settled(&view) {
            return Ok(false);
        }
        let digest = fingerprint(&view);
        if caller.digest.as_deref() == Some(digest.as_str()) || caller.withheld.is_some() {
            return Ok(false);
        }
        Ok(!self
            .failures
            .settlements
            .contains(&(caller.vendor, caller.target, digest)))
    }

    fn mention(&self, store: &Store, caller: &Caller) -> Option<Post> {
        if caller.held.is_some() {
            return None;
        }
        let floor = caller.cursor;
        let post = store
            .ledger
            .posts
            .iter()
            .find(|p| relevant(p, &self.cfg.formation, floor))?;
        if self
            .failures
            .mentions
            .contains(&(caller.vendor, caller.target.clone(), post.sequence))
        {
            return None;
        }
        Some(post.clone())
    }
}

enum Notice<'a> {
    Mention(u64),
    Settlement(&'a str),
}

fn current(store: &Store, formation: &str) -> Option<Caller> {
    if store.closed(formation) {
        return None;
    }
    store
        .ledger
        .formations
        .get(formation)
        .and_then(|f| f.caller.clone())
}

fn relevant(post: &Post, formation: &str, cursor: u64) -> bool {
    if post.formation != formation || post.sequence <= cursor || post.author == "coordinator" {
        return false;
    }
    post.mentions.iter().any(|m| m == "coordinator")
}

fn fingerprint(view: &View) -> String {
    let mut out = String::new();
    for u in &view.unknowns {
        let _ = write!(out, "u:{}:{:?};", u.id, u.delivery);
    }
    if !view.blocked.is_empty() {
        for ob in &view.blocked {
            let _ = write!(
                out,
                "b:{}:{:?}:{:?}:{:?}:{:?};",
                ob.id, ob.state, ob.resume, ob.post, ob.verdict
            );
        }
        return out;
    }
    for w in &view.waiting {
        let _ = write!(out, "w:{}:{:?};", w.id, w.state);
    }
    for r in &view.reviews {
        let verdict = r.verdict.as_deref().unwrap_or("");
        let _ = write!(out, "r:{}:{:?}:{verdict};", r.id, r.state);
    }
    out
}

fn summary(view: &View, home: &Path) -> (String, String) {
    let tag = if view.unknowns.is_empty() && view.blocked.is_empty() {
        "settled"
    } else {
        "attention"
    };
    let title = format!("Hanlin · {} · {tag}", view.formation);
    let mut lines = vec![format!(
        "Formation `{}` ({tag}): {}",
        view.formation, view.goal
    )];
    for u in &view.unknowns {
        let ob = u
            .obligation
            .map(|id| format!(" obligation #{id}"))
            .unwrap_or_default();
        let time = u.at.map_or("unknown".to_owned(), |at| at.to_string());
        lines.push(format!(
            "- Unresolved {:?} on seat `{}` (binding {}{ob}, Observation #{} at {time} epoch ms): {}",
            u.delivery, u.seat, u.binding, u.id, u.detail
        ));
    }
    for r in &view.reviews {
        let verdict = r.verdict.as_deref().unwrap_or("");
        lines.push(format!(
            "- Obligation #{} ({} / {:?}): {:?} {verdict}",
            r.id, r.seat, r.duty, r.state
        ));
    }
    for ob in &view.blocked {
        let reason = ob.verdict.as_deref().unwrap_or("");
        lines.push(format!(
            "- Obligation #{} is blocked on seat `{}`: {reason}. Mention `@{}` in a board post to resume it.",
            ob.id, ob.seat, ob.seat
        ));
    }
    if !view.awaiting.is_empty() {
        let ids: Vec<String> = view.awaiting.iter().map(|id| format!("#{id}")).collect();
        lines.push(format!(
            "Action required: run `hanlin obligation judge` on submitted obligation(s) {} before `hanlin formation close`.",
            ids.join(", ")
        ));
    }
    lines.push(format!(
        "Inspect: hanlin --home {} status --formation {} --json (or hanlin status --formation {} --json)",
        home.display(),
        view.formation,
        view.formation
    ));
    (title, lines.join("\n"))
}
