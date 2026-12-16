use super::prompt::{Envelope, Origin, brief, nudge, primer};
use super::step::Frame;
use super::{Runner, Worker, git};
use crate::adaptor::{Boot, Event, Session};
use crate::engine::Link;
use crate::error::Outcome;
use crate::model::{Binding, Delivery, Duty, Obligation, Observation, SCOUT, Vendor};
use crate::store::Store;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Instant, SystemTime};

impl Runner {
    pub(super) fn ctx<'a>(&'a self, seat: &'a str, binding: u64) -> Envelope<'a> {
        Envelope {
            exe: &self.cfg.exe,
            home: &self.cfg.home,
            formation: &self.cfg.formation,
            seat,
            binding,
        }
    }

    pub(super) fn settle(&mut self, seat: &str, event: Event) -> Outcome<()> {
        let Some(binding) = self.workers.get(seat).map(|w| w.binding) else {
            return Ok(());
        };
        match event {
            Event::Accepted(d) => self.accept(seat, binding, (Delivery::Accepted, d)),
            Event::Started(d) => self.accept(seat, binding, (Delivery::Started, d)),
            Event::Completed(usage) => self.finish(seat, binding, usage, None),
            Event::Exhausted(usage, detail) => self.finish(seat, binding, usage, Some(detail)),
            Event::Unknown(d) => self.halt(seat, (Delivery::Unknown, d)),
            Event::Limited(d) => self.halt(seat, (Delivery::Limited, d)),
            Event::Auth(d) => self.halt(seat, (Delivery::Auth, d)),
            Event::Policy(d) => self.halt(seat, (Delivery::Policy, d)),
            Event::Failed(d) => self.halt(seat, (Delivery::Failed, d)),
            Event::Closed => {
                self.workers.remove(seat);
                Ok(())
            }
        }
    }

    fn halt(&mut self, seat: &str, pair: (Delivery, String)) -> Outcome<()> {
        let Some((binding, ids)) = self
            .workers
            .get(seat)
            .map(|w| (w.binding, w.outstanding.keys().copied().collect::<Vec<_>>()))
        else {
            return Ok(());
        };
        let ob = Store::query(&self.cfg.home, |s| {
            Ok(s.earliest(&self.cfg.formation, seat, &ids).map(|o| o.id))
        })
        .ok()
        .flatten()
        .or_else(|| ids.first().copied());
        self.freeze(seat, binding, (ob, pair), true)
    }

    pub(super) fn dispatch(&mut self, snap: &Frame, ob: &Obligation) -> Outcome<()> {
        let Some(b) = snap.bindings.get(&ob.seat) else {
            return Ok(());
        };
        if self.halted.contains(&(ob.id, b.id)) || self.staled.contains(&b.id) {
            return Ok(());
        }
        if b.snapshot.entry == "closed" || b.depth != if b.survey { 2 } else { 1 } {
            return Ok(());
        }
        let seat = ob.seat.as_str();
        if self.workers.get(seat).is_some_and(|w| w.binding != b.id)
            && let Some(mut old) = self.workers.remove(seat)
        {
            old.session.shutdown();
        }
        let resume = ob.resume.filter(|seq| {
            snap.recipients
                .get(seq)
                .is_none_or(|parent| parent.binding == b.id)
        });
        let idle = self.workers.get(seat).is_none_or(|w| {
            !w.session.busy()
                && w.outstanding
                    .get(&ob.id)
                    .is_none_or(|sent| resume.is_some_and(|seq| seq > *sent))
        });
        if !idle {
            return Ok(());
        }
        self.authorize(ob, b)
            .or_else(|err| self.refuse(ob, b.id, err))?;
        let cold = !self.workers.contains_key(seat);
        if cold {
            match self.admit(ob, b, false) {
                Ok(Some(_)) => {}
                Ok(None) => return Ok(()),
                Err(err) => return self.refuse(ob, b.id, err),
            }
        }
        if cold && let Err(err) = self.connect(Some(snap), b, seat) {
            return self.abort(seat, b.id, (Some(ob.id), err));
        }
        let origin = match (ob.duty, ob.against) {
            (Duty::Verify, Some(id)) => {
                Store::query(
                    &self.cfg.home,
                    |s| Ok(s.provenance(&self.cfg.formation, id)),
                )?
            }
            _ => None,
        };
        let pass = origin.as_ref().map(|(s, c)| Origin {
            seat: s,
            cwd: c.as_deref(),
        });
        let ctx = self.ctx(seat, b.id);
        let mut text = if b.survey {
            ctx.inquiry(ob)
        } else {
            brief(&ctx, ob, pass)
        };
        if let Some(post) = snap.posts.iter().find(|p| resume == Some(p.sequence)) {
            text.push_str(&format!(
                "\n\nResume this obligation following board post #{} from `{}`:\n{}",
                post.sequence, post.author, post.body
            ));
            text.push_str(&ctx.sequence());
        }
        let mut receipts = Vec::new();
        if !b.survey {
            let delivered = snap.delivered.get(seat);
            for post in &snap.posts {
                let received = resume == Some(post.sequence)
                    || delivered.is_some_and(|posts| posts.contains(&post.sequence));
                if !received
                    && post.id > ob.id
                    && snap.recipients.get(&post.sequence).is_some_and(|parent| {
                        parent.binding == b.id && parent.obligation.is_none_or(|id| id == ob.id)
                    })
                {
                    text.push_str(&format!("\n\n{}", nudge(&ctx, post, None)));
                    receipts.push(post.sequence);
                }
            }
        }
        let ready = if cold {
            self.admit(ob, b, true)
        } else {
            self.claim(seat, (b.id, ob.id))
        };
        let context = match ready {
            Ok(Some(context)) => context,
            Ok(None) => return Ok(()),
            Err(err) => return self.refuse(ob, b.id, err),
        };
        context.append(&mut text);
        if b.snapshot.vendor == Vendor::Santi
            && matches!(ob.duty, Duty::Implement | Duty::Repair | Duty::Verify)
            && !b.survey
        {
            text.push_str("\n\nSanti processes prompts serially. Check the current common decision before a shared write, submission or approval with ");
            text.push_str(&self.ctx(seat, b.id).decision());
            text.push('.');
        }
        let Some(w) = self.workers.get_mut(seat) else {
            return Ok(());
        };
        w.baseline
            .entry(ob.id)
            .or_insert_with(|| git::snapshot(&w.cwd));
        match w.session.send(&text) {
            Ok(delivery) => {
                w.outstanding.insert(ob.id, snap.latest);
                w.watermark = w.watermark.max(snap.latest);
                w.decision = context.current;
                let reference = resume.or(ob.post);
                w.steered.extend(reference);
                w.steered.extend(receipts.iter().copied());
                let item = self.note(seat, b.id, Some(ob.id), (delivery, "dispatched".to_owned()));
                self.ackdispatch(seat, receipts.into_iter().chain(reference), item)
            }
            Err(err) => self.uncertain(seat, b.id, Some(ob.id), err),
        }
    }

