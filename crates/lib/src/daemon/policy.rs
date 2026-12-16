use crate::adaptor::metadata;
use crate::board::Draft;
use crate::error::Outcome;
use crate::model::{Blockage, Change, Observation, Refusal, State, Vendor};
use crate::store::Store;

pub(super) fn quarantine(store: &mut Store, item: &Observation) -> Outcome<()> {
    let Some(slot) = store
        .ledger
        .formations
        .get(&item.formation)
        .and_then(|form| form.seats.get(&item.seat))
    else {
        return Ok(());
    };
    if slot.current != Some(item.binding) {
        return Ok(());
    }
    let vendor = slot
        .history
        .iter()
        .find(|entry| entry.id == item.binding)
        .and_then(|entry| entry.snapshot.selected())
        .map(|snap| snap.vendor);
    let (code, stage) = metadata(&item.detail);
    let label = vendor.map_or("current", name);
    let mut tags = vec![format!("upstream policy refusal on {label}")];
    if let Some(stage) = stage.as_deref() {
        tags.push(format!("stage={stage}"));
    }
    if let Some(code) = code.as_deref() {
        tags.push(format!("code={code}"));
    }
    let summary = tags.join(", ");
    let body = if let Some(oid) = item.obligation {
        let command = format!(
            "hanlin obligation reassign --obligation {oid} --binding {} --vendor <other>",
            item.binding
        );
        let reason = format!(
            "{summary} ({}). Reassign with `{command}` or revise the triggering wording.",
            item.detail
        );
        let pending = store.ledger.obligations.get(&oid).is_some_and(|ob| {
            ob.seat == item.seat && ob.state == State::Pending && ob.author.is_none()
        });
        if !pending {
            return Ok(());
        }
        let seq = store.transition(oid, Some(item.binding), Change::Blocked)?;
        if let Some(ob) = store.ledger.obligations.get_mut(&oid) {
            ob.blocks.insert(seq, reason.clone());
            ob.state = State::Blocked;
            ob.verdict = Some(reason.clone());
            ob.refusal = Some(Refusal {
                classification: Blockage::Policy,
                binding: item.binding,
                observation: item.id,
                vendor,
                code,
                stage,
                detail: item.detail.clone(),
            });
        }
        format!(
            "@coordinator Obligation #{oid} on seat `{}` (binding {}) blocked by {reason}",
            item.seat, item.binding
        )
    } else {
        format!(
            "@coordinator Seat `{}` (binding {}) halted by {summary} ({}). Rebind or reassign to another vendor or revise the triggering wording.",
            item.seat, item.binding, item.detail
        )
    };
    let key = match item.obligation {
        Some(oid) => format!("ob-{oid}-policy-{}", item.id),
        None => format!("seat-{}-policy-{}", item.seat, item.id),
    };
    let _ = store.append(Draft {
        formation: item.formation.clone(),
        author: "hanlin".to_owned(),
        binding: None,
        key: store.deduplicate(&item.formation, key),
        body,
        mentions: vec!["coordinator".to_owned()],
        reply: false,
    })?;
    Ok(())
}

fn name(vendor: Vendor) -> &'static str {
    match vendor {
        Vendor::Agy => "agy",
        Vendor::Codex => "codex",
        Vendor::Claude => "claude",
        Vendor::Grok => "grok",
        Vendor::Santi => "santi",
    }
}
