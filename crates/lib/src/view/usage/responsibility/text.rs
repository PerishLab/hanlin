use super::{Endpoint, Entry, Event, Interval, Responsibility, Signal};
use crate::model::Change;
use crate::view::format;

impl Responsibility {
    pub(in crate::view::usage) fn render(&self, lines: &mut Vec<String>) {
        let c = &self.counts;
        lines.push(format!(
            "responsibility since={} until={} enrolled={} first_binding={} replacement={} unsettled={} failed={} unknown={}",
            number(self.since), number(self.until), self.enrolled, c.original, c.replacement,
            c.unsettled, c.failed, c.unknown
        ));
        for chain in &self.chains {
            let delivery = chain
                .delivery
                .as_ref()
                .map(|d| format!("#{} binding #{}", d.obligation, d.binding));
            lines.push(format!(
                "  original=#{} outcome={:?} first_binding={} delivery={} observed_binding_transfers_at_least={}",
                chain.original, chain.outcome, number(chain.binding),
                delivery.as_deref().unwrap_or("unknown"), chain.transfers
            ));
            let span = &chain.span;
            lines.push(format!(
                "    enrolled_at={} first_observed_dispatch={} first_observed_start={} last_required_verdict_at={} verdict_at_least={} bound_obligation={} enrollment_to_verdict_at_least_ms={}",
                number(span.enrollment), event(span.dispatch.as_ref()),
                event(span.start.as_ref()), number(span.verdict),
                number(span.bound), number(span.source),
                number(span.elapsed)
            ));
            lines.push(interval(&span.delivery, "  "));
            lines.push(format!(
                "    first_result={} final_result={} open_obligations={:?}",
                state(chain.initial),
                state(chain.last),
                chain.pending
            ));
            lines.push(format!(
                "    assisting_obligations={:?} assisting_posts={:?} routine_reviews={:?} root_resume_posts={:?} root_reassignment=unknown root_correction={} root_takeover=unknown",
                chain.assistants, chain.assistance, chain.reviews, chain.actions.resumes,
                chain.actions.correction.map_or("unknown".to_owned(), |flag| flag.to_string())
            ));
            for step in &chain.continuations {
                lines.push(format!(
                    "    continuation=#{} predecessor=#{} correction={}",
                    step.obligation, step.predecessor, step.correction
                ));
            }
            for ob in &chain.obligations {
                obligation(lines, ob, "    ");
            }
        }
        if !self.other.is_empty() {
            lines.push("  other_obligations".to_owned());
            for ob in &self.other {
                obligation(lines, ob, "    ");
            }
        }
        if !self.undated.is_empty() {
            lines.push(format!("  unknown_enrollment={:?}", self.undated));
        }
        if !self.signals.is_empty() {
            lines.push("  unlinked_board_signals (whole formation)".to_owned());
            for item in &self.signals {
                lines.push(format!("    {}", post(item)));
            }
        }
    }
}

fn obligation(lines: &mut Vec<String>, ob: &Entry, indent: &str) {
    lines.push(format!(
        "{indent}obligation=#{} seat={:?} duty={} state={} open={} against={} active_binding={} submission_binding={}",
        ob.id, ob.seat, format::duty(ob.duty), format::state(ob.state), ob.open,
        number(ob.against), number(ob.active), number(ob.submission)
    ));
    if let Some(parent) = ob.investigation {
        lines.push(format!("{indent}  investigation_of=#{parent}"));
    }
    if let Some(binding) = ob.judge {
        lines.push(format!("{indent}  judgment_binding=#{binding}"));
    }
    for item in &ob.timeline.transitions {
        let change = match item.change {
            Change::Submitted => "submitted".to_owned(),
            Change::Blocked => "blocked".to_owned(),
            Change::Resumed { block, post } => {
                format!("resumed block={} post={}", number(block), number(post))
            }
            Change::Approved { target } => format!("approved target={}", number(target)),
            Change::Rejected { target } => format!("rejected target={}", number(target)),
        };
        lines.push(format!(
            "{indent}  transition=#{} binding={} at={} kind={change}",
            item.id,
            number(item.binding),
            item.at
        ));
    }
    for span in &ob.timeline.intervals {
        lines.push(interval(span, indent));
    }
    for attempt in &ob.attempts {
        let events: Vec<_> = attempt
            .observations
            .iter()
            .map(|obs| {
                format!(
                    "#{}:{}:{:?}@{}",
                    obs.id,
                    format::delivery(obs.delivery),
                    obs.kind,
                    number(obs.at)
                )
            })
            .collect();
        lines.push(format!(
            "{indent}  binding=#{} lifecycle={:?} submitted={} observations=[{}]",
            attempt.binding,
            attempt.lifecycle,
            attempt.submitted,
            events.join(", ")
        ));
    }
    for item in &ob.posts {
        lines.push(format!("{indent}  {}", post(item)));
    }
    for reroute in &ob.reroutes {
        lines.push(format!(
            "{indent}  automatic_reroute=#{} previous_binding=#{} next_binding=#{} observation=#{} at={}",
            reroute.audit, reroute.previous, reroute.next, reroute.observation, reroute.at
        ));
    }
    if let Some(relief) = &ob.basis {
        lines.push(format!(
            "{indent}  relief=#{} substitute=#{} formation={} reason={:?}",
            relief.id, relief.substitute, relief.formation, relief.reason
        ));
    }
}

fn interval(span: &Interval, indent: &str) -> String {
    let endpoint = |point: Option<Endpoint>| {
        point.map_or_else(
            || "unknown".to_owned(),
            |p| format!("#{}@{}", p.id, number(p.at)),
        )
    };
    format!(
        "{indent}  interval={} start={} end={} state={} duration_ms={}",
        span.kind,
        endpoint(span.start),
        endpoint(span.end),
        span.state,
        number(span.duration)
    )
}

fn post(post: &Signal) -> String {
    format!(
        "post=#{} id={} actor={:?} binding={} link={:?} reply_request={}",
        post.sequence,
        post.id,
        post.actor,
        number(post.binding),
        post.link,
        post.reply
    )
}

fn event(event: Option<&Event>) -> String {
    event
        .map(|e| {
            format!(
                "#{} binding #{} at {}",
                e.observation,
                e.binding,
                number(e.at)
            )
        })
        .unwrap_or_else(|| "unknown".to_owned())
}

fn number(value: Option<u64>) -> String {
    value.map_or_else(|| "unknown".to_owned(), |n| n.to_string())
}

fn state(value: Option<crate::model::State>) -> &'static str {
    value.map_or("unknown", format::state)
}

impl super::Delays {
    pub(in crate::view::usage) fn render(&self, lines: &mut Vec<String>) {
        lines.push(format!(
            "rejection_to_repair since={} until={} enrolled={} unknown_enrollment={:?} rejected_verifies={} computed={} coverage={} missing={} unpaired={} clock_regression={} p50_ms={} p90_ms={} max_ms={}",
            number(self.since), number(self.until), self.enrolled, self.undated,
            self.rejected, self.computed,
            self.coverage.map_or_else(|| "unknown".into(), |fraction| fraction.to_string()),
            self.missing, self.unpaired, self.reversed, number(self.median),
            number(self.upper), number(self.maximum)
        ));
        for row in &self.intervals {
            lines.push(format!(
                "  formation={:?} original=#{} verify=#{}{}",
                row.formation,
                row.original,
                row.verify,
                interval(&row.interval, "")
            ));
        }
    }
}
