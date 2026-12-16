mod progress;

use super::format::{duty, lifecycle, observation, seat, state};
use super::mount::{Response, Row, Scope};
use super::text::{Frame, Text, paginate};
use super::token::{Target, key, stableid};
use crate::error::Outcome;
use crate::model::{Activity, Formation, Post, Status, View};

struct Builder {
    rows: Vec<Row>,
}

impl Builder {
    fn new() -> Self {
        Self { rows: Vec::new() }
    }

    fn meta(&mut self, form: &Formation, view: &View) {
        let status = match form.status {
            Status::Open => "开放(open)",
            Status::Closed => "已关闭(closed)",
        };
        let closable = if view.closable { "是" } else { "否" };
        let distinct = if form.distinct {
            " · 严格异源"
        } else {
            ""
        };
        self.rows.push(Row {
            id: "meta:status".to_owned(),
            text: format!(
                "状态：{status} · 可关闭：{closable} · 帖子数：{}{distinct}",
                view.sequence
            ),
            page: None,
        });
        self.rows.push(Row {
            id: "meta:goal".to_owned(),
            text: format!("目标：{}", Text(&form.goal).preview(256)),
            page: None,
        });
    }

    fn unknowns(&mut self, view: &View) {
        let mut found = false;
        for obs in &view.unknowns {
            found = true;
            self.rows.push(Row {
                id: format!("unknown:{}", obs.id),
                text: observation(obs),
                page: None,
            });
        }
        for slot in &view.seats {
            if let Some(bind) = &slot.active
                && bind.activity == Activity::Unknown
                && !view.unknowns.iter().any(|obs| obs.seat == slot.seat)
            {
                found = true;
                self.rows.push(Row {
                    id: stableid("stale", &slot.seat),
                    text: format!(
                        "[执行未知] 席位 {} (绑定 #{}) · 生命周期：{} · 活动：unknown",
                        Text(&slot.seat).inline(),
                        bind.id,
                        lifecycle(bind.lifecycle)
                    ),
                    page: None,
                });
            }
        }
        if !found {
            self.rows.push(Row {
                id: "section:unknowns".to_owned(),
                text: "执行未知/异常：无".to_owned(),
                page: None,
            });
        }
    }

    fn seats(&mut self, view: &View) {
        if view.seats.is_empty() {
            self.rows.push(Row {
                id: "section:seats".to_owned(),
                text: "席位活动：无席位".to_owned(),
                page: None,
            });
            return;
        }
        for slot in &view.seats {
            self.rows.push(Row {
                id: stableid("seat", &slot.seat),
                text: seat(slot),
                page: None,
            });
        }
    }

    fn waiting(&mut self, scope: &Scope<'_>, view: &View) {
        if view.waiting.is_empty() && view.blocked.is_empty() {
            self.rows.push(Row {
                id: "section:waiting".to_owned(),
                text: "未清义务：无".to_owned(),
                page: None,
            });
            return;
        }
        let codec = scope.codec();
        for ob in view.waiting.iter().chain(&view.blocked) {
            let mut parts = vec![format!(
                "[未清义务] #{} · 责任席位：{} · 职责：{} · 状态：{}",
                ob.id,
                Text(&ob.seat).inline(),
                duty(ob.duty),
                state(ob.state)
            )];
            if let Some(target) = ob.against {
                parts.push(format!("针对：#{target}"));
            }
            if let Some(seq) = ob.post {
                parts.push(format!("关联帖：#{seq}"));
            }
            let desc = Text(&ob.summary).preview(160);
            if !desc.is_empty() {
                parts.push(desc);
            }
            if let Some(refusal) = &ob.refusal {
                let mut note = String::from("策略拒绝(policy_refusal)");
                if let Some(stage) = &refusal.stage {
                    note.push_str(&format!(" stage={}", Text(stage).inline()));
                }
                if let Some(code) = &refusal.code {
                    note.push_str(&format!(" code={}", Text(code).inline()));
                }
                parts.push(note);
            }
            if let Some(reason) = &ob.verdict {
                parts.push(format!("挂起原因：{}", Text(reason).preview(160)));
            }
            self.rows.push(Row {
                id: format!("obligation:{}", ob.id),
                text: parts.join(" · "),
                page: Some(codec.page(&Target::Obligation(key(&ob.formation), ob.id))),
            });
        }
    }

