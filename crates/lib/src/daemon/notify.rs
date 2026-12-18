mod escalation;
mod mention;
use super::Runner;
use crate::adaptor::caller::deliver;
use crate::error::Outcome;
use crate::model::{Callback, Caller, Post, Vendor, View};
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
        let persistent = caller.vendor == Vendor::Codex && matches!(event, Notice::Settlement(_));
        if persistent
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
            (vendor, Notice::Mention(post)) => {
                if let Some(request) = store.ledger.requests.get_mut(&post.id) {
                    request.failed = true;
                }
                if vendor == Vendor::Codex {
                    store.quarantine(id, caller, post.sequence, detail)
                } else {
                    store.unreachable(id, caller, detail)
                }
            }
            (_, Notice::Attention(digest)) | (Vendor::Codex, Notice::Settlement(digest)) => {
                store.suspend(id, caller, digest, detail)
            }
            _ => store.unreachable(id, caller, detail),
        })
    }

    fn notice(&self, store: &Store) -> Outcome<Option<(View, Caller, String)>> {
        let Some(caller) = current(store, &self.cfg.formation) else {
            return Ok(None);
        };
        let mut view = store.inspect(&self.cfg.formation)?;
        if !store.notices(&mut view) || (view.blocked.is_empty() && !settled(&view)) {
            return Ok(None);
        }
        let digest = fingerprint(&view);
        if suppressed(&caller, &digest) {
            return Ok(None);
        }
        if self.failures.settlements.contains(&(
            caller.vendor,
            caller.target.clone(),
            digest.clone(),
        )) {
            return Ok(None);
        }
        Ok(Some((view, caller, digest)))
    }

    fn quiescent(&mut self) -> bool {
        let result = Store::mutate(&self.cfg.home, |s| {
            let Some((view, caller, digest)) = self.notice(s)? else {
                return Ok(None);
            };
            if escalation::tracked(&view).next().is_some() {
                s.attention(&view, &caller, Callback::Unknown);
                s.suspend(
                    &view.formation,
                    &caller,
                    &digest,
                    "pending: callback acknowledgement outstanding",
                )?;
            }
            Ok(Some((view, caller, digest)))
        });
        let Ok(Some((view, caller, digest))) = result else {
            return false;
        };
        let (title, body) = summary(&view, &self.cfg.home);
        let event = if escalation::tracked(&view).next().is_some() {
            Notice::Attention(&digest)
        } else {
            Notice::Settlement(&digest)
        };
        match self.callback(&caller, event, &title, &body) {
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
        if let Err(err) = self.update(|s, id| {
            s.attention(&view, &caller, Callback::Delivered);
            s.stamped(id, &caller, &digest)
        }) {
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
        Ok(self.notice(store)?.is_some())
    }
}

enum Notice<'a> {
    Mention(&'a Post),
    Attention(&'a str),
    Settlement(&'a str),
}

fn suppressed(caller: &Caller, digest: &str) -> bool {
    let pending = caller
        .withheld
        .as_ref()
        .is_some_and(|held| caller.vendor == Vendor::Codex || held.event == digest);
    pending || caller.digest.as_deref() == Some(digest)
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

fn fingerprint(view: &View) -> String {
    let mut out = String::new();
    for u in &view.unknowns {
        let _ = write!(out, "u:{}:{:?};", u.id, u.delivery);
    }
    if !view.blocked.is_empty() {
        for block in escalation::tracked(view).filter_map(|e| e.block) {
            let _ = write!(out, "block:{block};");
        }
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
        if let Some(block) = escalation::tracked(view)
            .find(|e| e.obligation == ob.id && e.acknowledged.is_none())
            .and_then(|e| e.block)
        {
            lines.push(escalation::command(home, ob.id, block));
        }
        if let Some(refusal) = &ob.refusal {
            lines.push(format!(
                "- Obligation #{} is blocked by upstream policy refusal on seat `{}` (binding {}, Observation #{}): {reason}. Run `hanlin obligation reassign --obligation {} --binding {} --vendor <other>` or revise the triggering wording.",
                ob.id, ob.seat, refusal.binding, refusal.observation, ob.id, refusal.binding
            ));
        } else {
            lines.push(format!(
                "- Obligation #{} is blocked on seat `{}`: {reason}. Mention `@{}` in a board post to resume it.",
                ob.id, ob.seat, ob.seat
            ));
        }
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