    pub(super) fn ackdispatch(
        &mut self,
        seat: &str,
        posts: impl IntoIterator<Item = u64>,
        item: Observation,
    ) -> Outcome<()> {
        let observed = SystemTime::now();
        if item.delivery == Delivery::Started
            && let Some(w) = self.workers.get_mut(seat)
            && w.binding == item.binding
        {
            w.clock = Some(Instant::now());
        }
        let continuing = item.delivery == Delivery::Completed
            && self
                .workers
                .get(seat)
                .is_some_and(|w| w.binding == item.binding && w.session.busy());
        let passed = self
            .workers
            .get(seat)
            .is_some_and(|w| w.binding == item.binding && w.session.productive());
        self.update(|s, form| {
            for seq in posts {
                s.deliver(form, seat, seq)?;
            }
            let item = s.turn(item, observed, continuing)?;
            if item.delivery == Delivery::Completed && !continuing {
                s.conclude(&item, passed);
            }
            Ok(())
        })?;
        Ok(())
    }

    pub(super) fn connect(&mut self, snap: Option<&Frame>, b: &Binding, seat: &str) -> Outcome<()> {
        let cwd = b
            .snapshot
            .cwd
            .clone()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| self.cfg.cwd.clone());
        let mut env = b.snapshot.env.clone();
        let guide = if b.survey {
            env.insert(SCOUT.to_owned(), b.id.to_string());
            super::prompt::SCOUT.to_owned()
        } else {
            primer(
                (&self.cfg.exe, &self.cfg.home),
                &self.cfg.formation,
                seat,
                b.snapshot.charter.as_deref(),
            )
        };
        let boot = Boot {
            vendor: b.snapshot.vendor,
            model: b.snapshot.model.clone(),
            effort: b.snapshot.effort.clone(),
            cwd: cwd.clone(),
            primer: guide,
            resume: b.session.clone(),
            policy: b.snapshot.policy,
            env,
        };
        let mut session = if b.survey {
            Session::scout(boot)?
        } else {
            Session::connect(boot)?
        };
        let (sid, conf) = session.identity();
        let info = Link {
            formation: self.cfg.formation.clone(),
            seat: seat.to_owned(),
            binding: b.id,
            session: sid.to_owned(),
            confirmed: conf.map(str::to_owned),
        };
        let linked = self.update(|s, _| s.link(info).map(|_| ()));
        if !matches!(linked, Ok(true)) {
            session.shutdown();
            return linked.map(|_| ());
        }
        let steered = snap
            .and_then(|s| s.delivered.get(seat))
            .cloned()
            .unwrap_or_default();
        self.workers.insert(
            seat.to_owned(),
            Worker {
                seat: seat.to_owned(),
                binding: b.id,
                session,
                cwd,
                outstanding: BTreeMap::new(),
                baseline: BTreeMap::new(),
                reminded: BTreeSet::new(),
                steered,
                watermark: snap.map_or(0, |s| s.latest),
                decision: Default::default(),
                clock: None,
                scout: b.survey,
            },
        );
        Ok(())
    }
}