    fn reviews(&mut self, scope: &Scope<'_>, view: &View) {
        if view.reviews.is_empty() {
            self.rows.push(Row {
                id: "section:reviews".to_owned(),
                text: "复核记录：无".to_owned(),
                page: None,
            });
            return;
        }
        let codec = scope.codec();
        for ob in &view.reviews {
            let suffix = if view.awaiting.contains(&ob.id) {
                " (待协调者裁决)"
            } else {
                ""
            };
            let mut parts = vec![format!(
                "[复核记录] #{} · 席位：{} · 职责：{} · 验收：{}{suffix}",
                ob.id,
                Text(&ob.seat).inline(),
                duty(ob.duty),
                state(ob.state)
            )];
            if let Some(art) = ob.artifact.as_deref() {
                let clean = Text(art).preview(96);
                if !clean.is_empty() {
                    parts.push(format!("产物：{clean}"));
                }
            }
            if let Some(verdict) = ob.verdict.as_deref() {
                let clean = Text(verdict).preview(96);
                if !clean.is_empty() {
                    parts.push(format!("结论：{clean}"));
                }
            }
            self.rows.push(Row {
                id: format!("review:{}", ob.id),
                text: parts.join(" · "),
                page: Some(codec.page(&Target::Obligation(key(&ob.formation), ob.id))),
            });
        }
    }

    fn posts(&mut self, scope: &Scope<'_>, formation: &str) {
        let mut posts: Vec<&Post> = scope
            .store
            .ledger()
            .posts
            .iter()
            .filter(|post| post.formation == formation)
            .collect();
        posts.sort_by_key(|post| post.sequence);
        if posts.is_empty() {
            self.rows.push(Row {
                id: "section:posts".to_owned(),
                text: "原始帖子：无".to_owned(),
                page: None,
            });
            return;
        }
        let codec = scope.codec();
        for post in posts {
            let mut head = format!(
                "[帖子] {} · 作者：{}",
                post.reference,
                Text(&post.author).inline()
            );
            if !post.mentions.is_empty() {
                let names: Vec<String> = post
                    .mentions
                    .iter()
                    .map(|m| format!("@{}", Text(m).inline()))
                    .collect();
                head.push_str(&format!(" · 提及：{}", names.join(",")));
            }
            if post.reply {
                head.push_str(" · 要求答复");
            }
            let body = Text(&post.body).preview(140);
            if !body.is_empty() {
                head.push_str(&format!(" · {body}"));
            }
            self.rows.push(Row {
                id: format!("post:{}", post.sequence),
                text: head,
                page: Some(codec.page(&Target::Post(key(&post.formation), post.sequence))),
            });
        }
    }
}

impl Scope<'_> {
    pub(super) fn formation(&self, token: &str, offset: usize) -> Outcome<Response> {
        let form = self.scoped(token)?;
        let view = self.store.inspect(&form.id)?;
        let mut build = Builder::new();
        build.meta(form, &view);
        build.unknowns(&view);
        build.seats(&view);
        build.waiting(self, &view);
        build.reviews(self, &view);
        build.posts(self, &form.id);
        let target = Target::Formation(key(&form.id));
        let codec = self.codec();
        paginate(
            Frame {
                summary: self.summary.clone(),
                title: format!("编组 {}", Text(&form.id).preview(96)),
                rows: build.rows,
                offset,
            },
            |next| codec.cursor(&target, next),
        )
    }
}
