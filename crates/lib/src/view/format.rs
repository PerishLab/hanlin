use super::text::Text;
use crate::model::{Activity, Delivery, Duty, Lifecycle, Observation, Post, Slot, State, Vendor};

pub(super) fn formatseat(slot: &Slot) -> String {
    let Some(bind) = &slot.active else {
        return format!(
            "[席位] {} ({}) · 未绑定(vacant) · 活动：无",
            Text(&slot.seat).inline(),
            Text(&slot.role).inline()
        );
    };
    let mut parts = vec![format!(
        "[席位] {} ({}) · 绑定 #{} [{}] · 活动：{}",
        Text(&slot.seat).inline(),
        Text(&slot.role).inline(),
        bind.id,
        lifecyclelabel(bind.lifecycle),
        activitylabel(bind.activity)
    )];
    let model = bind
        .snapshot
        .confirmed
        .as_deref()
        .unwrap_or(&bind.snapshot.model);
    parts.push(format!(
        "{}/{}",
        vendorlabel(bind.snapshot.vendor),
        Text(model).inline()
    ));
    if !bind.inflight.is_empty() {
        let ids: Vec<String> = bind.inflight.iter().map(|id| format!("#{id}")).collect();
        parts.push(format!("在途：{}", ids.join(",")));
    }
    parts.join(" · ")
}

pub(super) fn formatobs(obs: &Observation) -> String {
    let obref = obs
        .obligation
        .map(|id| format!(" · 义务：#{id}"))
        .unwrap_or_default();
    let detail = Text(&obs.detail).preview(180);
    format!(
        "[执行观测] 席位 {} (绑定 #{}) · 观测：{}{} · {}",
        Text(&obs.seat).inline(),
        obs.binding,
        deliverylabel(obs.delivery),
        obref,
        detail
    )
}

pub(super) fn formatpostmeta(post: &Post) -> String {
    let mut parts = vec![
        format!("帖子 {}", post.reference),
        format!("作者：{}", Text(&post.author).inline()),
        format!("键：{}", Text(&post.key).preview(64)),
    ];
    if let Some(bid) = post.binding {
        parts.push(format!("绑定：#{bid}"));
    }
    if !post.mentions.is_empty() {
        let list: Vec<String> = post
            .mentions
            .iter()
            .map(|m| format!("@{}", Text(m).inline()))
            .collect();
        parts.push(format!("提及：{}", list.join(",")));
    }
    if post.reply {
        parts.push("要求答复".to_owned());
    }
    parts.join(" · ")
}

pub(super) fn activitylabel(val: Activity) -> &'static str {
    match val {
        Activity::Idle => "idle",
        Activity::Running => "running",
        Activity::Waiting => "waiting",
        Activity::Unknown => "unknown",
    }
}

pub(super) fn lifecyclelabel(val: Lifecycle) -> &'static str {
    match val {
        Lifecycle::Active => "active",
        Lifecycle::Released => "released",
        Lifecycle::Stale => "stale",
        Lifecycle::Revoked => "revoked",
    }
}

pub(super) fn dutylabel(val: Duty) -> &'static str {
    match val {
        Duty::Implement => "implement",
        Duty::Repair => "repair",
        Duty::Verify => "verify",
        Duty::Decide => "decide",
    }
}

pub(super) fn statelabel(val: State) -> &'static str {
    match val {
        State::Pending => "pending",
        State::Submitted => "submitted",
        State::Approved => "approved",
        State::Rejected => "rejected",
        State::Canceled => "canceled",
    }
}

pub(super) fn deliverylabel(val: Delivery) -> &'static str {
    match val {
        Delivery::Queued => "queued",
        Delivery::Accepted => "accepted",
        Delivery::Started => "started",
        Delivery::Completed => "completed",
        Delivery::Unknown => "执行未知(unknown)",
        Delivery::Failed => "执行失败(failed)",
        Delivery::Limited => "触发限流(limited)",
        Delivery::Auth => "鉴权受阻(auth)",
    }
}

pub(super) fn vendorlabel(val: Vendor) -> &'static str {
    match val {
        Vendor::Agy => "agy",
        Vendor::Codex => "codex",
        Vendor::Claude => "claude",
        Vendor::Grok => "grok",
    }
}
