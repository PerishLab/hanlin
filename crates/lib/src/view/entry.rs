use super::format::{dutylabel, formatpostmeta, statelabel};
use super::mount::{Response, Row, Scope};
use super::text::{Frame, LINEBYTES, Text, paginate};
use super::token::{Target, formkey};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Formation, Obligation};

impl Scope<'_> {
    pub(super) fn post(&self, id: &str, seq: u64, offset: usize) -> Outcome<Response> {
        let form = self.scoped(id)?;
        let post = self.store.lookup(&form.id, &format!("#{seq}"))?;
        let mut rows = vec![Row {
            id: "post:meta".to_owned(),
            text: formatpostmeta(&post),
            page: None,
        }];
        let chunks = Text(&post.body).chunks(LINEBYTES);
        if chunks.is_empty() || (chunks.len() == 1 && chunks[0].is_empty()) {
            rows.push(Row {
                id: "line:1".to_owned(),
                text: "(空正文)".to_owned(),
                page: None,
            });
        } else {
            for (idx, line) in chunks.into_iter().enumerate() {
                rows.push(Row {
                    id: format!("line:{}", idx + 1),
                    text: line,
                    page: None,
                });
            }
        }
        let target = Target::Post(formkey(&form.id), post.sequence);
        let codec = self.codec();
        paginate(
            Frame {
                summary: self.summary.clone(),
                title: format!("{} {}", Text(&form.id).preview(80), post.reference),
                rows,
                offset,
            },
            |next| codec.encodecursor(&target, next),
        )
    }

    pub(super) fn obligation(&self, id: &str, oid: u64, offset: usize) -> Outcome<Response> {
        let form = self.scoped(id)?;
        let ob = self
            .store
            .ledger()
            .obligations
            .get(&oid)
            .filter(|item| item.formation == form.id)
            .ok_or_else(|| Fault::new(Class::Missing, "page not found in origin"))?;
        let rows = self.obligationrows(form, ob);
        let target = Target::Obligation(formkey(&form.id), ob.id);
        let codec = self.codec();
        paginate(
            Frame {
                summary: self.summary.clone(),
                title: format!("{} 义务 #{}", Text(&form.id).preview(80), ob.id),
                rows,
                offset,
            },
            |next| codec.encodecursor(&target, next),
        )
    }

    fn obligationrows(&self, form: &Formation, ob: &Obligation) -> Vec<Row> {
        let codec = self.codec();
        let mut rows = vec![Row {
            id: "ob:meta".to_owned(),
            text: format!(
                "义务 #{} · 责任席位：{} · 职责：{} · 状态：{}",
                ob.id,
                Text(&ob.seat).inline(),
                dutylabel(ob.duty),
                statelabel(ob.state)
            ),
            page: None,
        }];
        if let Some(target) = ob.against {
            let exists = self
                .store
                .ledger()
                .obligations
                .get(&target)
                .is_some_and(|item| item.formation == form.id);
            rows.push(Row {
                id: "ob:against".to_owned(),
                text: format!("针对义务：#{target}"),
                page: exists
                    .then(|| codec.encodepage(&Target::Obligation(formkey(&form.id), target))),
            });
        }
        if let Some(seq) = ob.post {
            let exists = self.store.lookup(&form.id, &format!("#{seq}")).is_ok();
            rows.push(Row {
                id: "ob:post".to_owned(),
                text: format!("关联帖子：#{seq}"),
                page: exists.then(|| codec.encodepage(&Target::Post(formkey(&form.id), seq))),
            });
        }
        if ob.author.is_some() || ob.worker.is_some() {
            let worker = ob
                .worker
                .as_deref()
                .map(|raw| Text(raw).inline())
                .unwrap_or_default();
            let bind = ob
                .author
                .map(|id| format!("绑定 #{id}"))
                .unwrap_or_default();
            rows.push(Row {
                id: "ob:author".to_owned(),
                text: format!("提交主体：{worker} {bind}").trim().to_owned(),
                page: None,
            });
        }
        pushchunks(&mut rows, "artifact", "产物", ob.artifact.as_deref());
        pushchunks(&mut rows, "verdict", "复核结论", ob.verdict.as_deref());
        pushchunks(&mut rows, "summary", "任务说明", Some(&ob.summary));
        rows
    }
}

fn pushchunks(rows: &mut Vec<Row>, prefix: &str, label: &str, text: Option<&str>) {
    let Some(raw) = text else {
        return;
    };
    for (idx, chunk) in Text(raw).chunks(LINEBYTES).into_iter().enumerate() {
        let line = if idx == 0 {
            format!("{label}：{chunk}")
        } else {
            chunk
        };
        rows.push(Row {
            id: format!("{prefix}:{}", idx + 1),
            text: line,
            page: None,
        });
    }
}
