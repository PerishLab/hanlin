use super::mount::{Response, Row, Scope};
use super::text::{Frame, Text, paginate};
use super::token::{Target, key, stableid};
use crate::engine::paired;
use crate::error::Outcome;
use crate::model::{
    Activity, Delivery, Duty, Formation, OBSERVER, Obligation, Origin, State, Status, View,
};
use crate::store::Store;

pub(super) struct Metrics {
    pub unknowns: usize,
    pub abnormals: usize,
    pub awaiting: usize,
    pub verify: usize,
    pub pending: usize,
    pub running: usize,
    pub closable: bool,
    pub closed: bool,
    pub reviews: usize,
}

struct Entry {
    id: String,
    priority: u8,
    text: String,
}

impl Scope<'_> {
    pub(super) fn root(&self, offset: usize) -> Outcome<Response> {
        let forms = self.store.formations(Some(self.origin));
        let mut entries = Vec::with_capacity(forms.len());
        for form in &forms {
            let view = self.store.inspect(&form.id)?;
            let stat = measure(form, &view);
            entries.push(Entry {
                id: form.id.clone(),
                priority: rank(&stat),
                text: row(form, &view, &stat),
            });
        }
        entries.sort_by(|left, right| {
            left.priority
                .cmp(&right.priority)
                .then_with(|| left.id.cmp(&right.id))
        });
        let codec = self.codec();
        let rows = entries
            .into_iter()
            .map(|item| Row {
                id: stableid("formation", &item.id),
                text: item.text,
                page: Some(codec.page(&Target::Formation(key(&item.id)))),
            })
            .collect();
        paginate(
            Frame {
                summary: self.summary.clone(),
                title: "Hanlin".to_owned(),
                rows,
                offset,
            },
            |next| codec.cursor(&Target::Root, next),
        )
    }
}

pub(super) fn summary(store: &Store, origin: &Origin) -> Outcome<String> {
    let forms = store.formations(Some(origin));
    if forms.is_empty() {
        return Ok("0 个编组".to_owned());
    }
    let total = forms.len();
    let mut unknowns = 0usize;
    let mut abnormals = 0usize;
    let mut awaiting = 0usize;
    let mut verify = 0usize;
    let mut pending = 0usize;
    let mut running = 0usize;
    let mut closable = 0usize;
    let mut closed = 0usize;
    for form in &forms {
        let view = store.inspect(&form.id)?;
        let stat = measure(form, &view);
        unknowns += stat.unknowns;
        abnormals += stat.abnormals;
        awaiting += stat.awaiting;
        verify += stat.verify;
        pending += stat.pending;
        running += stat.running;
        if stat.closed {
            closed += 1;
        } else if stat.closable && stat.reviews > 0 {
            closable += 1;
        }
    }
    let headline = if unknowns > 0 {
        format!("{unknowns} 项执行未知")
    } else if abnormals > 0 {
        format!("{abnormals} 项执行异常")
    } else if awaiting > 0 {
        format!("{awaiting} 项待协调者裁决")
    } else if verify > 0 {
        format!("{verify} 项待复核")
    } else if pending > 0 {
        format!("{pending} 项未清义务")
    } else if running > 0 {
        format!("{running} 席运行中")
    } else if closable > 0 {
        format!("{closable} 个可关闭")
    } else if closed == total {
        "全部已关闭".to_owned()
    } else {
        "空闲".to_owned()
    };
    Ok(format!("{total} 个编组 · {headline}"))
}

fn measure(form: &Formation, view: &View) -> Metrics {
    let closed = form.status == Status::Closed;
    let obsunknown = view
        .unknowns
        .iter()
        .filter(|obs| obs.delivery == Delivery::Unknown)
        .count();
    let unknown = view
        .seats
        .iter()
        .filter(|slot| slot.seat != OBSERVER)
        .filter(|slot| {
            slot.active
                .as_ref()
                .is_some_and(|bind| bind.activity == Activity::Unknown)
                && !view.unknowns.iter().any(|obs| obs.seat == slot.seat)
        })
        .count();
    let unknowns = if closed { 0 } else { obsunknown + unknown };
    let abnormals = if closed {
        0
    } else {
        view.unknowns
            .iter()
            .filter(|obs| obs.delivery != Delivery::Unknown)
            .count()
    };
    let awaiting = if closed {
        0
    } else {
        view.awaiting.len() + view.blocked.len()
    };
    let verify = if closed { 0 } else { reviews(form, view) };
    let pending = if closed {
        0
    } else {
        view.waiting
            .iter()
            .filter(|ob| ob.duty != Duty::Verify)
            .count()
    };
    let running = if closed {
        0
    } else {
        view.seats
            .iter()
            .filter(|slot| slot.seat != OBSERVER)
            .filter(|slot| {
                slot.active
                    .as_ref()
                    .is_some_and(|bind| bind.activity == Activity::Running)
            })
            .count()
    };
    Metrics {
        unknowns,
        abnormals,
        awaiting,
        verify,
        pending,
        running,
        closable: view.closable,
        closed,
        reviews: view.reviews.len(),
    }
}

fn reviews(form: &Formation, view: &View) -> usize {
    let pending = view
        .waiting
        .iter()
        .filter(|ob| ob.duty == Duty::Verify)
        .count();
    let unpromoted = view
        .reviews
        .iter()
        .filter(|ob| unlinked(ob, view) && paired(form, &ob.seat).is_some())
        .count();
    pending + unpromoted
}

fn unlinked(ob: &Obligation, view: &View) -> bool {
    if ob.state != State::Submitted || !matches!(ob.duty, Duty::Implement | Duty::Repair) {
        return false;
    }
    let targeted = view
        .waiting
        .iter()
        .chain(&view.blocked)
        .chain(&view.reviews)
        .any(|item| item.against == Some(ob.id));
    !targeted
}

fn rank(stat: &Metrics) -> u8 {
    if stat.closed {
        return 7;
    }
    if stat.unknowns > 0 || stat.abnormals > 0 {
        return 0;
    }
    if stat.awaiting > 0 {
        return 1;
    }
    if stat.verify > 0 {
        return 2;
    }
    if stat.pending > 0 || stat.running > 0 {
        return 3;
    }
    if stat.closable && stat.reviews > 0 {
        return 4;
    }
    5
}

fn row(form: &Formation, view: &View, stat: &Metrics) -> String {
    let state = if stat.closed { "已关闭" } else { "开放" };
    let mut parts = vec![format!("{} [{state}]", Text(&form.id).preview(64))];
    if stat.unknowns > 0 {
        parts.push(format!("执行未知:{}", stat.unknowns));
    }
    if stat.abnormals > 0 {
        parts.push(format!("执行异常:{}", stat.abnormals));
    }
    if stat.awaiting > 0 {
        parts.push(format!("待协调者裁决:{}", stat.awaiting));
    }
    if stat.verify > 0 {
        parts.push(format!("待复核:{}", stat.verify));
    }
    if stat.pending > 0 {
        parts.push(format!("未清义务:{}", stat.pending));
    }
    if stat.running > 0 {
        parts.push(format!("运行席位:{}", stat.running));
    }
    if !stat.closed && stat.closable && stat.reviews > 0 {
        parts.push("可关闭".to_owned());
    }
    let goal = Text(&form.goal).preview(96);
    if !goal.is_empty() {
        parts.push(goal);
    }
    if view.sequence > 0 {
        parts.push(format!("{}帖", view.sequence));
    }
    parts.join(" · ")
}
